//! First-profession trial quests (`Q410..Q418`).

use crate::declarative::QuestStatus;
use crate::scripted::{
    link, page, ScriptedContext, ScriptedMeta, ScriptedOutcome, COND_ONLY, SOUND_ACCEPT,
    SOUND_FINISH, SOUND_ITEMGET, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[410, 411, 412, 413, 414, 415, 416, 417, 418];

// Q410: Path to Palus Knight
const Q410_VIRGIL: i32 = 7329;
const Q410_KALINTA: i32 = 7422;
const Q410_LYCANTHROPE: i32 = 49;
const Q410_POISON_SPIDER: i32 = 38;
const Q410_ARACHNID_TRACKER: i32 = 43;
const Q410_PALUS_TALISMAN: i32 = 1237;
const Q410_LYCANTHROPE_SKULL: i32 = 1238;
const Q410_VIRGILS_LETTER: i32 = 1239;
const Q410_MORTE_TALISMAN: i32 = 1240;
const Q410_PREDATOR_CARAPACE: i32 = 1241;
const Q410_TRIMDEN_SILK: i32 = 1242;
const Q410_COFFIN_ETERNAL_REST: i32 = 1243;
const Q410_GAZE_OF_ABYSS: i32 = 1244;

// Q411: Path to Assassin
const Q411_TRISKEL: i32 = 7416;
const Q411_ARKENIA: i32 = 7419;
const Q411_LEIKAN: i32 = 7382;
const Q411_MOONSTONE_BEAST: i32 = 369;
const Q411_CALPICO: i32 = 5036;
const Q411_SHILENS_CALL: i32 = 1245;
const Q411_ARKENIAS_LETTER: i32 = 1246;
const Q411_LEIKANS_NOTE: i32 = 1247;
const Q411_ONYX_BEASTS_MOLAR: i32 = 1248;
const Q411_SHILENS_TEARS: i32 = 1250;
const Q411_ARKENIA_RECOMMEND: i32 = 1251;
const Q411_IRON_HEART: i32 = 1252;

// Q412: Path to Dark Wizard
const Q412_VARIKA: i32 = 7421;
const Q412_CHARKEREN: i32 = 7415;
const Q412_ANNIKA: i32 = 7418;
const Q412_ARKENIA: i32 = 7419;
const Q412_MARSH_ZOMBIE: i32 = 15;
const Q412_SKELETON_SCOUT: i32 = 45;
const Q412_SEED_OF_ANGER: i32 = 1253;
const Q412_SEED_OF_DESPAIR: i32 = 1254;
const Q412_SEED_OF_HORROR: i32 = 1255;
const Q412_SEED_OF_LUNACY: i32 = 1256;
const Q412_FAMILYS_ASHES: i32 = 1257;
const Q412_KNEE_BONE: i32 = 1259;
const Q412_HEART_OF_LUNACY: i32 = 1260;
const Q412_JEWEL_OF_DARKNESS: i32 = 1261;
const Q412_LUCKY_KEY: i32 = 1277;
const Q412_CANDLE: i32 = 1278;
const Q412_HUB_SCENT: i32 = 1279;

// Q413: Path to Shillien Oracle
const Q413_SIDRA: i32 = 7330;
const Q413_TALBOT: i32 = 7377;
const Q413_ADONIUS: i32 = 7375;
const Q413_DARK_SUCCUBUS: i32 = 776;
const Q413_SIDRAS_LETTER: i32 = 1262;
const Q413_BLANK_SHEET: i32 = 1263;
const Q413_BLOODY_RUNE: i32 = 1264;
const Q413_GARMIEL_BOOK: i32 = 1265;
const Q413_PRAYER_OF_ADON: i32 = 1266;
const Q413_PENITENTS_MARK: i32 = 1267;
const Q413_ASHEN_BONES: i32 = 1268;
const Q413_ANDARIEL_BOOK: i32 = 1269;
const Q413_ORB_OF_ABYSS: i32 = 1270;

// Q414: Path to Orc Raider
const Q414_KARUKIA: i32 = 7570;
const Q414_KASMAN: i32 = 7501;
const Q414_GOBLIN_TOMB_RAIDER_LEADER: i32 = 320;
const Q414_KURUKA_RATMAN_LEADER: i32 = 5045;
const Q414_UMBAR_ORC: i32 = 5054;
const Q414_GREEN_BLOOD: i32 = 1578;
const Q414_GOBLIN_DWELLING_MAP: i32 = 1579;
const Q414_KURUKA_RATMAN_TOOTH: i32 = 1580;
const Q414_BETRAYER_UMBAR_REPORT: i32 = 1589;
const Q414_HEAD_OF_BETRAYER: i32 = 1591;
const Q414_MARK_OF_RAIDER: i32 = 1592;
const Q414_UMBAR_LOC: (i32, i32, i32) = (-16760, 78268, -3480);
const Q414_QUEST_ITEMS: &[i32] = &[
    Q414_GREEN_BLOOD,
    Q414_GOBLIN_DWELLING_MAP,
    Q414_KURUKA_RATMAN_TOOTH,
    Q414_BETRAYER_UMBAR_REPORT,
    Q414_HEAD_OF_BETRAYER,
];

// Q415: Path to Monk
const Q415_GANTAKI: i32 = 7587;
const Q415_ROSHEEK: i32 = 7590;
const Q415_KASMAN: i32 = 7501;
const Q415_TORUKU: i32 = 7591;
const Q415_BEAR: i32 = 479;
const Q415_SPIDER: i32 = 478;
const Q415_SALAMANDER: i32 = 415;
const Q415_POMEGRANATE: i32 = 1593;
const Q415_P1: i32 = 1594;
const Q415_P2: i32 = 1595;
const Q415_P3: i32 = 1596;
const Q415_P1F: i32 = 1597;
const Q415_P2F: i32 = 1598;
const Q415_P3F: i32 = 1599;
const Q415_BEAR_CLAW: i32 = 1600;
const Q415_SPIDER_TALON: i32 = 1601;
const Q415_SALAMANDER_SCALE: i32 = 1602;
const Q415_FIERY: i32 = 1603;
const Q415_ROSHEEK_LETTER: i32 = 1604;
const Q415_GANTAKI_LETTER: i32 = 1605;
const Q415_FIG: i32 = 1606;
const Q415_P4: i32 = 1607;
const Q415_P4F: i32 = 1608;
const Q415_FINAL_TROPHIES: &[i32] = &[1609, 1610, 1611, 1612];
const Q415_IRON: i32 = 1613;
const Q415_TORUKU_LETTER: i32 = 1614;
const Q415_TOTEM: i32 = 1615;

// Q416: Path to Orc Shaman
const Q416_TATARU: i32 = 7585;
const Q416_HESTUI: i32 = 7592;
const Q416_UMOS: i32 = 7502;
const Q416_DUDA: i32 = 7593;
const Q416_BEAR: i32 = 479;
const Q416_SPIDER: i32 = 478;
const Q416_SALAMANDER: i32 = 415;
const Q416_GRIZZLY: i32 = 335;
const Q416_DURKA: i32 = 5056;
const Q416_FIRE: i32 = 1616;
const Q416_PELT: i32 = 1617;
const Q416_HUSK: i32 = 1618;
const Q416_EGG1: i32 = 1619;
const Q416_MASK: i32 = 1620;
const Q416_EGG2: i32 = 1621;
const Q416_CLAW: i32 = 1622;
const Q416_LETTER: i32 = 1623;
const Q416_FLAME: i32 = 1624;
const Q416_BLOOD: i32 = 1625;
const Q416_CAULDRON: i32 = 1626;
const Q416_NET: i32 = 1627;
const Q416_BOUND: i32 = 1628;
const Q416_PARASITES: i32 = 1629;
const Q416_TOTEM_BLOOD: i32 = 1630;
const Q416_MEDIUM: i32 = 1631;

// Q417: Path to Scavenger
const Q417_PIPPI: i32 = 7524;
const Q417_MION: i32 = 7519;
const Q417_SHARI: i32 = 7517;
const Q417_BRONK: i32 = 7525;
const Q417_ZIMENF: i32 = 7538;
const Q417_TOMA: i32 = 7556;
const Q417_RAUT: i32 = 7316;
const Q417_TORAI: i32 = 7557;
const Q417_HUNTER_BEAR: i32 = 777;
const Q417_HONEY_BEAR: i32 = 5058;
const Q417_HUNTER_TARANTULA: i32 = 403;
const Q417_PLUNDER_TARANTULA: i32 = 508;
const Q417_RING: i32 = 1642;
const Q417_PIPPI_LETTER: i32 = 1643;
const Q417_ROUT_SCROLL: i32 = 1644;
const Q417_UNDIES: i32 = 1645;
const Q417_MION_LETTER: i32 = 1646;
const Q417_INGOT: i32 = 1647;
const Q417_AXE: i32 = 1648;
const Q417_POTION: i32 = 1649;
const Q417_BRONK_PAY: i32 = 1650;
const Q417_SHARI_PAY: i32 = 1651;
const Q417_ZIMENF_PAY: i32 = 1652;
const Q417_BEAR_PIC: i32 = 1653;
const Q417_TARANTULA_PIC: i32 = 1654;
const Q417_HONEY: i32 = 1655;
const Q417_BEAD: i32 = 1656;
const Q417_PARCEL: i32 = 1657;
const Q417_VARS: &[&str] = &["cond", "mionJobs", "bearSearch"];

#[derive(Clone, Copy)]
struct ScavengerJob {
    item: i32,
    pay: i32,
    npc: i32,
    name: &'static str,
}

const Q417_JOB_BRONK: ScavengerJob = ScavengerJob {
    item: Q417_INGOT,
    pay: Q417_BRONK_PAY,
    npc: Q417_BRONK,
    name: "Bronk",
};
const Q417_JOB_SHARI: ScavengerJob = ScavengerJob {
    item: Q417_AXE,
    pay: Q417_SHARI_PAY,
    npc: Q417_SHARI,
    name: "Shari",
};
const Q417_JOB_ZIMENF: ScavengerJob = ScavengerJob {
    item: Q417_POTION,
    pay: Q417_ZIMENF_PAY,
    npc: Q417_ZIMENF,
    name: "Zimenf",
};
const Q417_JOBS: &[ScavengerJob] = &[Q417_JOB_BRONK, Q417_JOB_SHARI, Q417_JOB_ZIMENF];

// Q418: Path to Artisan
const Q418_SILVERA: i32 = 7527;
const Q418_KLUTO: i32 = 7317;
const Q418_PINTER: i32 = 7298;
const Q418_RATMAN: i32 = 389;
const Q418_BIG_RATMAN: i32 = 390;
const Q418_VUKU: i32 = 17;
const Q418_RING: i32 = 1632;
const Q418_PASS1: i32 = 1633;
const Q418_PASS2: i32 = 1634;
const Q418_PASS_FINAL: i32 = 1635;
const Q418_TOOTH: i32 = 1636;
const Q418_BIG_TOOTH: i32 = 1637;
const Q418_KLUTO_LETTER: i32 = 1638;
const Q418_FOOTPRINT: i32 = 1639;
const Q418_BOX1: i32 = 1640;
const Q418_BOX2: i32 = 1641;

pub fn meta(id: i32) -> Option<ScriptedMeta> {
    match id {
        410 => Some(ScriptedMeta {
            id: 410,
            name: "Path to Palus Knight",
            npcs: &[Q410_VIRGIL, Q410_KALINTA],
            start_npcs: &[Q410_VIRGIL],
            kill_npcs: &[Q410_LYCANTHROPE, Q410_POISON_SPIDER, Q410_ARACHNID_TRACKER],
            quest_items: &[1237, 1238, 1239, 1240, 1241, 1242, 1243],
            quest_spawns: &[],
            relevant_items: &[1237, 1238, 1239, 1240, 1241, 1242, 1243, 1244],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        411 => Some(ScriptedMeta {
            id: 411,
            name: "Path to Assassin",
            npcs: &[Q411_TRISKEL, Q411_ARKENIA, Q411_LEIKAN],
            start_npcs: &[Q411_TRISKEL],
            kill_npcs: &[Q411_MOONSTONE_BEAST, Q411_CALPICO],
            quest_items: &[1245, 1246, 1247, 1248, 1249, 1250, 1251],
            quest_spawns: &[],
            relevant_items: &[1245, 1246, 1247, 1248, 1250, 1251, 1252],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        412 => Some(ScriptedMeta {
            id: 412,
            name: "Path to Dark Wizard",
            npcs: &[Q412_VARIKA, Q412_CHARKEREN, Q412_ANNIKA, Q412_ARKENIA],
            start_npcs: &[Q412_VARIKA],
            kill_npcs: &[Q412_MARSH_ZOMBIE, 22, 517, 518, Q412_SKELETON_SCOUT],
            quest_items: &[1254, 1255, 1256, 1257, 1259, 1260, 1277, 1278, 1279],
            quest_spawns: &[],
            relevant_items: &[
                1253, 1254, 1255, 1256, 1257, 1259, 1260, 1261, 1277, 1278, 1279,
            ],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        413 => Some(ScriptedMeta {
            id: 413,
            name: "Path to Shillien Oracle",
            npcs: &[Q413_SIDRA, Q413_TALBOT, Q413_ADONIUS],
            start_npcs: &[Q413_SIDRA],
            kill_npcs: &[Q413_DARK_SUCCUBUS, 457, 458, 514, 515],
            quest_items: &[1262, 1263, 1264, 1265, 1266, 1267, 1268, 1269],
            quest_spawns: &[],
            relevant_items: &[1262, 1263, 1264, 1265, 1266, 1267, 1268, 1269, 1270],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        414 => Some(ScriptedMeta {
            id: 414,
            name: "Path to Orc Raider",
            npcs: &[Q414_KARUKIA, Q414_KASMAN],
            start_npcs: &[Q414_KARUKIA],
            kill_npcs: &[
                Q414_GOBLIN_TOMB_RAIDER_LEADER,
                Q414_KURUKA_RATMAN_LEADER,
                Q414_UMBAR_ORC,
            ],
            quest_items: Q414_QUEST_ITEMS,
            quest_spawns: &[Q414_KURUKA_RATMAN_LEADER],
            relevant_items: &[1578, 1579, 1580, 1589, 1591, 1592],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: true,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        415 => Some(ScriptedMeta {
            id: 415,
            name: "Path to Monk",
            npcs: &[Q415_GANTAKI, Q415_ROSHEEK, Q415_KASMAN, Q415_TORUKU],
            start_npcs: &[Q415_GANTAKI],
            kill_npcs: &[Q415_BEAR, Q415_SPIDER, Q415_SALAMANDER, 17, 359, 24, 14],
            quest_items: &[
                1593, 1594, 1595, 1596, 1597, 1598, 1599, 1600, 1601, 1602, 1603, 1604, 1605, 1606,
                1607, 1608, 1609, 1610, 1611, 1612, 1613, 1614,
            ],
            quest_spawns: &[],
            relevant_items: &[
                1593, 1594, 1595, 1596, 1597, 1598, 1599, 1600, 1601, 1602, 1603, 1604, 1605, 1606,
                1607, 1608, 1609, 1610, 1611, 1612, 1613, 1614, 1615,
            ],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        416 => Some(ScriptedMeta {
            id: 416,
            name: "Path to Orc Shaman",
            npcs: &[Q416_TATARU, Q416_HESTUI, Q416_UMOS, Q416_DUDA],
            start_npcs: &[Q416_TATARU],
            kill_npcs: &[
                Q416_BEAR,
                Q416_SPIDER,
                Q416_SALAMANDER,
                Q416_GRIZZLY,
                38,
                43,
                Q416_DURKA,
            ],
            quest_items: &[
                1616, 1617, 1618, 1619, 1620, 1621, 1622, 1623, 1624, 1625, 1626, 1627, 1628, 1629,
                1630,
            ],
            quest_spawns: &[Q416_DURKA],
            relevant_items: &[
                1616, 1617, 1618, 1619, 1620, 1621, 1622, 1623, 1624, 1625, 1626, 1627, 1628, 1629,
                1630, 1631,
            ],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        417 => Some(ScriptedMeta {
            id: 417,
            name: "Path to Scavenger",
            npcs: &[
                Q417_PIPPI,
                Q417_MION,
                Q417_SHARI,
                Q417_BRONK,
                Q417_ZIMENF,
                Q417_TOMA,
                Q417_RAUT,
                Q417_TORAI,
            ],
            start_npcs: &[Q417_PIPPI],
            kill_npcs: &[
                Q417_HUNTER_BEAR,
                Q417_HONEY_BEAR,
                Q417_HUNTER_TARANTULA,
                Q417_PLUNDER_TARANTULA,
            ],
            quest_items: &[
                1643, 1644, 1645, 1646, 1647, 1648, 1649, 1650, 1651, 1652, 1653, 1654, 1655, 1656,
                1657,
            ],
            quest_spawns: &[Q417_HONEY_BEAR],
            relevant_items: &[
                1642, 1643, 1644, 1645, 1646, 1647, 1648, 1649, 1650, 1651, 1652, 1653, 1654, 1655,
                1656, 1657,
            ],
            var_keys: Q417_VARS,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        418 => Some(ScriptedMeta {
            id: 418,
            name: "Path to Artisan",
            npcs: &[Q418_SILVERA, Q418_KLUTO, Q418_PINTER],
            start_npcs: &[Q418_SILVERA],
            kill_npcs: &[Q418_RATMAN, Q418_BIG_RATMAN, Q418_VUKU],
            quest_items: &[1622, 1623, 1632, 1633, 1634, 1636, 1637, 1638, 1639, 1640, 1641],
            quest_spawns: &[],
            relevant_items: &[1632, 1633, 1634, 1635, 1636, 1637, 1638, 1639, 1640, 1641],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        _ => None,
    }
}

pub fn event_npc(id: i32, event: &str) -> Option<i32> {
    match id {
        410 => match event {
            "start" | "skulls" => Some(Q410_VIRGIL),
            "morte" | "coffin" => Some(Q410_KALINTA),
            _ => None,
        },
        411 => match event {
            "start" => Some(Q411_TRISKEL),
            "arkenia" => Some(Q411_ARKENIA),
            "leikan" => Some(Q411_LEIKAN),
            _ => None,
        },
        412 => match event {
            "start" | "anger" | "horror" | "lunacy" => Some(Q412_VARIKA),
            "key" => Some(Q412_CHARKEREN),
            "candle" => Some(Q412_ANNIKA),
            _ => None,
        },
        413 => match event {
            "start" => Some(Q413_SIDRA),
            "sheets" => Some(Q413_TALBOT),
            "mark" => Some(Q413_ADONIUS),
            _ => None,
        },
        414 => match event {
            "start" => Some(Q414_KARUKIA),
            _ => None,
        },
        415 => match event {
            "start" => Some(Q415_GANTAKI),
            _ => None,
        },
        416 => match event {
            "start" | "letter" => Some(Q416_TATARU),
            "claw" => Some(Q416_HESTUI),
            "net" => Some(Q416_DUDA),
            _ => None,
        },
        417 => match event {
            "start" => Some(Q417_PIPPI),
            "mion" => Some(Q417_MION),
            "raut" => Some(Q417_RAUT),
            "torai" => Some(Q417_TORAI),
            _ => None,
        },
        418 => match event {
            "start" => Some(Q418_SILVERA),
            "letter" => Some(Q418_KLUTO),
            "footprint" | "box" => Some(Q418_PINTER),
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
        410 => q410_on_event(ctx, event),
        411 => q411_on_event(ctx, event),
        412 => q412_on_event(ctx, event),
        413 => q413_on_event(ctx, event),
        414 => q414_on_event(ctx, event),
        415 => q415_on_event(ctx, event),
        416 => q416_on_event(ctx, event),
        417 => q417_on_event(ctx, event, rng),
        418 => q418_on_event(ctx, event),
        _ => ScriptedOutcome::none(),
    }
}

pub fn on_talk(
    id: i32,
    ctx: &ScriptedContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    match id {
        410 => q410_on_talk(ctx, npc_id),
        411 => q411_on_talk(ctx, npc_id),
        412 => q412_on_talk(ctx, npc_id),
        413 => q413_on_talk(ctx, npc_id),
        414 => q414_on_talk(ctx, npc_id),
        415 => q415_on_talk(ctx, npc_id),
        416 => q416_on_talk(ctx, npc_id),
        417 => q417_on_talk(ctx, npc_id, rng),
        418 => q418_on_talk(ctx, npc_id),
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
        410 => q410_on_kill(ctx, npc_id),
        411 => q411_on_kill(ctx, npc_id),
        412 => q412_on_kill(ctx, npc_id, rng),
        413 => q413_on_kill(ctx, npc_id),
        414 => q414_on_kill(ctx, npc_id, rng),
        415 => q415_on_kill(ctx, npc_id),
        416 => q416_on_kill(ctx, npc_id, rng),
        417 => q417_on_kill(ctx, npc_id, rng),
        418 => q418_on_kill(ctx, npc_id, rng),
        _ => ScriptedOutcome::none(),
    }
}

pub fn on_abort(id: i32, _ctx: &ScriptedContext) -> ScriptedOutcome {
    if id == 414 {
        let mut out = ScriptedOutcome::none();
        out.remove_radar(Q414_UMBAR_LOC.0, Q414_UMBAR_LOC.1, Q414_UMBAR_LOC.2)
            .abandon(Q414_QUEST_ITEMS);
        return out;
    }
    ScriptedOutcome::none()
}

fn start_trial(
    ctx: &ScriptedContext,
    req_class: i32,
    mark_item: i32,
    start_item: i32,
    npc_name: &str,
    reply: &str,
) -> ScriptedOutcome {
    if ctx.class_id != req_class || ctx.level < 19 || ctx.has(mark_item) {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .give(start_item, 1)
        .sound(SOUND_ACCEPT);
    out.with_html(page(npc_name, reply, ""))
}

fn offer_trial(
    ctx: &ScriptedContext,
    npc_id: i32,
    start_npc: i32,
    req_class: i32,
    quest_id: i32,
    npc_name: &str,
    offer: &str,
) -> ScriptedOutcome {
    if npc_id != start_npc || ctx.class_id != req_class {
        return ScriptedOutcome::html_only(page(
            "Quest",
            "This path is not for your current class.",
            "",
        ));
    }
    if ctx.level < 19 {
        return ScriptedOutcome::html_only(page(
            npc_name,
            "Come back after reaching level 19.",
            "",
        ));
    }
    ScriptedOutcome::html_only(page(
        npc_name,
        offer,
        &link(quest_id, "start", "Accept the trial."),
    ))
}

// ============================================================================
// Q410: Path to Palus Knight
// ============================================================================

fn q410_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        return start_trial(
            ctx,
            31,
            Q410_GAZE_OF_ABYSS,
            Q410_PALUS_TALISMAN,
            "Virgil",
            "Bring me thirteen Lycanthrope Skulls.",
        );
    }
    if event == "skulls"
        && ctx.cond() == 2
        && ctx.has(Q410_PALUS_TALISMAN)
        && ctx.count(Q410_LYCANTHROPE_SKULL) >= 13
    {
        let mut out = ScriptedOutcome::none();
        out.take(Q410_PALUS_TALISMAN)
            .take_all(Q410_LYCANTHROPE_SKULL)
            .give(Q410_VIRGILS_LETTER, 1)
            .set_cond(3)
            .sound(SOUND_MIDDLE);
        return out.with_html(page("Virgil", "Take my letter to Kalinta.", ""));
    }
    if event == "morte" && ctx.cond() == 3 && ctx.has(Q410_VIRGILS_LETTER) {
        let mut out = ScriptedOutcome::none();
        out.take(Q410_VIRGILS_LETTER)
            .give(Q410_MORTE_TALISMAN, 1)
            .set_cond(4)
            .sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Kalinta",
            "Bring five Arachnid Tracker Silks and a Predator's Carapace.",
            "",
        ));
    }
    if event == "coffin"
        && ctx.cond() == 5
        && ctx.has(Q410_MORTE_TALISMAN)
        && ctx.count(Q410_TRIMDEN_SILK) >= 5
        && ctx.has(Q410_PREDATOR_CARAPACE)
    {
        let mut out = ScriptedOutcome::none();
        out.take_all(Q410_MORTE_TALISMAN)
            .take_all(Q410_TRIMDEN_SILK)
            .take_all(Q410_PREDATOR_CARAPACE)
            .give(Q410_COFFIN_ETERNAL_REST, 1)
            .set_cond(6)
            .sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Kalinta",
            "Take the Coffin of Eternal Rest to Virgil.",
            "",
        ));
    }
    ScriptedOutcome::none()
}

fn q410_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Virgil",
            "You have already completed the Path to Palus Knight.",
            "",
        ));
    }
    if !ctx.is_started() {
        return offer_trial(
            ctx,
            npc_id,
            Q410_VIRGIL,
            31,
            410,
            "Virgil",
            "Do you seek the path of a Palus Knight?",
        );
    }
    if npc_id == Q410_VIRGIL {
        if ctx.has(Q410_PALUS_TALISMAN) {
            return ScriptedOutcome::html_only(if ctx.count(Q410_LYCANTHROPE_SKULL) >= 13 {
                page(
                    "Virgil",
                    "You have all the skulls.",
                    &link(410, "skulls", "Present the skulls."),
                )
            } else {
                page(
                    "Virgil",
                    &format!("Lycanthrope Skulls: {}/13.", ctx.count(Q410_LYCANTHROPE_SKULL)),
                    "",
                )
            });
        }
        if ctx.has(Q410_COFFIN_ETERNAL_REST) {
            let mut out = ScriptedOutcome::none();
            out.award_first_prof(
                32,
                None,
                page(
                    "Virgil",
                    "Your profession could not be granted. Keep the coffin and try again.",
                    "",
                ),
            )
            .reward_exp_sp(3200, 3050)
            .take(Q410_COFFIN_ETERNAL_REST)
            .give(Q410_GAZE_OF_ABYSS, 1)
            .sound(SOUND_FINISH)
            .exit(false);
            return out.with_html(page(
                "Virgil",
                "You have completed the Path to Palus Knight and become a Palus Knight.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page("Virgil", "Complete Kalinta's request.", ""));
    }
    if npc_id == Q410_KALINTA {
        if ctx.has(Q410_VIRGILS_LETTER) {
            return ScriptedOutcome::html_only(page(
                "Kalinta",
                "Virgil sent you?",
                &link(410, "morte", "Accept Kalinta’s request."),
            ));
        }
        if ctx.has(Q410_MORTE_TALISMAN) {
            return ScriptedOutcome::html_only(
                if ctx.count(Q410_TRIMDEN_SILK) >= 5 && ctx.has(Q410_PREDATOR_CARAPACE) {
                    page(
                        "Kalinta",
                        "You have the required trophies.",
                        &link(410, "coffin", "Receive the coffin."),
                    )
                } else {
                    page(
                        "Kalinta",
                        &format!(
                            "Arachnid Tracker Silk: {}/5; Predator's Carapace: {}/1.",
                            ctx.count(Q410_TRIMDEN_SILK),
                            ctx.count(Q410_PREDATOR_CARAPACE)
                        ),
                        "",
                    )
                },
            );
        }
    }
    ScriptedOutcome::html_only(page("Quest", "Continue your trial.", ""))
}

fn q410_on_kill(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if !ctx.is_started() {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    if npc_id == Q410_LYCANTHROPE
        && ctx.has(Q410_PALUS_TALISMAN)
        && ctx.count(Q410_LYCANTHROPE_SKULL) < 13
    {
        out.give(Q410_LYCANTHROPE_SKULL, 1);
        if ctx.count(Q410_LYCANTHROPE_SKULL).saturating_add(1) == 13 {
            out.set_cond(2).sound(SOUND_MIDDLE);
        } else {
            out.sound(SOUND_ITEMGET);
        }
    } else if npc_id == Q410_POISON_SPIDER
        && ctx.has(Q410_MORTE_TALISMAN)
        && !ctx.has(Q410_PREDATOR_CARAPACE)
    {
        out.give(Q410_PREDATOR_CARAPACE, 1);
        if ctx.count(Q410_TRIMDEN_SILK) >= 5 {
            out.set_cond(5);
        }
        out.sound(SOUND_MIDDLE);
    } else if npc_id == Q410_ARACHNID_TRACKER
        && ctx.has(Q410_MORTE_TALISMAN)
        && ctx.count(Q410_TRIMDEN_SILK) < 5
    {
        out.give(Q410_TRIMDEN_SILK, 1);
        if ctx.count(Q410_TRIMDEN_SILK).saturating_add(1) == 5 {
            if ctx.has(Q410_PREDATOR_CARAPACE) {
                out.set_cond(5);
            }
            out.sound(SOUND_MIDDLE);
        } else {
            out.sound(SOUND_ITEMGET);
        }
    }
    out
}

// ============================================================================
// Q411: Path to Assassin
// ============================================================================

fn q411_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        return start_trial(
            ctx,
            31,
            Q411_IRON_HEART,
            Q411_SHILENS_CALL,
            "Triskel",
            "Take Shilen's Call to Arkenia.",
        );
    }
    if event == "arkenia" && ctx.has(Q411_SHILENS_CALL) {
        let mut out = ScriptedOutcome::none();
        out.take(Q411_SHILENS_CALL)
            .give(Q411_ARKENIAS_LETTER, 1)
            .set_cond(2)
            .sound(SOUND_MIDDLE);
        return out.with_html(page("Arkenia", "Take my letter to Leikan.", ""));
    }
    if event == "leikan" && ctx.has(Q411_ARKENIAS_LETTER) {
        let mut out = ScriptedOutcome::none();
        out.take(Q411_ARKENIAS_LETTER)
            .give(Q411_LEIKANS_NOTE, 1)
            .set_cond(3)
            .sound(SOUND_MIDDLE);
        return out.with_html(page("Leikan", "Bring ten Moonstone Beast Molars.", ""));
    }
    ScriptedOutcome::none()
}

fn q411_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Triskel",
            "You have already completed the Path to Assassin.",
            "",
        ));
    }
    if !ctx.is_started() {
        return offer_trial(
            ctx,
            npc_id,
            Q411_TRISKEL,
            31,
            411,
            "Triskel",
            "Do you seek the path of an Assassin?",
        );
    }
    if npc_id == Q411_TRISKEL {
        if ctx.has(Q411_ARKENIA_RECOMMEND) {
            let mut out = ScriptedOutcome::none();
            out.award_first_prof(
                35,
                None,
                page(
                    "Triskel",
                    "Your profession could not be granted. Keep the recommendation and try again.",
                    "",
                ),
            )
            .reward_exp_sp(3200, 3930)
            .take(Q411_ARKENIA_RECOMMEND)
            .give(Q411_IRON_HEART, 1)
            .sound(SOUND_FINISH)
            .exit(false);
            return out.with_html(page(
                "Triskel",
                "You have completed the Path to Assassin and become an Assassin.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page("Triskel", "Complete Arkenia's request.", ""));
    }
    if npc_id == Q411_ARKENIA {
        if ctx.has(Q411_SHILENS_CALL) {
            return ScriptedOutcome::html_only(page(
                "Arkenia",
                "Triskel sent you?",
                &link(411, "arkenia", "Present Shilen’s Call."),
            ));
        }
        if ctx.has(Q411_SHILENS_TEARS) {
            let mut out = ScriptedOutcome::none();
            out.take(Q411_SHILENS_TEARS)
                .give(Q411_ARKENIA_RECOMMEND, 1)
                .set_cond(7)
                .sound(SOUND_MIDDLE);
            return out.with_html(page("Arkenia", "Take my recommendation to Triskel.", ""));
        }
        return ScriptedOutcome::html_only(page("Arkenia", "Continue Leikan's trial.", ""));
    }
    if npc_id == Q411_LEIKAN {
        if ctx.has(Q411_ARKENIAS_LETTER) {
            return ScriptedOutcome::html_only(page(
                "Leikan",
                "Arkenia sent you?",
                &link(411, "leikan", "Accept Leikan’s request."),
            ));
        }
        if ctx.has(Q411_LEIKANS_NOTE) && ctx.count(Q411_ONYX_BEASTS_MOLAR) >= 10 {
            let mut out = ScriptedOutcome::none();
            out.take_qty(Q411_ONYX_BEASTS_MOLAR, 10)
                .take(Q411_LEIKANS_NOTE)
                .set_cond(5)
                .sound(SOUND_MIDDLE);
            return out.with_html(page("Leikan", "Now hunt Calpico for Shilen's Tears.", ""));
        }
        if ctx.has(Q411_LEIKANS_NOTE) {
            return ScriptedOutcome::html_only(page(
                "Leikan",
                &format!(
                    "Moonstone Beast Molars: {}/10.",
                    ctx.count(Q411_ONYX_BEASTS_MOLAR)
                ),
                "",
            ));
        }
        return ScriptedOutcome::html_only(page(
            "Leikan",
            "Hunt Calpico for Shilen's Tears.",
            "",
        ));
    }
    ScriptedOutcome::html_only(page("Quest", "Continue your trial.", ""))
}

fn q411_on_kill(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if !ctx.is_started() {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    if npc_id == Q411_MOONSTONE_BEAST
        && ctx.has(Q411_LEIKANS_NOTE)
        && ctx.count(Q411_ONYX_BEASTS_MOLAR) < 10
    {
        out.give(Q411_ONYX_BEASTS_MOLAR, 1);
        if ctx.count(Q411_ONYX_BEASTS_MOLAR).saturating_add(1) == 10 {
            out.set_cond(4).sound(SOUND_MIDDLE);
        } else {
            out.sound(SOUND_ITEMGET);
        }
    } else if npc_id == Q411_CALPICO && !ctx.has(Q411_SHILENS_TEARS) {
        out.give(Q411_SHILENS_TEARS, 1)
            .set_cond(6)
            .sound(SOUND_MIDDLE);
    }
    out
}

// ============================================================================
// Q412: Path to Dark Wizard
// ============================================================================

fn q412_collect(
    out: &mut ScriptedOutcome,
    ctx: &ScriptedContext,
    item_id: i32,
    needed: i64,
    rng: &mut impl FnMut() -> f64,
) {
    let cur = ctx.count(item_id);
    let (completed, next_count) = if cur >= needed || rng() >= 0.5 {
        (false, cur)
    } else {
        out.give(item_id, 1);
        let next = cur.saturating_add(1);
        (next >= needed, next)
    };
    if completed {
        out.sound(SOUND_MIDDLE);
    } else if next_count > 0 {
        out.sound(SOUND_ITEMGET);
    }
}

fn q412_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        return start_trial(
            ctx,
            38,
            Q412_JEWEL_OF_DARKNESS,
            Q412_SEED_OF_DESPAIR,
            "Varika",
            "Recover the three remaining Seeds.",
        );
    }
    if !ctx.is_started() {
        return ScriptedOutcome::none();
    }
    if event == "lunacy" && !ctx.has(Q412_SEED_OF_LUNACY) && !ctx.has(Q412_HUB_SCENT) {
        let mut out = ScriptedOutcome::none();
        out.give(Q412_HUB_SCENT, 1);
        return out.with_html(page(
            "Varika",
            "Collect three Hearts of Lunacy from Skeleton Scouts.",
            "",
        ));
    }
    if event == "key" && !ctx.has(Q412_SEED_OF_ANGER) && !ctx.has(Q412_LUCKY_KEY) {
        let mut out = ScriptedOutcome::none();
        out.give(Q412_LUCKY_KEY, 1);
        return out.with_html(page(
            "Charkeren",
            "Collect three Family's Ashes from Marsh Zombies.",
            "",
        ));
    }
    if event == "candle" && !ctx.has(Q412_SEED_OF_HORROR) && !ctx.has(Q412_CANDLE) {
        let mut out = ScriptedOutcome::none();
        out.give(Q412_CANDLE, 1);
        return out.with_html(page(
            "Annika",
            "Collect two Knee Bones from skeletons.",
            "",
        ));
    }
    ScriptedOutcome::none()
}

fn q412_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Varika",
            "You have already completed the Path to Dark Wizard.",
            "",
        ));
    }
    if !ctx.is_started() {
        return offer_trial(
            ctx,
            npc_id,
            Q412_VARIKA,
            38,
            412,
            "Varika",
            "Do you seek the path of a Dark Wizard?",
        );
    }
    if npc_id == Q412_VARIKA {
        if ctx.has(Q412_SEED_OF_DESPAIR)
            && ctx.has(Q412_SEED_OF_ANGER)
            && ctx.has(Q412_SEED_OF_HORROR)
            && ctx.has(Q412_SEED_OF_LUNACY)
        {
            let mut out = ScriptedOutcome::none();
            out.award_first_prof(
                39,
                None,
                page(
                    "Varika",
                    "Your profession could not be granted. Keep the Seeds and try again.",
                    "",
                ),
            )
            .reward_exp_sp(3200, 1650)
            .take(Q412_SEED_OF_DESPAIR)
            .take(Q412_SEED_OF_ANGER)
            .take(Q412_SEED_OF_HORROR)
            .take(Q412_SEED_OF_LUNACY)
            .give(Q412_JEWEL_OF_DARKNESS, 1)
            .sound(SOUND_FINISH)
            .exit(false);
            return out.with_html(page(
                "Varika",
                "You have completed the Path to Dark Wizard and become a Dark Wizard.",
                "",
            ));
        }
        let mut links = Vec::new();
        if !ctx.has(Q412_SEED_OF_ANGER) {
            links.push(link(412, "anger", "Seek the Seed of Anger."));
        }
        if !ctx.has(Q412_SEED_OF_HORROR) {
            links.push(link(412, "horror", "Seek the Seed of Horror."));
        }
        if !ctx.has(Q412_SEED_OF_LUNACY) {
            links.push(link(412, "lunacy", "Seek the Seed of Lunacy."));
        }
        return ScriptedOutcome::html_only(page("Varika", "Choose a trial.", &links.join("<br>")));
    }
    if npc_id == Q412_CHARKEREN {
        if !ctx.has(Q412_LUCKY_KEY) && !ctx.has(Q412_SEED_OF_ANGER) {
            return ScriptedOutcome::html_only(page(
                "Charkeren",
                "Accept my request.",
                &link(412, "key", "Receive the Lucky Key."),
            ));
        }
        if ctx.has(Q412_LUCKY_KEY) && ctx.count(Q412_FAMILYS_ASHES) >= 3 {
            let mut out = ScriptedOutcome::none();
            out.take(Q412_LUCKY_KEY)
                .take_all(Q412_FAMILYS_ASHES)
                .give(Q412_SEED_OF_ANGER, 1)
                .sound(SOUND_MIDDLE);
            return out.with_html(page("Charkeren", "Receive the Seed of Anger.", ""));
        }
        return ScriptedOutcome::html_only(page(
            "Charkeren",
            &format!("Family's Ashes: {}/3.", ctx.count(Q412_FAMILYS_ASHES)),
            "",
        ));
    }
    if npc_id == Q412_ANNIKA {
        if !ctx.has(Q412_CANDLE) && !ctx.has(Q412_SEED_OF_HORROR) {
            return ScriptedOutcome::html_only(page(
                "Annika",
                "Accept my request.",
                &link(412, "candle", "Receive the Candle."),
            ));
        }
        if ctx.has(Q412_CANDLE) && ctx.count(Q412_KNEE_BONE) >= 2 {
            let mut out = ScriptedOutcome::none();
            out.take(Q412_CANDLE)
                .take_all(Q412_KNEE_BONE)
                .give(Q412_SEED_OF_HORROR, 1)
                .sound(SOUND_MIDDLE);
            return out.with_html(page("Annika", "Receive the Seed of Horror.", ""));
        }
        return ScriptedOutcome::html_only(page(
            "Annika",
            &format!("Knee Bones: {}/2.", ctx.count(Q412_KNEE_BONE)),
            "",
        ));
    }
    if npc_id == Q412_ARKENIA {
        if !ctx.has(Q412_HUB_SCENT) && !ctx.has(Q412_SEED_OF_LUNACY) {
            let mut out = ScriptedOutcome::none();
            out.give(Q412_HUB_SCENT, 1);
            return out.with_html(page("Arkenia", "Collect three Hearts of Lunacy.", ""));
        }
        if ctx.has(Q412_HUB_SCENT) && ctx.count(Q412_HEART_OF_LUNACY) >= 3 {
            let mut out = ScriptedOutcome::none();
            out.take(Q412_HUB_SCENT)
                .take_qty(Q412_HEART_OF_LUNACY, 3)
                .give(Q412_SEED_OF_LUNACY, 1)
                .sound(SOUND_MIDDLE);
            return out.with_html(page("Arkenia", "Receive the Seed of Lunacy.", ""));
        }
        return ScriptedOutcome::html_only(page(
            "Arkenia",
            &format!("Hearts of Lunacy: {}/3.", ctx.count(Q412_HEART_OF_LUNACY)),
            "",
        ));
    }
    ScriptedOutcome::html_only(page("Quest", "Continue your trial.", ""))
}

fn q412_on_kill(
    ctx: &ScriptedContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    if !ctx.is_started() {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    if npc_id == Q412_MARSH_ZOMBIE && ctx.has(Q412_LUCKY_KEY) {
        q412_collect(&mut out, ctx, Q412_FAMILYS_ASHES, 3, rng);
    } else if matches!(npc_id, 22 | 517 | 518) && ctx.has(Q412_CANDLE) {
        q412_collect(&mut out, ctx, Q412_KNEE_BONE, 2, rng);
    } else if npc_id == Q412_SKELETON_SCOUT && ctx.has(Q412_HUB_SCENT) {
        q412_collect(&mut out, ctx, Q412_HEART_OF_LUNACY, 3, rng);
    }
    out
}

// ============================================================================
// Q413: Path to Shillien Oracle
// ============================================================================

fn q413_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        return start_trial(
            ctx,
            38,
            Q413_ORB_OF_ABYSS,
            Q413_SIDRAS_LETTER,
            "Sidra",
            "Take my letter to Talbot.",
        );
    }
    if event == "sheets" && ctx.has(Q413_SIDRAS_LETTER) {
        let mut out = ScriptedOutcome::none();
        out.take(Q413_SIDRAS_LETTER)
            .give(Q413_BLANK_SHEET, 5)
            .set_cond(2)
            .sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Talbot",
            "Collect five Bloody Runes from Dark Succubi.",
            "",
        ));
    }
    if event == "mark" && ctx.has(Q413_PRAYER_OF_ADON) {
        let mut out = ScriptedOutcome::none();
        out.take(Q413_PRAYER_OF_ADON)
            .give(Q413_PENITENTS_MARK, 1)
            .set_cond(5)
            .sound(SOUND_MIDDLE);
        return out.with_html(page("Adonius", "Collect ten Ashen Bones.", ""));
    }
    ScriptedOutcome::none()
}

fn q413_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Sidra",
            "You have already completed the Path to Shillien Oracle.",
            "",
        ));
    }
    if !ctx.is_started() {
        return offer_trial(
            ctx,
            npc_id,
            Q413_SIDRA,
            38,
            413,
            "Sidra",
            "Do you seek the path of a Shillien Oracle?",
        );
    }
    if npc_id == Q413_SIDRA {
        if ctx.has(Q413_ANDARIEL_BOOK) && ctx.has(Q413_GARMIEL_BOOK) {
            let mut out = ScriptedOutcome::none();
            out.award_first_prof(
                42,
                None,
                page(
                    "Sidra",
                    "Your profession could not be granted. Keep the books and try again.",
                    "",
                ),
            )
            .reward_exp_sp(3200, 3120)
            .take(Q413_ANDARIEL_BOOK)
            .take(Q413_GARMIEL_BOOK)
            .give(Q413_ORB_OF_ABYSS, 1)
            .sound(SOUND_FINISH)
            .exit(false);
            return out.with_html(page(
                "Sidra",
                "You have completed the Path to Shillien Oracle and become a Shillien Oracle.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page(
            "Sidra",
            "Complete Talbot and Adonius's trials.",
            "",
        ));
    }
    if npc_id == Q413_TALBOT {
        if ctx.has(Q413_SIDRAS_LETTER) {
            return ScriptedOutcome::html_only(page(
                "Talbot",
                "Sidra sent you?",
                &link(413, "sheets", "Receive the blank sheets."),
            ));
        }
        if ctx.count(Q413_BLANK_SHEET) > 0 {
            return ScriptedOutcome::html_only(page(
                "Talbot",
                &format!("Bloody Runes: {}/5.", ctx.count(Q413_BLOODY_RUNE)),
                "",
            ));
        }
        if ctx.count(Q413_BLOODY_RUNE) >= 5 {
            let mut out = ScriptedOutcome::none();
            out.take_all(Q413_BLOODY_RUNE)
                .give(Q413_GARMIEL_BOOK, 1)
                .give(Q413_PRAYER_OF_ADON, 1)
                .set_cond(4)
                .sound(SOUND_MIDDLE);
            return out.with_html(page(
                "Talbot",
                "Take the Prayer of Adonius to Adonius.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page("Talbot", "Continue Adonius's trial.", ""));
    }
    if npc_id == Q413_ADONIUS {
        if ctx.has(Q413_PRAYER_OF_ADON) {
            return ScriptedOutcome::html_only(page(
                "Adonius",
                "Present the prayer.",
                &link(413, "mark", "Receive the Penitent’s Mark."),
            ));
        }
        if ctx.has(Q413_PENITENTS_MARK) && ctx.count(Q413_ASHEN_BONES) >= 10 {
            let mut out = ScriptedOutcome::none();
            out.take(Q413_PENITENTS_MARK)
                .take_all(Q413_ASHEN_BONES)
                .give(Q413_ANDARIEL_BOOK, 1)
                .set_cond(7)
                .sound(SOUND_MIDDLE);
            return out.with_html(page("Adonius", "Take Andariel's Book to Sidra.", ""));
        }
        if ctx.has(Q413_PENITENTS_MARK) {
            return ScriptedOutcome::html_only(page(
                "Adonius",
                &format!("Ashen Bones: {}/10.", ctx.count(Q413_ASHEN_BONES)),
                "",
            ));
        }
        return ScriptedOutcome::html_only(page("Adonius", "Continue Talbot's trial.", ""));
    }
    ScriptedOutcome::html_only(page("Quest", "Continue your trial.", ""))
}

fn q413_on_kill(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if !ctx.is_started() {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    if npc_id == Q413_DARK_SUCCUBUS && ctx.count(Q413_BLANK_SHEET) > 0 {
        let sheets = ctx.count(Q413_BLANK_SHEET);
        out.take(Q413_BLANK_SHEET).give(Q413_BLOODY_RUNE, 1);
        if sheets.saturating_sub(1) == 0 {
            out.set_cond(3).sound(SOUND_MIDDLE);
        } else {
            out.sound(SOUND_ITEMGET);
        }
    } else if matches!(npc_id, 457 | 458 | 514 | 515)
        && ctx.has(Q413_PENITENTS_MARK)
        && ctx.count(Q413_ASHEN_BONES) < 10
    {
        out.give(Q413_ASHEN_BONES, 1);
        if ctx.count(Q413_ASHEN_BONES).saturating_add(1) == 10 {
            out.set_cond(6).sound(SOUND_MIDDLE);
        } else {
            out.sound(SOUND_ITEMGET);
        }
    }
    out
}

// ============================================================================
// Q414: Path to Orc Raider
// ============================================================================

fn q414_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() {
        return ScriptedOutcome::none();
    }
    start_trial(
        ctx,
        44,
        Q414_MARK_OF_RAIDER,
        Q414_GOBLIN_DWELLING_MAP,
        "Karukia",
        "Bring ten Kuruka Ratman Teeth.",
    )
}

fn q414_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Karukia",
            "You have already completed the Path to Orc Raider.",
            "",
        ));
    }
    if !ctx.is_started() {
        return offer_trial(
            ctx,
            npc_id,
            Q414_KARUKIA,
            44,
            414,
            "Karukia",
            "Do you seek the path of an Orc Raider?",
        );
    }
    if npc_id == Q414_KARUKIA {
        if ctx.has(Q414_GOBLIN_DWELLING_MAP) && ctx.count(Q414_KURUKA_RATMAN_TOOTH) >= 10 {
            let mut out = ScriptedOutcome::none();
            out.take(Q414_GOBLIN_DWELLING_MAP)
                .take_all(Q414_KURUKA_RATMAN_TOOTH)
                .give(Q414_BETRAYER_UMBAR_REPORT, 1)
                .add_radar(Q414_UMBAR_LOC.0, Q414_UMBAR_LOC.1, Q414_UMBAR_LOC.2)
                .set_cond(3)
                .sound(SOUND_MIDDLE);
            return out.with_html(page("Karukia", "Find and punish the Umbar traitors.", ""));
        }
        return ScriptedOutcome::html_only(page(
            "Karukia",
            &format!(
                "Kuruka Ratman Teeth: {}/10.",
                ctx.count(Q414_KURUKA_RATMAN_TOOTH)
            ),
            "",
        ));
    }
    if npc_id == Q414_KASMAN
        && ctx.has(Q414_BETRAYER_UMBAR_REPORT)
        && ctx.count(Q414_HEAD_OF_BETRAYER) >= 2
    {
        let mut out = ScriptedOutcome::none();
        out.award_first_prof(
            45,
            None,
            page(
                "Kasman",
                "Your profession could not be granted. Keep the heads and try again.",
                "",
            ),
        )
        .reward_exp_sp(3200, 2360)
        .take_all(Q414_HEAD_OF_BETRAYER)
        .take(Q414_BETRAYER_UMBAR_REPORT)
        .remove_radar(Q414_UMBAR_LOC.0, Q414_UMBAR_LOC.1, Q414_UMBAR_LOC.2)
        .give(Q414_MARK_OF_RAIDER, 1)
        .sound(SOUND_FINISH)
        .exit(false);
        return out.with_html(page(
            "Kasman",
            "You have completed the Path to Orc Raider and become an Orc Raider.",
            "",
        ));
    }
    if npc_id == Q414_KASMAN {
        return ScriptedOutcome::html_only(page(
            "Kasman",
            &format!("Heads of Betrayers: {}/2.", ctx.count(Q414_HEAD_OF_BETRAYER)),
            "",
        ));
    }
    ScriptedOutcome::html_only(page("Quest", "Continue your trial.", ""))
}

fn q414_on_kill(
    ctx: &ScriptedContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    if !ctx.is_started() {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    if npc_id == Q414_GOBLIN_TOMB_RAIDER_LEADER
        && ctx.has(Q414_GOBLIN_DWELLING_MAP)
        && ctx.count(Q414_KURUKA_RATMAN_TOOTH) < 10
        && ctx.count(Q414_GREEN_BLOOD) < 40
    {
        let blood = ctx.count(Q414_GREEN_BLOOD);
        if blood > 20 && rng() < (blood.saturating_sub(20) as f64) * 0.05 {
            out.take_all(Q414_GREEN_BLOOD)
                .spawn(Q414_KURUKA_RATMAN_LEADER);
        } else {
            out.give(Q414_GREEN_BLOOD, 1).sound(SOUND_ITEMGET);
        }
    } else if npc_id == Q414_KURUKA_RATMAN_LEADER
        && ctx.has(Q414_GOBLIN_DWELLING_MAP)
        && ctx.count(Q414_KURUKA_RATMAN_TOOTH) < 10
    {
        out.take_all(Q414_GREEN_BLOOD)
            .give(Q414_KURUKA_RATMAN_TOOTH, 1);
        if ctx.count(Q414_KURUKA_RATMAN_TOOTH).saturating_add(1) == 10 {
            out.set_cond(2).sound(SOUND_MIDDLE);
        } else {
            out.sound(SOUND_ITEMGET);
        }
    } else if npc_id == Q414_UMBAR_ORC
        && ctx.has(Q414_BETRAYER_UMBAR_REPORT)
        && ctx.count(Q414_HEAD_OF_BETRAYER) < 2
    {
        out.give(Q414_HEAD_OF_BETRAYER, 1);
        if ctx.count(Q414_HEAD_OF_BETRAYER).saturating_add(1) == 2 {
            out.set_cond(4).sound(SOUND_MIDDLE);
        } else {
            out.sound(SOUND_ITEMGET);
        }
    }
    out
}

// ============================================================================
// Q415: Path to Monk
// ============================================================================

fn q415_final_total(ctx: &ScriptedContext) -> i64 {
    Q415_FINAL_TROPHIES
        .iter()
        .fold(0_i64, |acc, &item| acc.saturating_add(ctx.count(item)))
}

fn q415_fill(
    out: &mut ScriptedOutcome,
    ctx: &ScriptedContext,
    pouch: i32,
    full: i32,
    trophy: i32,
    need: i64,
) {
    if ctx.count(trophy) == need.saturating_sub(1) {
        out.take_all(trophy)
            .take(pouch)
            .give(full, 1)
            .sound(SOUND_MIDDLE);
    } else {
        out.give(trophy, 1).sound(SOUND_ITEMGET);
    }
}

fn q415_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() {
        return ScriptedOutcome::none();
    }
    start_trial(
        ctx,
        44,
        Q415_TOTEM,
        Q415_POMEGRANATE,
        "Gantaki Zu Urutu",
        "Take this Pomegranate to Rosheek.",
    )
}

fn q415_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Gantaki Zu Urutu",
            "You have already completed the Path to Monk.",
            "",
        ));
    }
    if !ctx.is_started() {
        return offer_trial(
            ctx,
            npc_id,
            Q415_GANTAKI,
            44,
            415,
            "Gantaki Zu Urutu",
            "Do you seek the path of a Monk?",
        );
    }
    if npc_id == Q415_ROSHEEK {
        if ctx.has(Q415_POMEGRANATE) {
            let mut out = ScriptedOutcome::none();
            out.take(Q415_POMEGRANATE).give(Q415_P1, 1).set_cond(2);
            return out.with_html(page(
                "Rosheek",
                "Fill the first pouch with Kasha Bear Claws.",
                "",
            ));
        }
        if ctx.has(Q415_P1F) {
            let mut out = ScriptedOutcome::none();
            out.take(Q415_P1F).give(Q415_P2, 1).set_cond(4);
            return out.with_html(page(
                "Rosheek",
                "Fill the second pouch with Kasha Blade Spider Talons.",
                "",
            ));
        }
        if ctx.has(Q415_P2F) {
            let mut out = ScriptedOutcome::none();
            out.take(Q415_P2F).give(Q415_P3, 1).set_cond(6);
            return out.with_html(page(
                "Rosheek",
                "Fill the third pouch with Scarlet Salamander Scales.",
                "",
            ));
        }
        if ctx.has(Q415_P3F) {
            let mut out = ScriptedOutcome::none();
            out.take(Q415_P3F)
                .give(Q415_FIERY, 1)
                .give(Q415_ROSHEEK_LETTER, 1)
                .set_cond(8);
            return out.with_html(page("Rosheek", "Return to Gantaki.", ""));
        }
        return ScriptedOutcome::html_only(page("Rosheek", "Continue filling your pouch.", ""));
    }
    if npc_id == Q415_GANTAKI {
        if ctx.has(Q415_FIERY) && ctx.has(Q415_ROSHEEK_LETTER) {
            let mut out = ScriptedOutcome::none();
            out.take(Q415_ROSHEEK_LETTER)
                .give(Q415_GANTAKI_LETTER, 1)
                .set_cond(9);
            return out.with_html(page("Gantaki Zu Urutu", "Take my letter to Kasman.", ""));
        }
        return ScriptedOutcome::html_only(page(
            "Gantaki Zu Urutu",
            "Complete Rosheek's trials.",
            "",
        ));
    }
    if npc_id == Q415_KASMAN {
        if ctx.has(Q415_GANTAKI_LETTER) {
            let mut out = ScriptedOutcome::none();
            out.take(Q415_GANTAKI_LETTER).give(Q415_FIG, 1).set_cond(10);
            return out.with_html(page("Kasman", "Take this fig to Toruku.", ""));
        }
        if ctx.has(Q415_IRON) && ctx.has(Q415_FIERY) && ctx.has(Q415_TORUKU_LETTER) {
            let mut out = ScriptedOutcome::none();
            out.award_first_prof(
                47,
                None,
                page(
                    "Kasman",
                    "Your profession could not be granted. Keep the scrolls and try again.",
                    "",
                ),
            )
            .reward_exp_sp(3200, 3380)
            .take(Q415_IRON)
            .take(Q415_FIERY)
            .take(Q415_TORUKU_LETTER)
            .give(Q415_TOTEM, 1)
            .sound(SOUND_FINISH)
            .exit(false);
            return out.with_html(page(
                "Kasman",
                "You have completed the Path to Monk and become a Monk.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page("Kasman", "Complete Toruku's trial.", ""));
    }
    if npc_id == Q415_TORUKU {
        if ctx.has(Q415_FIG) {
            let mut out = ScriptedOutcome::none();
            out.take(Q415_FIG).give(Q415_P4, 1).set_cond(11);
            return out.with_html(page(
                "Toruku",
                "Fill the fourth pouch with the four kinds of trophies.",
                "",
            ));
        }
        if ctx.has(Q415_P4F) {
            let mut out = ScriptedOutcome::none();
            out.take(Q415_P4F)
                .give(Q415_IRON, 1)
                .give(Q415_TORUKU_LETTER, 1)
                .set_cond(13);
            return out.with_html(page("Toruku", "Take my letter to Kasman.", ""));
        }
        return ScriptedOutcome::html_only(page(
            "Toruku",
            &format!("Fourth pouch trophies: {}/12.", q415_final_total(ctx)),
            "",
        ));
    }
    ScriptedOutcome::html_only(page("Quest", "Continue your trial.", ""))
}

fn q415_on_kill(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if !ctx.is_started() {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    if npc_id == Q415_BEAR && ctx.has(Q415_P1) {
        q415_fill(&mut out, ctx, Q415_P1, Q415_P1F, Q415_BEAR_CLAW, 5);
    } else if npc_id == Q415_SPIDER && ctx.has(Q415_P2) {
        q415_fill(&mut out, ctx, Q415_P2, Q415_P2F, Q415_SPIDER_TALON, 5);
    } else if npc_id == Q415_SALAMANDER && ctx.has(Q415_P3) {
        q415_fill(&mut out, ctx, Q415_P3, Q415_P3F, Q415_SALAMANDER_SCALE, 5);
    } else if ctx.has(Q415_P4) {
        let trophy = match npc_id {
            17 => Some(1609),
            359 => Some(1610),
            24 => Some(1611),
            14 => Some(1612),
            _ => None,
        };
        if let Some(trophy) = trophy {
            if ctx.count(trophy) >= 3 {
                return out;
            }
            if q415_final_total(ctx) >= 11 {
                for &item in Q415_FINAL_TROPHIES {
                    out.take_all(item);
                }
                out.take(Q415_P4).give(Q415_P4F, 1).sound(SOUND_MIDDLE);
            } else {
                out.give(trophy, 1).sound(SOUND_ITEMGET);
            }
        }
    }
    out
}

// ============================================================================
// Q416: Path to Orc Shaman
// ============================================================================

fn q416_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        return start_trial(
            ctx,
            49,
            Q416_MEDIUM,
            Q416_FIRE,
            "Tataru Zu Hestui",
            "Bring the three fiery offerings.",
        );
    }
    if event == "claw" && ctx.has(Q416_MASK) && ctx.has(Q416_EGG2) {
        let mut out = ScriptedOutcome::none();
        out.take(Q416_MASK)
            .take(Q416_EGG2)
            .give(Q416_CLAW, 1)
            .set_cond(4);
        return out.with_html(page("Hestui Totem Spirit", "Take the claw to Tataru.", ""));
    }
    if event == "letter" && ctx.has(Q416_CLAW) {
        let mut out = ScriptedOutcome::none();
        out.take(Q416_CLAW).give(Q416_LETTER, 1).set_cond(5);
        return out.with_html(page("Tataru Zu Hestui", "Take my letter to Umos.", ""));
    }
    if event == "net" && ctx.has(Q416_CAULDRON) {
        let mut out = ScriptedOutcome::none();
        out.take(Q416_CAULDRON).give(Q416_NET, 1).set_cond(9);
        return out.with_html(page(
            "Duda-Mara Totem Spirit",
            "Capture the Durka Spirit.",
            "",
        ));
    }
    ScriptedOutcome::none()
}

fn q416_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Tataru Zu Hestui",
            "You have already completed the Path to Orc Shaman.",
            "",
        ));
    }
    if !ctx.is_started() {
        return offer_trial(
            ctx,
            npc_id,
            Q416_TATARU,
            49,
            416,
            "Tataru Zu Hestui",
            "Do you seek the path of an Orc Shaman?",
        );
    }
    if npc_id == Q416_TATARU {
        if ctx.has(Q416_FIRE) && ctx.has(Q416_PELT) && ctx.has(Q416_HUSK) && ctx.has(Q416_EGG1) {
            let mut out = ScriptedOutcome::none();
            out.take(Q416_FIRE)
                .take(Q416_PELT)
                .take(Q416_HUSK)
                .take(Q416_EGG1)
                .give(Q416_MASK, 1)
                .give(Q416_EGG2, 1)
                .set_cond(3);
            return out.with_html(page(
                "Tataru Zu Hestui",
                "Take the mask and egg to the Hestui spirit.",
                "",
            ));
        }
        if ctx.has(Q416_CLAW) {
            return ScriptedOutcome::html_only(page(
                "Tataru Zu Hestui",
                "Present the claw.",
                &link(416, "letter", "Receive Tataru’s Letter."),
            ));
        }
        return ScriptedOutcome::html_only(page(
            "Tataru Zu Hestui",
            "Continue the fiery offering.",
            "",
        ));
    }
    if npc_id == Q416_HESTUI {
        if ctx.has(Q416_MASK) && ctx.has(Q416_EGG2) {
            return ScriptedOutcome::html_only(page(
                "Hestui Totem Spirit",
                "Offer the mask and egg.",
                &link(416, "claw", "Receive the Totem Spirit Claw."),
            ));
        }
        return ScriptedOutcome::html_only(page(
            "Hestui Totem Spirit",
            "Continue Umos's trial.",
            "",
        ));
    }
    if npc_id == Q416_UMOS {
        if ctx.has(Q416_LETTER) {
            let mut out = ScriptedOutcome::none();
            out.take(Q416_LETTER).give(Q416_FLAME, 1).set_cond(6);
            return out.with_html(page("Umos", "Bring three Grizzly Blood.", ""));
        }
        if ctx.has(Q416_FLAME) && ctx.count(Q416_BLOOD) >= 3 {
            let mut out = ScriptedOutcome::none();
            out.take(Q416_FLAME)
                .take_all(Q416_BLOOD)
                .give(Q416_CAULDRON, 1)
                .set_cond(8);
            return out.with_html(page("Umos", "Take the Blood Cauldron to Duda-Mara.", ""));
        }
        if ctx.has(Q416_TOTEM_BLOOD) {
            let mut out = ScriptedOutcome::none();
            out.award_first_prof(
                50,
                None,
                page(
                    "Umos",
                    "Your profession could not be granted. Keep the Totem Spirit Blood and try again.",
                    "",
                ),
            )
            .reward_exp_sp(3200, 2600)
            .take_all(Q416_TOTEM_BLOOD)
            .give(Q416_MEDIUM, 1)
            .sound(SOUND_FINISH)
            .exit(false);
            return out.with_html(page(
                "Umos",
                "You have completed the Path to Orc Shaman and become an Orc Shaman.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page(
            "Umos",
            &format!("Grizzly Blood: {}/3.", ctx.count(Q416_BLOOD)),
            "",
        ));
    }
    if npc_id == Q416_DUDA {
        if ctx.has(Q416_CAULDRON) {
            return ScriptedOutcome::html_only(page(
                "Duda-Mara Totem Spirit",
                "Offer the Blood Cauldron.",
                &link(416, "net", "Receive the Spirit Net."),
            ));
        }
        if ctx.has(Q416_NET) {
            return ScriptedOutcome::html_only(page(
                "Duda-Mara Totem Spirit",
                &format!("Durka Parasites: {}/8.", ctx.count(Q416_PARASITES)),
                "",
            ));
        }
        if ctx.has(Q416_BOUND) {
            let mut out = ScriptedOutcome::none();
            out.take(Q416_BOUND).give(Q416_TOTEM_BLOOD, 1).set_cond(11);
            return out.with_html(page(
                "Duda-Mara Totem Spirit",
                "Take the Totem Spirit Blood to Umos.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page(
            "Duda-Mara Totem Spirit",
            "Continue the trial.",
            "",
        ));
    }
    ScriptedOutcome::html_only(page("Quest", "Continue your trial.", ""))
}

fn q416_on_kill(
    ctx: &ScriptedContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    if !ctx.is_started() {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    if npc_id == Q416_BEAR && ctx.has(Q416_FIRE) && !ctx.has(Q416_PELT) {
        out.give(Q416_PELT, 1).sound(SOUND_ITEMGET);
    } else if npc_id == Q416_SPIDER && ctx.has(Q416_FIRE) && !ctx.has(Q416_HUSK) {
        out.give(Q416_HUSK, 1).sound(SOUND_ITEMGET);
    } else if npc_id == Q416_SALAMANDER && ctx.has(Q416_FIRE) && !ctx.has(Q416_EGG1) {
        out.give(Q416_EGG1, 1).sound(SOUND_MIDDLE);
    } else if npc_id == Q416_GRIZZLY && ctx.has(Q416_FLAME) && ctx.count(Q416_BLOOD) < 3 {
        let next = ctx.count(Q416_BLOOD).saturating_add(1);
        out.give(Q416_BLOOD, 1)
            .sound(if next == 3 { SOUND_MIDDLE } else { SOUND_ITEMGET });
    } else if matches!(npc_id, 38 | 43) && ctx.has(Q416_NET) && !ctx.has(Q416_BOUND) {
        let parasites = ctx.count(Q416_PARASITES);
        let roll = rng();
        if parasites >= 7 || (parasites == 5 && roll < 0.1) || (parasites == 6 && roll < 0.2) {
            out.take_all(Q416_PARASITES)
                .spawn(Q416_DURKA)
                .sound(SOUND_ITEMGET);
        } else {
            out.give(Q416_PARASITES, 1).sound(SOUND_ITEMGET);
        }
    } else if npc_id == Q416_DURKA && ctx.has(Q416_NET) && !ctx.has(Q416_BOUND) {
        out.take(Q416_NET)
            .take_all(Q416_PARASITES)
            .give(Q416_BOUND, 1)
            .set_cond(10)
            .sound(SOUND_MIDDLE);
    }
    out
}

// ============================================================================
// Q417: Path to Scavenger
// ============================================================================

fn q417_assign(
    out: &mut ScriptedOutcome,
    rng: &mut impl FnMut() -> f64,
) -> &'static ScavengerJob {
    let r = rng();
    let idx = if !r.is_finite() || r <= 0.0 {
        0
    } else {
        (r * 3.0).floor() as usize
    };
    let job = match idx {
        0 => &Q417_JOB_BRONK,
        1 => &Q417_JOB_SHARI,
        _ => &Q417_JOB_ZIMENF,
    };
    out.give(job.item, 1);
    job
}

fn q417_on_event(
    ctx: &ScriptedContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        return start_trial(
            ctx,
            53,
            Q417_RING,
            Q417_PIPPI_LETTER,
            "Pippi",
            "Take my letter to Mion.",
        );
    }
    if event == "mion" && ctx.has(Q417_PIPPI_LETTER) {
        let mut out = ScriptedOutcome::none();
        out.take(Q417_PIPPI_LETTER);
        let job = q417_assign(&mut out, rng);
        out.set_cond(2);
        return out.with_html(page("Mion", &format!("Take this errand to {}.", job.name), ""));
    }
    if event == "raut" && ctx.has(Q417_PARCEL) {
        let mut out = ScriptedOutcome::none();
        out.take(Q417_PARCEL).give(Q417_ROUT_SCROLL, 1).set_cond(10);
        return out.with_html(page("Raut", "Take the teleport scroll to Torai.", ""));
    }
    if event == "torai" && ctx.has(Q417_ROUT_SCROLL) {
        let mut out = ScriptedOutcome::none();
        out.take(Q417_ROUT_SCROLL).give(Q417_UNDIES, 1).set_cond(11);
        return out.with_html(page("Torai", "Take the Succubus Undies to Raut.", ""));
    }
    ScriptedOutcome::none()
}

fn q417_on_talk(
    ctx: &ScriptedContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Pippi",
            "You have already completed the Path to Scavenger.",
            "",
        ));
    }
    if !ctx.is_started() {
        return offer_trial(
            ctx,
            npc_id,
            Q417_PIPPI,
            53,
            417,
            "Pippi",
            "Do you seek the path of a Scavenger?",
        );
    }
    if npc_id == Q417_MION {
        if ctx.has(Q417_PIPPI_LETTER) {
            return ScriptedOutcome::html_only(page(
                "Mion",
                "Pippi sent you?",
                &link(417, "mion", "Accept Mion’s errand."),
            ));
        }
        if let Some(job) = Q417_JOBS.iter().find(|j| ctx.has(j.item) || ctx.has(j.pay)) {
            if ctx.has(job.item) {
                return ScriptedOutcome::html_only(page(
                    "Mion",
                    &format!("Take the errand to {}.", job.name),
                    "",
                ));
            }
            if ctx.has(job.pay) {
                let mut out = ScriptedOutcome::none();
                out.take(job.pay);
                let done = ctx.get_int("mionJobs").saturating_add(1);
                out.set_var("mionJobs", done);
                if done >= 3 {
                    out.give(Q417_MION_LETTER, 1).set_cond(4);
                    return out.with_html(page("Mion", "Take my letter to Toma.", ""));
                }
                let next = q417_assign(&mut out, rng);
                return out.with_html(page(
                    "Mion",
                    &format!("Another errand: visit {}.", next.name),
                    "",
                ));
            }
        }
        return ScriptedOutcome::html_only(page("Mion", "Complete an errand.", ""));
    }
    if let Some(job) = Q417_JOBS
        .iter()
        .find(|j| j.npc == npc_id && ctx.has(j.item))
    {
        let mut out = ScriptedOutcome::none();
        out.take(job.item).give(job.pay, 1);
        return out.with_html(page(job.name, "Take this payment back to Mion.", ""));
    }
    if npc_id == Q417_TOMA {
        if ctx.has(Q417_MION_LETTER) {
            let mut out = ScriptedOutcome::none();
            out.take(Q417_MION_LETTER)
                .give(Q417_BEAR_PIC, 1)
                .set_cond(5);
            return out.with_html(page("Toma", "Spoil Honey Bears for five Honey Jars.", ""));
        }
        if ctx.has(Q417_BEAR_PIC) && ctx.count(Q417_HONEY) >= 5 {
            let mut out = ScriptedOutcome::none();
            out.take(Q417_BEAR_PIC)
                .take_all(Q417_HONEY)
                .give(Q417_TARANTULA_PIC, 1)
                .set_cond(7);
            return out.with_html(page("Toma", "Spoil tarantulas for twenty Beads.", ""));
        }
        if ctx.has(Q417_TARANTULA_PIC) && ctx.count(Q417_BEAD) >= 20 {
            let mut out = ScriptedOutcome::none();
            out.take(Q417_TARANTULA_PIC)
                .take_all(Q417_BEAD)
                .give(Q417_PARCEL, 1)
                .set_cond(9);
            return out.with_html(page("Toma", "Take the Bead Parcel to Raut.", ""));
        }
        return ScriptedOutcome::html_only(page(
            "Toma",
            &if ctx.has(Q417_BEAR_PIC) {
                format!("Honey Jars: {}/5.", ctx.count(Q417_HONEY))
            } else {
                format!("Beads: {}/20.", ctx.count(Q417_BEAD))
            },
            "",
        ));
    }
    if npc_id == Q417_RAUT && ctx.has(Q417_UNDIES) {
        let mut out = ScriptedOutcome::none();
        out.award_first_prof(
            54,
            None,
            page(
                "Raut",
                "Your profession could not be granted. Keep the Undies and try again.",
                "",
            ),
        )
        .reward_exp_sp(3200, 7080)
        .take(Q417_UNDIES)
        .give(Q417_RING, 1)
        .sound(SOUND_FINISH)
        .exit(false);
        return out.with_html(page(
            "Raut",
            "You have completed the Path to Scavenger and become a Scavenger.",
            "",
        ));
    }
    if npc_id == Q417_RAUT && ctx.has(Q417_PARCEL) {
        return ScriptedOutcome::html_only(page(
            "Raut",
            "Present the Bead Parcel.",
            &link(417, "raut", "Receive the teleport scroll."),
        ));
    }
    if npc_id == Q417_TORAI && ctx.has(Q417_ROUT_SCROLL) {
        return ScriptedOutcome::html_only(page(
            "Torai",
            "Present the teleport scroll.",
            &link(417, "torai", "Receive the Succubus Undies."),
        ));
    }
    ScriptedOutcome::html_only(page("Quest", "Continue your trial.", ""))
}

fn q417_on_kill(
    ctx: &ScriptedContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    if !ctx.is_started() {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    if npc_id == Q417_HUNTER_BEAR && ctx.has(Q417_BEAR_PIC) && ctx.count(Q417_HONEY) < 5 {
        let attempts = ctx.get_int("bearSearch");
        if attempts > 20 && rng() <= (attempts.saturating_sub(20) as f64) * 0.1 {
            out.set_var("bearSearch", 0).spawn(Q417_HONEY_BEAR);
        } else {
            out.set_var("bearSearch", attempts.saturating_add(1));
        }
    } else if npc_id == Q417_HONEY_BEAR && ctx.has(Q417_BEAR_PIC) && ctx.npc_is_spoil {
        let next = ctx.count(Q417_HONEY).saturating_add(1);
        out.give(Q417_HONEY, 1)
            .sound(if next == 5 { SOUND_MIDDLE } else { SOUND_ITEMGET });
    } else if matches!(npc_id, Q417_HUNTER_TARANTULA | Q417_PLUNDER_TARANTULA)
        && ctx.has(Q417_TARANTULA_PIC)
        && ctx.npc_is_spoil
        && ctx.count(Q417_BEAD) < 20
    {
        let chance = if npc_id == Q417_HUNTER_TARANTULA {
            0.5
        } else {
            0.6
        };
        if rng() < chance {
            let next = ctx.count(Q417_BEAD).saturating_add(1);
            out.give(Q417_BEAD, 1)
                .sound(if next == 20 { SOUND_MIDDLE } else { SOUND_ITEMGET });
        }
    }
    out
}

// ============================================================================
// Q418: Path to Artisan
// ============================================================================

fn q418_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        return start_trial(
            ctx,
            53,
            Q418_PASS_FINAL,
            Q418_RING,
            "Silvera",
            "Bring ten Boogle Ratman Teeth and two Leader Teeth.",
        );
    }
    if event == "letter" && ctx.has(Q418_PASS1) && !ctx.has(Q418_KLUTO_LETTER) {
        let mut out = ScriptedOutcome::none();
        out.give(Q418_KLUTO_LETTER, 1).set_cond(4);
        return out.with_html(page("Kluto", "Take my letter to Pinter.", ""));
    }
    if event == "footprint" && ctx.has(Q418_KLUTO_LETTER) {
        let mut out = ScriptedOutcome::none();
        out.take(Q418_KLUTO_LETTER)
            .give(Q418_FOOTPRINT, 1)
            .set_cond(5);
        return out.with_html(page(
            "Pinter",
            "Recover the Stolen Secret Box from Vuku Orc Fighters.",
            "",
        ));
    }
    if event == "box" && ctx.has(Q418_FOOTPRINT) && ctx.has(Q418_BOX1) {
        let mut out = ScriptedOutcome::none();
        out.take(Q418_FOOTPRINT)
            .take(Q418_BOX1)
            .give(Q418_BOX2, 1)
            .give(Q418_PASS2, 1)
            .set_cond(7);
        return out.with_html(page("Pinter", "Return to Kluto.", ""));
    }
    ScriptedOutcome::none()
}

fn q418_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Silvera",
            "You have already completed the Path to Artisan.",
            "",
        ));
    }
    if !ctx.is_started() {
        return offer_trial(
            ctx,
            npc_id,
            Q418_SILVERA,
            53,
            418,
            "Silvera",
            "Do you seek the path of an Artisan?",
        );
    }
    if npc_id == Q418_SILVERA {
        if ctx.has(Q418_RING) && ctx.count(Q418_TOOTH) >= 10 && ctx.count(Q418_BIG_TOOTH) >= 2 {
            let mut out = ScriptedOutcome::none();
            out.take_all(Q418_RING)
                .take_all(Q418_TOOTH)
                .take_all(Q418_BIG_TOOTH)
                .give(Q418_PASS1, 1)
                .set_cond(3);
            return out.with_html(page("Silvera", "Take the first pass to Kluto.", ""));
        }
        return ScriptedOutcome::html_only(page(
            "Silvera",
            &format!(
                "Boogle Ratman Teeth: {}/10; Leader Teeth: {}/2.",
                ctx.count(Q418_TOOTH),
                ctx.count(Q418_BIG_TOOTH)
            ),
            "",
        ));
    }
    if npc_id == Q418_KLUTO {
        if ctx.has(Q418_PASS1) && ctx.has(Q418_PASS2) && ctx.has(Q418_BOX2) {
            let mut out = ScriptedOutcome::none();
            out.award_first_prof(
                56,
                None,
                page(
                    "Kluto",
                    "Your profession could not be granted. Keep the passes and try again.",
                    "",
                ),
            )
            .reward_exp_sp(3200, 2790)
            .take(Q418_PASS1)
            .take(Q418_PASS2)
            .take(Q418_BOX2)
            .give(Q418_PASS_FINAL, 1)
            .sound(SOUND_FINISH)
            .exit(false);
            return out.with_html(page(
                "Kluto",
                "You have completed the Path to Artisan and become an Artisan.",
                "",
            ));
        }
        if ctx.has(Q418_PASS1) && !ctx.has(Q418_KLUTO_LETTER) {
            return ScriptedOutcome::html_only(page(
                "Kluto",
                "Accept my task.",
                &link(418, "letter", "Receive Kluto’s Letter."),
            ));
        }
        return ScriptedOutcome::html_only(page("Kluto", "Complete Pinter's task.", ""));
    }
    if npc_id == Q418_PINTER {
        if ctx.has(Q418_KLUTO_LETTER) {
            return ScriptedOutcome::html_only(page(
                "Pinter",
                "Present Kluto's Letter.",
                &link(418, "footprint", "Receive the Footprint."),
            ));
        }
        if ctx.has(Q418_FOOTPRINT) && ctx.has(Q418_BOX1) {
            return ScriptedOutcome::html_only(page(
                "Pinter",
                "Present the Stolen Secret Box.",
                &link(418, "box", "Receive the second pass."),
            ));
        }
        return ScriptedOutcome::html_only(page(
            "Pinter",
            "Recover the Stolen Secret Box from Vuku Orc Fighters.",
            "",
        ));
    }
    ScriptedOutcome::html_only(page("Quest", "Continue your trial.", ""))
}

fn q418_on_kill(
    ctx: &ScriptedContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    if !ctx.is_started() {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    if npc_id == Q418_RATMAN && ctx.has(Q418_RING) && ctx.count(Q418_TOOTH) < 10 && rng() < 0.7 {
        let next = ctx.count(Q418_TOOTH).saturating_add(1);
        out.give(Q418_TOOTH, 1).sound(
            if next == 10 && ctx.count(Q418_BIG_TOOTH) >= 2 {
                SOUND_MIDDLE
            } else {
                SOUND_ITEMGET
            },
        );
    } else if npc_id == Q418_BIG_RATMAN
        && ctx.has(Q418_RING)
        && ctx.count(Q418_BIG_TOOTH) < 2
        && rng() < 0.5
    {
        let next = ctx.count(Q418_BIG_TOOTH).saturating_add(1);
        out.give(Q418_BIG_TOOTH, 1).sound(
            if next == 2 && ctx.count(Q418_TOOTH) >= 10 {
                SOUND_MIDDLE
            } else {
                SOUND_ITEMGET
            },
        );
    } else if npc_id == Q418_VUKU
        && ctx.has(Q418_FOOTPRINT)
        && !ctx.has(Q418_BOX1)
        && rng() < 0.2
    {
        out.give(Q418_BOX1, 1).set_cond(6).sound(SOUND_MIDDLE);
    }
    out
}
