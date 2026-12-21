//! First-profession trial quests (`Q401..Q409`, Human and Elven paths).

use crate::declarative::QuestStatus;
use crate::scripted::{
    collect_drop, exchange_items, link, page, ScriptedContext, ScriptedMeta, ScriptedOutcome,
    COND_ONLY, SOUND_ACCEPT, SOUND_FINISH, SOUND_ITEMGET, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[401, 402, 403, 404, 405, 406, 407, 408, 409];

// Q401: Path to Warrior
const Q401_AURON: i32 = 7010;
const Q401_SIMPLON: i32 = 7253;
const Q401_TRACKER_SKELETON: i32 = 35;
const Q401_TRACKER_SKELETON_LEADER: i32 = 42;
const Q401_POISON_SPIDER: i32 = 38;
const Q401_ARACHNID_SPIDER: i32 = 43;
const Q401_AURONS_LETTER: i32 = 1138;
const Q401_WARRIOR_GUILD_MARK: i32 = 1139;
const Q401_RUSTED_SWORD_1: i32 = 1140;
const Q401_RUSTED_SWORD_2: i32 = 1141;
const Q401_RUSTED_SWORD_3: i32 = 1142;
const Q401_SIMPLONS_LETTER: i32 = 1143;
const Q401_POISON_SPIDER_LEG: i32 = 1144;
const Q401_MEDALLION_OF_WARRIOR: i32 = 1145;

// Q402: Path to Knight
const Q402_SIR_KLAUS: i32 = 7417;
const Q402_SIR_ARON: i32 = 7332;
const Q402_SIR_COLLIN: i32 = 7289;
const Q402_SIR_KYLE: i32 = 7379;
const Q402_SIR_DRYSTAN: i32 = 7037;
const Q402_SIR_JEREMY: i32 = 7039;
const Q402_SIR_HEROD: i32 = 7031;
const Q402_HINEN: i32 = 7311;
const Q402_ROSHEEK: i32 = 7653;
const Q402_MARK_OF_ESQUIRE: i32 = 1271;
const Q402_SWORD_OF_RITUAL: i32 = 1161;
const Q402_COINS: &[i32] = &[1162, 1163, 1164, 1165, 1166, 1167];

struct KnightAssignment {
    event: &'static str,
    npc: i32,
    mark: i32,
    item: i32,
    coin: i32,
    needed: i64,
    mobs: &'static [i32],
    chance: f64,
    title: &'static str,
    item_name: &'static str,
}

const Q402_ASSIGNMENTS: &[KnightAssignment] = &[
    KnightAssignment {
        event: "aron",
        npc: Q402_SIR_ARON,
        mark: 1168,
        item: 1169,
        coin: 1162,
        needed: 10,
        mobs: &[775],
        chance: 1.0,
        title: "Sir Aron",
        item_name: "Bugbear Necklaces",
    },
    KnightAssignment {
        event: "collin",
        npc: Q402_SIR_COLLIN,
        mark: 1170,
        item: 1171,
        coin: 1163,
        needed: 12,
        mobs: &[5024],
        chance: 1.0,
        title: "Sir Collin",
        item_name: "Einhasad Crucifixes",
    },
    KnightAssignment {
        event: "kyle",
        npc: Q402_SIR_KYLE,
        mark: 1172,
        item: 1173,
        coin: 1164,
        needed: 20,
        mobs: &[38, 43, 50],
        chance: 1.0,
        title: "Sir Kyle",
        item_name: "Poison Spider Legs",
    },
    KnightAssignment {
        event: "drystan",
        npc: Q402_SIR_DRYSTAN,
        mark: 1174,
        item: 1175,
        coin: 1165,
        needed: 20,
        mobs: &[24, 27, 30],
        chance: 0.5,
        title: "Sir Drystan",
        item_name: "Lizardman Totems",
    },
    KnightAssignment {
        event: "jeremy",
        npc: Q402_SIR_JEREMY,
        mark: 1176,
        item: 1177,
        coin: 1166,
        needed: 20,
        mobs: &[103, 106, 108],
        chance: 0.4,
        title: "Sir Jeremy",
        item_name: "Giant Spider Husks",
    },
    KnightAssignment {
        event: "herod",
        npc: Q402_SIR_HEROD,
        mark: 1178,
        item: 1179,
        coin: 1167,
        needed: 10,
        mobs: &[404],
        chance: 1.0,
        title: "Sir Herod",
        item_name: "Horrible Skulls",
    },
];

// Q403: Path to Rogue
const Q403_BEZIQUE: i32 = 7379;
const Q403_NETI: i32 = 7425;
const Q403_CATS_EYE_BANDIT: i32 = 5038;
const Q403_BEZIQUES_LETTER: i32 = 1180;
const Q403_NETIS_BOW: i32 = 1181;
const Q403_NETIS_DAGGER: i32 = 1182;
const Q403_SPARTOI_BONES: i32 = 1183;
const Q403_HORSESHOE_OF_LIGHT: i32 = 1184;
const Q403_WANTED_BILL: i32 = 1185;
const Q403_STOLEN_ITEMS: [i32; 4] = [1186, 1187, 1188, 1189];
const Q403_BEZIQUES_RECOMMENDATION: i32 = 1190;

// Q404: Path to Wizard
const Q404_PARINA: i32 = 7391;
const Q404_EARTH_SNAKE: i32 = 7409;
const Q404_WASTELAND_LIZARDMAN: i32 = 7410;
const Q404_FLAME_SALAMANDER: i32 = 7411;
const Q404_WIND_SYLPH: i32 = 7412;
const Q404_WATER_UNDINE: i32 = 7413;
const Q404_RED_BEAR: i32 = 21;
const Q404_RATMAN_WARRIOR: i32 = 359;
const Q404_WATER_SEER: i32 = 5030;
const Q404_MAP_OF_LUSTER: i32 = 1280;
const Q404_KEY_OF_FLAME: i32 = 1281;
const Q404_FLAME_EARRING: i32 = 1282;
const Q404_BROKEN_BRONZE_MIRROR: i32 = 1283;
const Q404_WIND_FEATHER: i32 = 1284;
const Q404_WIND_BANGLE: i32 = 1285;
const Q404_RAMAS_DIARY: i32 = 1286;
const Q404_SPARKLE_PEBBLE: i32 = 1287;
const Q404_WATER_NECKLACE: i32 = 1288;
const Q404_RUST_GOLD_COIN: i32 = 1289;
const Q404_RED_SOIL: i32 = 1290;
const Q404_EARTH_RING: i32 = 1291;
const Q404_BEAD_OF_SEASON: i32 = 1292;

// Q405: Path to Cleric
const Q405_ZIGAUNT: i32 = 7022;
const Q405_GALLINT: i32 = 7017;
const Q405_VIVYAN: i32 = 7030;
const Q405_SIMPLON: i32 = 7253;
const Q405_PRAGA: i32 = 7333;
const Q405_LIONEL: i32 = 7408;
const Q405_RUIN_ZOMBIE: i32 = 26;
const Q405_RUIN_ZOMBIE_LEADER: i32 = 29;
const Q405_LETTER_OF_ORDER_1: i32 = 1191;
const Q405_LETTER_OF_ORDER_2: i32 = 1192;
const Q405_BOOK_OF_LIONEL: i32 = 1193;
const Q405_BOOK_OF_VIVYAN: i32 = 1194;
const Q405_BOOK_OF_SIMPLON: i32 = 1195;
const Q405_BOOK_OF_PRAGA: i32 = 1196;
const Q405_CERTIFICATE_OF_GALLINT: i32 = 1197;
const Q405_PENDANT_OF_MOTHER: i32 = 1198;
const Q405_NECKLACE_OF_MOTHER: i32 = 1199;
const Q405_LIONEL_COVENANT: i32 = 1200;
const Q405_MARK_OF_FAITH: i32 = 1201;

// Q406: Path to Elven Knight
const Q406_SORIUS: i32 = 7327;
const Q406_KLUTO: i32 = 7317;
const Q406_TOPAZ_MOBS: &[i32] = &[35, 42, 45, 51, 54, 60];
const Q406_OL_MAHUM_NOVICE: i32 = 782;
const Q406_SORIUS_LETTER: i32 = 1202;
const Q406_KLUTO_BOX: i32 = 1203;
const Q406_ELVEN_KNIGHT_BROOCH: i32 = 1204;
const Q406_TOPAZ_PIECE: i32 = 1205;
const Q406_EMERALD_PIECE: i32 = 1206;
const Q406_KLUTO_MEMO: i32 = 1276;

// Q407: Path to Elven Scout
const Q407_REISA: i32 = 7328;
const Q407_BABENCO: i32 = 7334;
const Q407_MORETTI: i32 = 7337;
const Q407_PRIAS: i32 = 7426;
const Q407_OL_MAHUM_PATROL: i32 = 53;
const Q407_OL_MAHUM_SENTRY: i32 = 5031;
const Q407_REISAS_LETTER: i32 = 1207;
const Q407_TORN_LETTERS: &[i32] = &[1208, 1209, 1210, 1211];
const Q407_MORETTIS_HERB: i32 = 1212;
const Q407_MORETTIS_LETTER: i32 = 1214;
const Q407_PRIAS_LETTER: i32 = 1215;
const Q407_HONORARY_GUARD: i32 = 1216;
const Q407_REISAS_RECOMMENDATION: i32 = 1217;
const Q407_RUSTED_KEY: i32 = 1293;

// Q408: Path to Elven Wizard
const Q408_ROSELLA: i32 = 7414;
const Q408_GREENIS: i32 = 7157;
const Q408_THALIA: i32 = 7371;
const Q408_NORTHWIND: i32 = 7423;
const Q408_PINCER_SPIDER: i32 = 466;
const Q408_DRYAD_ELDER: i32 = 19;
const Q408_SUKAR_WERERAT_LEADER: i32 = 47;
const Q408_ROSELLAS_LETTER: i32 = 1218;
const Q408_RED_DOWN: i32 = 1219;
const Q408_MAGICAL_POWERS_RUBY: i32 = 1220;
const Q408_PURE_AQUAMARINE: i32 = 1221;
const Q408_APPETIZING_APPLE: i32 = 1222;
const Q408_GOLD_LEAVES: i32 = 1223;
const Q408_IMMORTAL_LOVE: i32 = 1224;
const Q408_AMETHYST: i32 = 1225;
const Q408_NOBILITY_AMETHYST: i32 = 1226;
const Q408_FERTILITY_PERIDOT: i32 = 1229;
const Q408_ETERNITY_DIAMOND: i32 = 1230;
const Q408_CHARM_OF_GRAIN: i32 = 1272;
const Q408_SAP_OF_MOTHER_TREE: i32 = 1273;
const Q408_LUCKY_POTPOURI: i32 = 1274;

// Q409: Path to Elven Oracle
const Q409_MANUEL: i32 = 7293;
const Q409_ALLANA: i32 = 7424;
const Q409_PERRIN: i32 = 7428;
const Q409_LIZARDMAN_WARRIOR: i32 = 5032;
const Q409_LIZARDMAN_SCOUT: i32 = 5033;
const Q409_LIZARDMAN: i32 = 5034;
const Q409_TAMATO: i32 = 5035;
const Q409_CRYSTAL_MEDALLION: i32 = 1231;
const Q409_MONEY_OF_SWINDLER: i32 = 1232;
const Q409_DIARY_OF_ALLANA: i32 = 1233;
const Q409_LIZARD_CAPTAIN_ORDER: i32 = 1234;
const Q409_LEAF_OF_ORACLE: i32 = 1235;
const Q409_HALF_OF_DIARY: i32 = 1236;
const Q409_TAMATOS_NECKLACE: i32 = 1275;

struct DropSpec {
    item_id: i32,
    needed: i64,
    chance: f64,
    done_cond: Option<i32>,
}

fn collect_with_sound(
    out: &mut ScriptedOutcome,
    ctx: &ScriptedContext,
    spec: DropSpec,
    rng: &mut impl FnMut() -> f64,
) {
    let (dropped, done) = collect_drop(out, ctx, spec.item_id, spec.needed, spec.chance, rng);
    if done {
        if let Some(cond) = spec.done_cond {
            out.set_cond(cond);
        }
        out.sound(SOUND_MIDDLE);
    } else if dropped || ctx.has(spec.item_id) {
        out.sound(SOUND_ITEMGET);
    }
}

pub fn meta(id: i32) -> Option<ScriptedMeta> {
    match id {
        401 => Some(ScriptedMeta {
            id: 401,
            name: "Path to Warrior",
            npcs: &[Q401_AURON, Q401_SIMPLON],
            start_npcs: &[Q401_AURON],
            kill_npcs: &[
                Q401_TRACKER_SKELETON,
                Q401_TRACKER_SKELETON_LEADER,
                Q401_POISON_SPIDER,
                Q401_ARACHNID_SPIDER,
            ],
            quest_items: &[1138, 1139, 1140, 1141, 1142, 1143, 1144],
            quest_spawns: &[],
            relevant_items: &[1138, 1139, 1140, 1142, 1143, 1144],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: true,
        }),
        402 => Some(ScriptedMeta {
            id: 402,
            name: "Path to Knight",
            npcs: &[
                Q402_SIR_KLAUS,
                Q402_SIR_ARON,
                Q402_SIR_COLLIN,
                Q402_SIR_KYLE,
                Q402_SIR_DRYSTAN,
                Q402_SIR_JEREMY,
                Q402_SIR_HEROD,
                Q402_HINEN,
                Q402_ROSHEEK,
            ],
            start_npcs: &[Q402_SIR_KLAUS],
            kill_npcs: &[775, 5024, 38, 43, 50, 24, 27, 30, 103, 106, 108, 404],
            quest_items: &[
                1162, 1163, 1164, 1165, 1166, 1167, 1168, 1169, 1170, 1171, 1172, 1173, 1174, 1175,
                1176, 1177, 1178, 1179,
            ],
            quest_spawns: &[],
            relevant_items: &[
                1271, 1162, 1163, 1164, 1165, 1166, 1167, 1168, 1169, 1170, 1171, 1172, 1173, 1174,
                1175, 1176, 1177, 1178, 1179,
            ],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        403 => Some(ScriptedMeta {
            id: 403,
            name: "Path to Rogue",
            npcs: &[Q403_BEZIQUE, Q403_NETI],
            start_npcs: &[Q403_BEZIQUE],
            kill_npcs: &[Q403_CATS_EYE_BANDIT, 35, 42, 45, 51, 54, 60],
            quest_items: &[1180, 1181, 1182, 1183, 1184, 1185, 1186, 1187, 1188, 1189],
            quest_spawns: &[],
            relevant_items: &[1180, 1181, 1182, 1183, 1184, 1185, 1186, 1187, 1188, 1189],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: true,
        }),
        404 => Some(ScriptedMeta {
            id: 404,
            name: "Path to Wizard",
            npcs: &[
                Q404_PARINA,
                Q404_EARTH_SNAKE,
                Q404_WASTELAND_LIZARDMAN,
                Q404_FLAME_SALAMANDER,
                Q404_WIND_SYLPH,
                Q404_WATER_UNDINE,
            ],
            start_npcs: &[Q404_PARINA],
            kill_npcs: &[Q404_RED_BEAR, Q404_RATMAN_WARRIOR, Q404_WATER_SEER],
            quest_items: &[
                1280, 1281, 1282, 1283, 1284, 1285, 1286, 1287, 1288, 1289, 1290, 1291,
            ],
            quest_spawns: &[],
            relevant_items: &[
                1280, 1281, 1282, 1283, 1284, 1285, 1286, 1287, 1288, 1289, 1290, 1291, 1292,
            ],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        405 => Some(ScriptedMeta {
            id: 405,
            name: "Path to Cleric",
            npcs: &[
                Q405_ZIGAUNT,
                Q405_GALLINT,
                Q405_VIVYAN,
                Q405_SIMPLON,
                Q405_PRAGA,
                Q405_LIONEL,
            ],
            start_npcs: &[Q405_ZIGAUNT],
            kill_npcs: &[Q405_RUIN_ZOMBIE, Q405_RUIN_ZOMBIE_LEADER],
            quest_items: &[1191, 1192, 1193, 1194, 1195, 1196, 1197, 1198, 1199, 1200],
            quest_spawns: &[],
            relevant_items: &[
                1191, 1192, 1193, 1194, 1195, 1196, 1197, 1198, 1199, 1200, 1201,
            ],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        406 => Some(ScriptedMeta {
            id: 406,
            name: "Path to Elven Knight",
            npcs: &[Q406_SORIUS, Q406_KLUTO],
            start_npcs: &[Q406_SORIUS],
            kill_npcs: &[35, 42, 45, 51, 54, 60, Q406_OL_MAHUM_NOVICE],
            quest_items: &[1202, 1203, 1205, 1206, 1276],
            quest_spawns: &[],
            relevant_items: &[1202, 1203, 1204, 1205, 1206, 1276],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        407 => Some(ScriptedMeta {
            id: 407,
            name: "Path to Elven Scout",
            npcs: &[Q407_REISA, Q407_BABENCO, Q407_MORETTI, Q407_PRIAS],
            start_npcs: &[Q407_REISA],
            kill_npcs: &[Q407_OL_MAHUM_PATROL, Q407_OL_MAHUM_SENTRY],
            quest_items: &[
                1207, 1208, 1209, 1210, 1211, 1212, 1213, 1214, 1215, 1216, 1293,
            ],
            quest_spawns: &[],
            relevant_items: &[
                1207, 1208, 1209, 1210, 1211, 1212, 1214, 1215, 1216, 1217, 1293,
            ],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        408 => Some(ScriptedMeta {
            id: 408,
            name: "Path to Elven Wizard",
            npcs: &[Q408_ROSELLA, Q408_GREENIS, Q408_THALIA, Q408_NORTHWIND],
            start_npcs: &[Q408_ROSELLA],
            kill_npcs: &[
                Q408_PINCER_SPIDER,
                Q408_DRYAD_ELDER,
                Q408_SUKAR_WERERAT_LEADER,
            ],
            quest_items: &[
                1218, 1219, 1220, 1221, 1222, 1223, 1224, 1225, 1226, 1227, 1228, 1229, 1272, 1273,
                1274,
            ],
            quest_spawns: &[],
            relevant_items: &[
                1218, 1219, 1220, 1221, 1222, 1223, 1224, 1225, 1226, 1229, 1230, 1272, 1273, 1274,
            ],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        409 => Some(ScriptedMeta {
            id: 409,
            name: "Path to Elven Oracle",
            npcs: &[Q409_MANUEL, Q409_ALLANA, Q409_PERRIN],
            start_npcs: &[Q409_MANUEL],
            kill_npcs: &[
                Q409_LIZARDMAN_WARRIOR,
                Q409_LIZARDMAN_SCOUT,
                Q409_LIZARDMAN,
                Q409_TAMATO,
            ],
            quest_items: &[1231, 1232, 1233, 1234, 1236, 1275],
            quest_spawns: &[
                Q409_LIZARDMAN_WARRIOR,
                Q409_LIZARDMAN_SCOUT,
                Q409_LIZARDMAN,
                Q409_TAMATO,
            ],
            relevant_items: &[1231, 1232, 1233, 1234, 1235, 1236, 1275],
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
        401 => match event {
            "start" | "forge" => Some(Q401_AURON),
            "guild" => Some(Q401_SIMPLON),
            _ => None,
        },
        402 => match event {
            "start" | "finish" => Some(Q402_SIR_KLAUS),
            _ => Q402_ASSIGNMENTS
                .iter()
                .find(|a| a.event == event)
                .map(|a| a.npc),
        },
        403 => match event {
            "start" => Some(Q403_BEZIQUE),
            "neti" => Some(Q403_NETI),
            _ => None,
        },
        404 => match event {
            "start" => Some(Q404_PARINA),
            "feather" => Some(Q404_WASTELAND_LIZARDMAN),
            _ => None,
        },
        405 => match event {
            "start" => Some(Q405_ZIGAUNT),
            _ => None,
        },
        406 => match event {
            "start" => Some(Q406_SORIUS),
            "kluto" => Some(Q406_KLUTO),
            _ => None,
        },
        407 => match event {
            "start" => Some(Q407_REISA),
            "moretti" => Some(Q407_MORETTI),
            _ => None,
        },
        408 => match event {
            "start" | "ruby" | "aquamarine" | "amethyst" => Some(Q408_ROSELLA),
            "grain" => Some(Q408_GREENIS),
            "sap" => Some(Q408_THALIA),
            _ => None,
        },
        409 => match event {
            "start" => Some(Q409_MANUEL),
            "lizardmen" => Some(Q409_ALLANA),
            "tamato" => Some(Q409_PERRIN),
            _ => None,
        },
        _ => None,
    }
}

pub fn on_event(id: i32, ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    match id {
        401 => q401_on_event(ctx, event),
        402 => q402_on_event(ctx, event),
        403 => q403_on_event(ctx, event),
        404 => q404_on_event(ctx, event),
        405 => q405_on_event(ctx, event),
        406 => q406_on_event(ctx, event),
        407 => q407_on_event(ctx, event),
        408 => q408_on_event(ctx, event),
        409 => q409_on_event(ctx, event),
        _ => ScriptedOutcome::none(),
    }
}

pub fn on_talk(id: i32, ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    match id {
        401 => q401_on_talk(ctx, npc_id),
        402 => q402_on_talk(ctx, npc_id),
        403 => q403_on_talk(ctx, npc_id),
        404 => q404_on_talk(ctx, npc_id),
        405 => q405_on_talk(ctx, npc_id),
        406 => q406_on_talk(ctx, npc_id),
        407 => q407_on_talk(ctx, npc_id),
        408 => q408_on_talk(ctx, npc_id),
        409 => q409_on_talk(ctx, npc_id),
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
        401 => q401_on_kill(ctx, npc_id, rng),
        402 => q402_on_kill(ctx, npc_id, rng),
        403 => q403_on_kill(ctx, npc_id, rng),
        404 => q404_on_kill(ctx, npc_id),
        405 => q405_on_kill(ctx, npc_id),
        406 => q406_on_kill(ctx, npc_id, rng),
        407 => q407_on_kill(ctx, npc_id, rng),
        408 => q408_on_kill(ctx, npc_id, rng),
        409 => q409_on_kill(ctx, npc_id),
        _ => ScriptedOutcome::none(),
    }
}

// ============================================================================
// Q401: Path to Warrior
// ============================================================================

fn q401_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.class_id != 0 || ctx.level < 19 {
            return out;
        }
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .give(Q401_AURONS_LETTER, 1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Auron",
            "Take my letter to Simplon in the Warrior Guild.",
            "",
        ));
    }
    if event == "guild" && ctx.cond() == 1 {
        out.take_or_none(Q401_AURONS_LETTER)
            .give(Q401_WARRIOR_GUILD_MARK, 1)
            .set_cond(2)
            .sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Simplon",
            "Bring me ten pieces of rusted bronze sword.",
            "",
        ));
    }
    if event == "forge" && ctx.cond() == 4 {
        out.take_or_none(Q401_SIMPLONS_LETTER)
            .take_or_none(Q401_RUSTED_SWORD_2)
            .give(Q401_RUSTED_SWORD_3, 1)
            .set_cond(5)
            .sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Auron",
            "Equip the Rusted Bronze Sword and hunt Poison Spiders.",
            "",
        ));
    }
    out
}

fn q401_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    let cond = ctx.cond();
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Auron",
            "You have already completed the Path to Warrior.",
            "",
        ));
    }
    if !ctx.is_started() {
        if npc_id != Q401_AURON || ctx.class_id != 0 {
            return ScriptedOutcome::html_only(page(
                "Quest",
                "This path is not for your current class.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(if ctx.level < 19 {
            page("Auron", "Come back after reaching level 19.", "")
        } else {
            page(
                "Auron",
                "Do you seek the path of a Warrior?",
                &link(401, "start", "Accept the trial."),
            )
        });
    }

    if npc_id == Q401_SIMPLON {
        if cond == 1 && ctx.has(Q401_AURONS_LETTER) {
            return ScriptedOutcome::html_only(page(
                "Simplon",
                "Auron sent you?",
                &link(401, "guild", "Present Auron\u{2019}s letter."),
            ));
        }
        if cond == 2 && ctx.has(Q401_WARRIOR_GUILD_MARK) {
            return ScriptedOutcome::html_only(page(
                "Simplon",
                &format!(
                    "Rusted bronze swords: {}/10.",
                    ctx.count(Q401_RUSTED_SWORD_1)
                ),
                "",
            ));
        }
        if cond == 3 && ctx.has(Q401_WARRIOR_GUILD_MARK) && ctx.count(Q401_RUSTED_SWORD_1) >= 10 {
            let mut out = ScriptedOutcome::none();
            out.take(Q401_WARRIOR_GUILD_MARK)
                .take_all(Q401_RUSTED_SWORD_1)
                .give(Q401_RUSTED_SWORD_2, 1)
                .give(Q401_SIMPLONS_LETTER, 1)
                .set_cond(4)
                .sound(SOUND_MIDDLE);
            return out.with_html(page(
                "Simplon",
                "Take this sword and my letter back to Auron.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page("Simplon", "Continue your trial with Auron.", ""));
    }

    if cond == 1 && ctx.has(Q401_AURONS_LETTER) {
        return ScriptedOutcome::html_only(page("Auron", "Take my letter to Simplon.", ""));
    }
    if cond == 4 && ctx.has(Q401_SIMPLONS_LETTER) {
        return ScriptedOutcome::html_only(page(
            "Auron",
            "Simplon has sent the sword.",
            &link(401, "forge", "Repair the Rusted Bronze Sword."),
        ));
    }
    if cond >= 5 && ctx.has(Q401_RUSTED_SWORD_3) {
        if ctx.count(Q401_POISON_SPIDER_LEG) < 20 {
            return ScriptedOutcome::html_only(page(
                "Auron",
                &format!(
                    "Poison Spider\u{2019}s Legs: {}/20. Equip the Rusted Bronze Sword first.",
                    ctx.count(Q401_POISON_SPIDER_LEG)
                ),
                "",
            ));
        }
        let mut out = ScriptedOutcome::none();
        out.award_first_prof(
            1,
            Some(page(
                "Auron",
                "Reach level {level} to become a Warrior.",
                "",
            )),
            page(
                "Auron",
                "Your profession could not be granted. Keep your quest items and try again.",
                "",
            ),
        )
        .reward_exp_sp(3200, 1500)
        .take_all(Q401_POISON_SPIDER_LEG)
        .take(Q401_RUSTED_SWORD_3)
        .give(Q401_MEDALLION_OF_WARRIOR, 1)
        .sound(SOUND_FINISH)
        .exit(false);
        return out.with_html(page(
            "Auron",
            "You have completed the Path to Warrior and become a Warrior.",
            "",
        ));
    }
    ScriptedOutcome::html_only(page("Auron", "Continue your trial.", ""))
}

fn q401_on_kill(
    ctx: &ScriptedContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    if matches!(
        npc_id,
        Q401_TRACKER_SKELETON | Q401_TRACKER_SKELETON_LEADER
    ) && ctx.cond() == 2
    {
        collect_with_sound(
            &mut out,
            ctx,
            DropSpec {
                item_id: Q401_RUSTED_SWORD_1,
                needed: 10,
                chance: 0.7,
                done_cond: Some(3),
            },
            rng,
        );
        return out;
    }
    if !matches!(npc_id, Q401_POISON_SPIDER | Q401_ARACHNID_SPIDER) || ctx.cond() != 5 {
        return out;
    }
    if ctx.equipped_weapon_id != Q401_RUSTED_SWORD_3 {
        return out;
    }
    collect_with_sound(
        &mut out,
        ctx,
        DropSpec {
            item_id: Q401_POISON_SPIDER_LEG,
            needed: 20,
            chance: 1.0,
            done_cond: Some(6),
        },
        rng,
    );
    out
}

// ============================================================================
// Q402: Path to Knight
// ============================================================================

fn q402_distinct_coins(ctx: &ScriptedContext) -> i64 {
    Q402_COINS.iter().filter(|&&item_id| ctx.has(item_id)).count() as i64
}

fn q402_reward_sp(coins: i64) -> i64 {
    1500 + 1920 * (coins.clamp(3, 6) - 3)
}

fn q402_complete_outcome(coins: i64) -> ScriptedOutcome {
    let sp = q402_reward_sp(coins);
    let mut out = ScriptedOutcome::none();
    out.award_first_prof(
        4,
        Some(page(
            "Sir Klaus Vasper",
            "Reach level {level} to become a Human Knight.",
            "",
        )),
        page(
            "Sir Klaus Vasper",
            "Your profession could not be granted. Keep your quest items and try again.",
            "",
        ),
    );
    out.take_all(Q402_MARK_OF_ESQUIRE);
    for &coin in Q402_COINS {
        out.take_all(coin);
    }
    for a in Q402_ASSIGNMENTS {
        out.take_all(a.mark).take_all(a.item);
    }
    out.give(Q402_SWORD_OF_RITUAL, 1)
        .reward_exp_sp(3200, sp)
        .sound(SOUND_FINISH)
        .exit(false);
    out.with_html(page(
        "Sir Klaus Vasper",
        "You have completed the Path to Knight and become a Human Knight.",
        "",
    ))
}

fn q402_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.class_id != 0 || ctx.level < 19 {
            return out;
        }
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .give(Q402_MARK_OF_ESQUIRE, 1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Sir Klaus Vasper",
            "Seek coins from the Lords of Gludio (3 to 6).",
            "",
        ));
    }
    if event == "finish" && ctx.is_started() && ctx.cond() == 1 && ctx.has(Q402_MARK_OF_ESQUIRE) {
        let coins = q402_distinct_coins(ctx);
        if coins >= 3 {
            return q402_complete_outcome(coins);
        }
        return out;
    }
    if let Some(a) = Q402_ASSIGNMENTS
        .iter()
        .find(|entry| entry.event == event)
        .filter(|a| {
            ctx.cond() == 1 && ctx.has(Q402_MARK_OF_ESQUIRE) && !ctx.has(a.mark) && !ctx.has(a.coin)
        })
    {
        out.give(a.mark, 1).sound(SOUND_MIDDLE);
        return out.with_html(page(
            a.title,
            &format!("Bring me {} {}.", a.needed, a.item_name),
            "",
        ));
    }
    out
}

fn q402_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    let cond = ctx.cond();
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Sir Klaus Vasper",
            "You have already completed the Path to Knight.",
            "",
        ));
    }
    if !ctx.is_started() {
        if npc_id != Q402_SIR_KLAUS || ctx.class_id != 0 {
            return ScriptedOutcome::html_only(page(
                "Quest",
                "This path is not for your current class.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(if ctx.level < 19 {
            page("Sir Klaus Vasper", "Come back after reaching level 19.", "")
        } else {
            page(
                "Sir Klaus Vasper",
                "Do you seek the path of a Knight?",
                &link(402, "start", "Accept the trial."),
            )
        });
    }
    if cond != 1 {
        return ScriptedOutcome::html_only(page("Quest", "Continue your trial.", ""));
    }

    if npc_id == Q402_SIR_KLAUS {
        let coins = q402_distinct_coins(ctx);
        if !ctx.has(Q402_MARK_OF_ESQUIRE) || coins < 3 {
            return ScriptedOutcome::html_only(page(
                "Sir Klaus Vasper",
                &format!(
                    "Coins of Lords: {coins}/6. Complete at least 3 of the Lords\u{2019} requests in any order."
                ),
                "",
            ));
        }
        if coins >= 6 {
            return q402_complete_outcome(coins);
        }
        let sp = q402_reward_sp(coins);
        return ScriptedOutcome::html_only(page(
            "Sir Klaus Vasper",
            &format!(
                "Coins of Lords: {coins}/6. You may advance now for 3,200 EXP and {sp} SP, or gather more coins for additional SP."
            ),
            &link(402, "finish", "Complete the trial now."),
        ));
    }

    if let Some(a) = Q402_ASSIGNMENTS.iter().find(|entry| entry.npc == npc_id) {
        if ctx.has(a.coin) {
            return ScriptedOutcome::html_only(page(
                a.title,
                "You have already earned my Coin of Lords.",
                "",
            ));
        }
        if !ctx.has(a.mark) {
            return ScriptedOutcome::html_only(page(
                a.title,
                &format!(
                    "I can help only after you present Sir Klaus\u{2019}s mark. {}",
                    link(402, a.event, "Accept my request.")
                ),
                "",
            ));
        }
        if ctx.count(a.item) < a.needed {
            return ScriptedOutcome::html_only(page(
                a.title,
                &format!("{}: {}/{}.", a.item_name, ctx.count(a.item), a.needed),
                "",
            ));
        }
        let mut out = ScriptedOutcome::none();
        out.take_all(a.item)
            .take(a.mark)
            .give(a.coin, 1)
            .sound(SOUND_MIDDLE);
        return out.with_html(page(a.title, "Take this Coin of Lords to Sir Klaus.", ""));
    }
    if matches!(npc_id, Q402_HINEN | Q402_ROSHEEK) {
        return ScriptedOutcome::html_only(page(
            "Quest",
            "The Knights of Gludio need the six Coins of Lords.",
            "",
        ));
    }
    ScriptedOutcome::html_only(page("Quest", "Continue your trial.", ""))
}

fn q402_on_kill(
    ctx: &ScriptedContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    if ctx.cond() != 1 {
        return ScriptedOutcome::none();
    }
    let Some(a) = Q402_ASSIGNMENTS
        .iter()
        .find(|entry| entry.mobs.contains(&npc_id))
    else {
        return ScriptedOutcome::none();
    };
    if !ctx.has(a.mark) || ctx.has(a.coin) {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    collect_with_sound(
        &mut out,
        ctx,
        DropSpec {
            item_id: a.item,
            needed: a.needed,
            chance: a.chance,
            done_cond: None,
        },
        rng,
    );
    out
}

// ============================================================================
// Q403: Path to Rogue
// ============================================================================

fn q403_bone_chance(npc_id: i32) -> Option<f64> {
    match npc_id {
        35 | 45 | 51 => Some(0.2),
        42 => Some(0.3),
        54 | 60 => Some(0.8),
        _ => None,
    }
}

fn q403_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.class_id != 0 || ctx.level < 19 {
            return out;
        }
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .give(Q403_BEZIQUES_LETTER, 1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page("Bezique", "Take this letter to Neti.", ""));
    }
    if event == "neti" && ctx.cond() == 1 {
        out.take_or_none(Q403_BEZIQUES_LETTER);
        if !ctx.has(Q403_NETIS_BOW) {
            out.give(Q403_NETIS_BOW, 1);
        }
        if !ctx.has(Q403_NETIS_DAGGER) {
            out.give(Q403_NETIS_DAGGER, 1);
        }
        out.set_cond(2).sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Neti",
            "Equip either weapon and bring me ten Spartoi bones.",
            "",
        ));
    }
    out
}

fn q403_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    let cond = ctx.cond();
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Bezique",
            "You have already completed the Path to Rogue.",
            "",
        ));
    }
    if !ctx.is_started() {
        if npc_id != Q403_BEZIQUE || ctx.class_id != 0 {
            return ScriptedOutcome::html_only(page(
                "Quest",
                "This path is not for your current class.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(if ctx.level < 19 {
            page("Bezique", "Come back after reaching level 19.", "")
        } else {
            page(
                "Bezique",
                "Do you seek the path of a Rogue?",
                &link(403, "start", "Accept the trial."),
            )
        });
    }

    if npc_id == Q403_NETI {
        if cond == 1 && ctx.has(Q403_BEZIQUES_LETTER) {
            return ScriptedOutcome::html_only(page(
                "Neti",
                "Bezique sent you?",
                &link(403, "neti", "Present Bezique\u{2019}s letter."),
            ));
        }
        if ctx.has(Q403_WANTED_BILL) {
            return ScriptedOutcome::html_only(page(
                "Neti",
                "Use the wanted bill to recover the stolen items from Cat\u{2019}s Eye Bandits.",
                "",
            ));
        }
        if ctx.count(Q403_SPARTOI_BONES) < 10 {
            return ScriptedOutcome::html_only(page(
                "Neti",
                &format!(
                    "Spartoi Bones: {}/10. Equip Neti\u{2019}s weapon first.",
                    ctx.count(Q403_SPARTOI_BONES)
                ),
                "",
            ));
        }
        if !ctx.has(Q403_HORSESHOE_OF_LIGHT) {
            let mut out = ScriptedOutcome::none();
            out.take_all(Q403_SPARTOI_BONES)
                .give(Q403_HORSESHOE_OF_LIGHT, 1)
                .set_cond(4)
                .sound(SOUND_MIDDLE);
            return out.with_html(page(
                "Neti",
                "Take the Horseshoe of Light back to Bezique.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page("Neti", "Return to Bezique.", ""));
    }

    if Q403_STOLEN_ITEMS.iter().all(|&item| ctx.has(item)) && !ctx.has(Q403_HORSESHOE_OF_LIGHT) {
        let mut out = ScriptedOutcome::none();
        out.award_first_prof(
            7,
            Some(page(
                "Bezique",
                "Reach level {level} to become a Rogue.",
                "",
            )),
            page(
                "Bezique",
                "Your profession could not be granted. Keep your quest items and try again.",
                "",
            ),
        );
        out.reward_exp_sp(3200, 1130);
        for item in [
            Q403_NETIS_BOW,
            Q403_NETIS_DAGGER,
            Q403_WANTED_BILL,
            Q403_STOLEN_ITEMS[0],
            Q403_STOLEN_ITEMS[1],
            Q403_STOLEN_ITEMS[2],
            Q403_STOLEN_ITEMS[3],
        ] {
            out.take_all(item);
        }
        out.give(Q403_BEZIQUES_RECOMMENDATION, 1)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page(
            "Bezique",
            "You have completed the Path to Rogue and become a Rogue.",
            "",
        ));
    }
    if ctx.has(Q403_BEZIQUES_LETTER) {
        return ScriptedOutcome::html_only(page("Bezique", "Take my letter to Neti.", ""));
    }
    if ctx.has(Q403_HORSESHOE_OF_LIGHT) {
        let mut out = ScriptedOutcome::none();
        out.take(Q403_HORSESHOE_OF_LIGHT)
            .give(Q403_WANTED_BILL, 1)
            .set_cond(5)
            .sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Bezique",
            "Hunt Cat\u{2019}s Eye Bandits for the stolen items.",
            "",
        ));
    }
    if ctx.has(Q403_WANTED_BILL) {
        return ScriptedOutcome::html_only(page(
            "Bezique",
            "Recover every stolen item from Cat\u{2019}s Eye Bandits.",
            "",
        ));
    }
    ScriptedOutcome::html_only(page(
        "Bezique",
        "Equip Neti\u{2019}s weapon and complete her request.",
        "",
    ))
}

fn q403_on_kill(
    ctx: &ScriptedContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    if !ctx.is_started()
        || !matches!(ctx.equipped_weapon_id, Q403_NETIS_BOW | Q403_NETIS_DAGGER)
    {
        return ScriptedOutcome::none();
    }
    if let Some(chance) = q403_bone_chance(npc_id).filter(|_| ctx.cond() > 0) {
        let mut out = ScriptedOutcome::none();
        collect_with_sound(
            &mut out,
            ctx,
            DropSpec {
                item_id: Q403_SPARTOI_BONES,
                needed: 10,
                chance,
                done_cond: Some(3),
            },
            rng,
        );
        return out;
    }
    if npc_id != Q403_CATS_EYE_BANDIT || !ctx.has(Q403_WANTED_BILL) {
        return ScriptedOutcome::none();
    }
    let roll = rng();
    let item = if roll < 0.25 {
        Q403_STOLEN_ITEMS[0]
    } else if roll < 0.5 {
        Q403_STOLEN_ITEMS[1]
    } else if roll < 0.75 {
        Q403_STOLEN_ITEMS[2]
    } else {
        Q403_STOLEN_ITEMS[3]
    };
    if ctx.has(item) {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.give(item, 1);
    if Q403_STOLEN_ITEMS
        .iter()
        .all(|&id| id == item || ctx.has(id))
    {
        out.set_cond(6).sound(SOUND_MIDDLE);
    } else {
        out.sound(SOUND_ITEMGET);
    }
    out
}

// ============================================================================
// Q404: Path to Wizard
// ============================================================================

fn q404_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.class_id != 10 || ctx.level < 19 {
            return out;
        }
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Parina",
            "Seek the four elemental signs to prove your mastery.",
            "",
        ));
    }
    if event == "feather"
        && ctx.cond() == 5
        && ctx.has(Q404_BROKEN_BRONZE_MIRROR)
        && !ctx.has(Q404_WIND_FEATHER)
    {
        out.give(Q404_WIND_FEATHER, 1)
            .set_cond(6)
            .sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Wasteland Lizardman",
            "The Wind Feather has revealed itself in the broken mirror.",
            "",
        ));
    }
    out
}

fn q404_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    let cond = ctx.cond();
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Parina",
            "You have already completed the Path to Wizard.",
            "",
        ));
    }
    if !ctx.is_started() {
        if npc_id != Q404_PARINA || ctx.class_id != 10 {
            return ScriptedOutcome::html_only(page(
                "Quest",
                "This path is not for your current class.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(if ctx.level < 19 {
            page("Parina", "Come back after reaching level 19.", "")
        } else {
            page(
                "Parina",
                "Do you seek the path of a Wizard?",
                &link(404, "start", "Accept the trial."),
            )
        });
    }

    if npc_id == Q404_FLAME_SALAMANDER {
        if cond == 1 && !ctx.has(Q404_MAP_OF_LUSTER) && !ctx.has(Q404_FLAME_EARRING) {
            let mut out = ScriptedOutcome::none();
            out.give(Q404_MAP_OF_LUSTER, 1)
                .set_cond(2)
                .sound(SOUND_MIDDLE);
            return out.with_html(page(
                "Flame Salamander",
                "Find the Key of Flame from Ratman Warriors.",
                "",
            ));
        }
        if cond == 3 && ctx.has(Q404_MAP_OF_LUSTER) && ctx.has(Q404_KEY_OF_FLAME) {
            return exchange_items(
                &[Q404_MAP_OF_LUSTER, Q404_KEY_OF_FLAME],
                Q404_FLAME_EARRING,
                4,
                page("Flame Salamander", "Receive the Flame Earring.", ""),
            );
        }
        return ScriptedOutcome::html_only(page(
            "Flame Salamander",
            "Bring me the Map of Luster and the Key of Flame.",
            "",
        ));
    }

    if npc_id == Q404_WIND_SYLPH {
        if cond == 4
            && ctx.has(Q404_FLAME_EARRING)
            && !ctx.has(Q404_BROKEN_BRONZE_MIRROR)
            && !ctx.has(Q404_WIND_BANGLE)
        {
            let mut out = ScriptedOutcome::none();
            out.give(Q404_BROKEN_BRONZE_MIRROR, 1)
                .set_cond(5)
                .sound(SOUND_MIDDLE);
            return out.with_html(page(
                "Wind Sylph",
                "Show the broken bronze mirror to a Wasteland Lizardman.",
                "",
            ));
        }
        if cond == 6 && ctx.has(Q404_BROKEN_BRONZE_MIRROR) && ctx.has(Q404_WIND_FEATHER) {
            return exchange_items(
                &[Q404_BROKEN_BRONZE_MIRROR, Q404_WIND_FEATHER],
                Q404_WIND_BANGLE,
                7,
                page("Wind Sylph", "Receive the Wind Bangle.", ""),
            );
        }
        return ScriptedOutcome::html_only(page(
            "Wind Sylph",
            "Return when you have learned the sign of wind.",
            "",
        ));
    }

    if npc_id == Q404_WASTELAND_LIZARDMAN {
        if cond == 5 && ctx.has(Q404_BROKEN_BRONZE_MIRROR) && !ctx.has(Q404_WIND_FEATHER) {
            return ScriptedOutcome::html_only(page(
                "Wasteland Lizardman",
                "The mirror reflects a hidden feather.",
                &link(404, "feather", "Examine the reflection."),
            ));
        }
        return ScriptedOutcome::html_only(page(
            "Wasteland Lizardman",
            "The wind has nothing more to show you.",
            "",
        ));
    }

    if npc_id == Q404_WATER_UNDINE {
        if cond == 7
            && ctx.has(Q404_WIND_BANGLE)
            && !ctx.has(Q404_RAMAS_DIARY)
            && !ctx.has(Q404_WATER_NECKLACE)
        {
            let mut out = ScriptedOutcome::none();
            out.give(Q404_RAMAS_DIARY, 1)
                .set_cond(8)
                .sound(SOUND_MIDDLE);
            return out.with_html(page(
                "Water Undine",
                "Collect two Sparkle Pebbles from Water Seers.",
                "",
            ));
        }
        if cond == 9 && ctx.has(Q404_RAMAS_DIARY) && ctx.count(Q404_SPARKLE_PEBBLE) >= 2 {
            return exchange_items(
                &[Q404_RAMAS_DIARY, Q404_SPARKLE_PEBBLE, Q404_SPARKLE_PEBBLE],
                Q404_WATER_NECKLACE,
                10,
                page("Water Undine", "Receive the Water Necklace.", ""),
            );
        }
        return ScriptedOutcome::html_only(page(
            "Water Undine",
            &format!("Sparkle Pebbles: {}/2.", ctx.count(Q404_SPARKLE_PEBBLE)),
            "",
        ));
    }

    if npc_id == Q404_EARTH_SNAKE {
        if cond == 10
            && ctx.has(Q404_WATER_NECKLACE)
            && !ctx.has(Q404_RUST_GOLD_COIN)
            && !ctx.has(Q404_EARTH_RING)
        {
            let mut out = ScriptedOutcome::none();
            out.give(Q404_RUST_GOLD_COIN, 1)
                .set_cond(11)
                .sound(SOUND_MIDDLE);
            return out.with_html(page(
                "Earth Snake",
                "Bring me Red Soil from a Red Bear.",
                "",
            ));
        }
        if cond == 12 && ctx.has(Q404_RUST_GOLD_COIN) && ctx.has(Q404_RED_SOIL) {
            return exchange_items(
                &[Q404_RUST_GOLD_COIN, Q404_RED_SOIL],
                Q404_EARTH_RING,
                13,
                page("Earth Snake", "Receive the Earth Ring.", ""),
            );
        }
        return ScriptedOutcome::html_only(page(
            "Earth Snake",
            "Bring me the Rust Gold Coin and Red Soil.",
            "",
        ));
    }

    if npc_id == Q404_PARINA {
        let signs = [
            Q404_FLAME_EARRING,
            Q404_WIND_BANGLE,
            Q404_WATER_NECKLACE,
            Q404_EARTH_RING,
        ];
        if signs.iter().all(|&item| ctx.has(item)) {
            let mut out = ScriptedOutcome::none();
            out.award_first_prof(
                11,
                Some(page(
                    "Parina",
                    "Reach level {level} to become a Wizard.",
                    "",
                )),
                page(
                    "Parina",
                    "Your profession could not be granted. Keep your elemental signs and try again.",
                    "",
                ),
            );
            out.reward_exp_sp(3200, 2020);
            for item in signs {
                out.take(item);
            }
            if !ctx.has(Q404_BEAD_OF_SEASON) {
                out.give(Q404_BEAD_OF_SEASON, 1);
            }
            out.sound(SOUND_FINISH).exit(false);
            return out.with_html(page(
                "Parina",
                "You have completed the Path to Wizard and become a Wizard.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page(
            "Parina",
            "Bring me the four elemental signs.",
            "",
        ));
    }

    ScriptedOutcome::none()
}

fn q404_on_kill(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if !ctx.is_started() {
        return ScriptedOutcome::none();
    }
    let cond = ctx.cond();
    let mut out = ScriptedOutcome::none();
    if npc_id == Q404_RATMAN_WARRIOR && cond == 2 && !ctx.has(Q404_KEY_OF_FLAME) {
        out.give(Q404_KEY_OF_FLAME, 1)
            .set_cond(3)
            .sound(SOUND_MIDDLE);
    } else if npc_id == Q404_WATER_SEER && cond == 8 && ctx.count(Q404_SPARKLE_PEBBLE) < 2 {
        out.give(Q404_SPARKLE_PEBBLE, 1);
        if ctx.count(Q404_SPARKLE_PEBBLE).saturating_add(1) >= 2 {
            out.set_cond(9).sound(SOUND_MIDDLE);
        } else {
            out.sound(SOUND_ITEMGET);
        }
    } else if npc_id == Q404_RED_BEAR && cond == 11 && !ctx.has(Q404_RED_SOIL) {
        out.give(Q404_RED_SOIL, 1).set_cond(12).sound(SOUND_MIDDLE);
    }
    out
}

// ============================================================================
// Q405: Path to Cleric
// ============================================================================

fn q405_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() {
        return ScriptedOutcome::none();
    }
    if ctx.class_id != 10 || ctx.level < 19 || ctx.has(Q405_MARK_OF_FAITH) {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .give(Q405_LETTER_OF_ORDER_1, 1)
        .sound(SOUND_ACCEPT);
    out.with_html(page(
        "Zigaunt",
        "Bring books from Vivyan, Simplon, and Praga.",
        "",
    ))
}

fn q405_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    let cond = ctx.cond();
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Zigaunt",
            "You have already completed the Path to Cleric.",
            "",
        ));
    }
    if !ctx.is_started() {
        if npc_id != Q405_ZIGAUNT || ctx.class_id != 10 {
            return ScriptedOutcome::html_only(page(
                "Quest",
                "This path is not for your current class.",
                "",
            ));
        }
        if ctx.has(Q405_MARK_OF_FAITH) {
            return ScriptedOutcome::html_only(page(
                "Zigaunt",
                "You have already earned the Mark of Faith.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(if ctx.level < 19 {
            page("Zigaunt", "Come back after reaching level 19.", "")
        } else {
            page(
                "Zigaunt",
                "Do you seek the path of a Cleric?",
                &link(405, "start", "Accept the trial."),
            )
        });
    }

    if npc_id == Q405_ZIGAUNT {
        if ctx.has(Q405_LETTER_OF_ORDER_2) && !ctx.has(Q405_LIONEL_COVENANT) {
            return ScriptedOutcome::html_only(page(
                "Zigaunt",
                "Take the second Letter of Order to Lionel.",
                "",
            ));
        }
        if ctx.has(Q405_LETTER_OF_ORDER_1) {
            let all_books = ctx.has(Q405_BOOK_OF_VIVYAN)
                && ctx.count(Q405_BOOK_OF_SIMPLON) >= 3
                && ctx.has(Q405_BOOK_OF_PRAGA);
            if !all_books {
                return ScriptedOutcome::html_only(page(
                    "Zigaunt",
                    "Bring me the books of Vivyan, Simplon, and Praga.",
                    "",
                ));
            }
            return exchange_items(
                &[
                    Q405_LETTER_OF_ORDER_1,
                    Q405_BOOK_OF_VIVYAN,
                    Q405_BOOK_OF_SIMPLON,
                    Q405_BOOK_OF_SIMPLON,
                    Q405_BOOK_OF_SIMPLON,
                    Q405_BOOK_OF_PRAGA,
                ],
                Q405_LETTER_OF_ORDER_2,
                3,
                page(
                    "Zigaunt",
                    "Take this second Letter of Order to Lionel.",
                    "",
                ),
            );
        }
        if ctx.has(Q405_LETTER_OF_ORDER_2) && ctx.has(Q405_LIONEL_COVENANT) {
            let mut out = ScriptedOutcome::none();
            out.award_first_prof(
                15,
                Some(page(
                    "Zigaunt",
                    "Reach level {level} to become a Cleric.",
                    "",
                )),
                page(
                    "Zigaunt",
                    "Your profession could not be granted. Keep Lionel's Covenant and try again.",
                    "",
                ),
            )
            .reward_exp_sp(3200, 5610)
            .take(Q405_LETTER_OF_ORDER_2)
            .take(Q405_LIONEL_COVENANT)
            .give(Q405_MARK_OF_FAITH, 1)
            .sound(SOUND_FINISH)
            .exit(false);
            return out.with_html(page(
                "Zigaunt",
                "You have completed the Path to Cleric and become a Cleric.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page("Zigaunt", "Continue your trial.", ""));
    }

    if npc_id == Q405_SIMPLON && cond > 0 && ctx.has(Q405_LETTER_OF_ORDER_1) {
        if !ctx.has(Q405_BOOK_OF_SIMPLON) {
            let mut out = ScriptedOutcome::none();
            out.give(Q405_BOOK_OF_SIMPLON, 3).sound(SOUND_MIDDLE);
            return out.with_html(page("Simplon", "Take these books to Zigaunt.", ""));
        }
        return ScriptedOutcome::html_only(page("Simplon", "You already have my books.", ""));
    }

    if npc_id == Q405_VIVYAN && cond > 0 && ctx.has(Q405_LETTER_OF_ORDER_1) {
        if !ctx.has(Q405_BOOK_OF_VIVYAN) {
            let mut out = ScriptedOutcome::none();
            out.give(Q405_BOOK_OF_VIVYAN, 1).sound(SOUND_MIDDLE);
            return out.with_html(page("Vivyan", "Take my book to Zigaunt.", ""));
        }
        return ScriptedOutcome::html_only(page("Vivyan", "You already have my book.", ""));
    }

    if npc_id == Q405_PRAGA && cond > 0 && ctx.has(Q405_LETTER_OF_ORDER_1) {
        if !ctx.has(Q405_BOOK_OF_PRAGA) && !ctx.has(Q405_NECKLACE_OF_MOTHER) {
            let mut out = ScriptedOutcome::none();
            out.give(Q405_NECKLACE_OF_MOTHER, 1).sound(SOUND_MIDDLE);
            return out.with_html(page(
                "Praga",
                "Find the Pendant of Mother from Ruin Zombies.",
                "",
            ));
        }
        if !ctx.has(Q405_BOOK_OF_PRAGA)
            && ctx.has(Q405_NECKLACE_OF_MOTHER)
            && !ctx.has(Q405_PENDANT_OF_MOTHER)
        {
            return ScriptedOutcome::html_only(page(
                "Praga",
                "Bring me the Pendant of Mother.",
                "",
            ));
        }
        if !ctx.has(Q405_BOOK_OF_PRAGA)
            && ctx.has(Q405_NECKLACE_OF_MOTHER)
            && ctx.has(Q405_PENDANT_OF_MOTHER)
        {
            return exchange_items(
                &[Q405_NECKLACE_OF_MOTHER, Q405_PENDANT_OF_MOTHER],
                Q405_BOOK_OF_PRAGA,
                2,
                page("Praga", "Take my book to Zigaunt.", ""),
            );
        }
        return ScriptedOutcome::html_only(page("Praga", "You already have my book.", ""));
    }

    if npc_id == Q405_LIONEL && cond > 0 {
        if !ctx.has(Q405_LETTER_OF_ORDER_2) {
            return ScriptedOutcome::html_only(page(
                "Lionel",
                "Return after receiving Zigaunt's second Letter of Order.",
                "",
            ));
        }
        if !ctx.has(Q405_BOOK_OF_LIONEL)
            && !ctx.has(Q405_LIONEL_COVENANT)
            && !ctx.has(Q405_CERTIFICATE_OF_GALLINT)
        {
            let mut out = ScriptedOutcome::none();
            out.give(Q405_BOOK_OF_LIONEL, 1)
                .set_cond(4)
                .sound(SOUND_MIDDLE);
            return out.with_html(page("Lionel", "Bring this book to Gallint.", ""));
        }
        if ctx.has(Q405_BOOK_OF_LIONEL) {
            return ScriptedOutcome::html_only(page("Lionel", "Take my book to Gallint.", ""));
        }
        if !ctx.has(Q405_LIONEL_COVENANT) && ctx.has(Q405_CERTIFICATE_OF_GALLINT) {
            return exchange_items(
                &[Q405_CERTIFICATE_OF_GALLINT],
                Q405_LIONEL_COVENANT,
                6,
                page("Lionel", "Take my covenant to Zigaunt.", ""),
            );
        }
        return ScriptedOutcome::html_only(page("Lionel", "Take my covenant to Zigaunt.", ""));
    }

    if npc_id == Q405_GALLINT
        && cond > 0
        && ctx.has(Q405_LETTER_OF_ORDER_2)
        && !ctx.has(Q405_LIONEL_COVENANT)
    {
        if ctx.has(Q405_BOOK_OF_LIONEL) && !ctx.has(Q405_CERTIFICATE_OF_GALLINT) {
            return exchange_items(
                &[Q405_BOOK_OF_LIONEL],
                Q405_CERTIFICATE_OF_GALLINT,
                5,
                page("Gallint", "Take this certificate back to Lionel.", ""),
            );
        }
        if ctx.has(Q405_CERTIFICATE_OF_GALLINT) {
            return ScriptedOutcome::html_only(page(
                "Gallint",
                "Take the certificate back to Lionel.",
                "",
            ));
        }
    }

    ScriptedOutcome::html_only(page("Quest", "Continue your trial.", ""))
}

fn q405_on_kill(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if !ctx.is_started() || ctx.cond() <= 0 || ctx.has(Q405_PENDANT_OF_MOTHER) {
        return ScriptedOutcome::none();
    }
    if !matches!(npc_id, Q405_RUIN_ZOMBIE | Q405_RUIN_ZOMBIE_LEADER) {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.give(Q405_PENDANT_OF_MOTHER, 1).sound(SOUND_MIDDLE);
    out
}

// ============================================================================
// Q406: Path to Elven Knight
// ============================================================================

fn q406_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.class_id != 18 || ctx.level < 19 || ctx.has(Q406_ELVEN_KNIGHT_BROOCH) {
            return out;
        }
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Sorius",
            "Hunt skeletons and Spartoi in the Ruins of Agony for twenty Topaz Pieces.",
            "",
        ));
    }
    if event == "kluto"
        && ctx.cond() == 3
        && ctx.has(Q406_SORIUS_LETTER)
        && !ctx.has(Q406_KLUTO_MEMO)
    {
        out.take_or_none(Q406_SORIUS_LETTER)
            .give(Q406_KLUTO_MEMO, 1)
            .set_cond(4)
            .sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Kluto",
            "Bring me twenty Emerald Pieces from Ol Mahum Novices.",
            "",
        ));
    }
    out
}

fn q406_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    let cond = ctx.cond();
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Sorius",
            "You have already completed the Path to Elven Knight.",
            "",
        ));
    }
    if !ctx.is_started() {
        if npc_id != Q406_SORIUS || ctx.class_id != 18 {
            return ScriptedOutcome::html_only(page(
                "Quest",
                "This path is not for your current class.",
                "",
            ));
        }
        if ctx.has(Q406_ELVEN_KNIGHT_BROOCH) {
            return ScriptedOutcome::html_only(page(
                "Sorius",
                "You have already earned the Elven Knight Brooch.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(if ctx.level < 19 {
            page("Sorius", "Come back after reaching level 19.", "")
        } else {
            page(
                "Sorius",
                "Do you seek the path of an Elven Knight?",
                &link(406, "start", "Challenge the test."),
            )
        });
    }

    if npc_id == Q406_SORIUS {
        if cond == 1 {
            return ScriptedOutcome::html_only(page(
                "Sorius",
                &format!("Topaz Pieces: {}/20.", ctx.count(Q406_TOPAZ_PIECE)),
                "",
            ));
        }
        if cond == 2 {
            let mut out = ScriptedOutcome::none();
            if !ctx.has(Q406_SORIUS_LETTER) {
                out.give(Q406_SORIUS_LETTER, 1);
            }
            out.set_cond(3).sound(SOUND_MIDDLE);
            return out.with_html(page("Sorius", "Take my letter to Blacksmith Kluto.", ""));
        }
        if matches!(cond, 3..=5) {
            return ScriptedOutcome::html_only(page("Sorius", "Complete Kluto's request.", ""));
        }
        if cond == 6 && ctx.has(Q406_KLUTO_BOX) {
            let mut out = ScriptedOutcome::none();
            out.award_first_prof(
                19,
                Some(page(
                    "Sorius",
                    "Reach level {level} to become an Elven Knight.",
                    "",
                )),
                page(
                    "Sorius",
                    "Your profession could not be granted. Keep Kluto's Box and try again.",
                    "",
                ),
            )
            .reward_exp_sp(3200, 2280)
            .take_all(Q406_KLUTO_BOX);
            if !ctx.has(Q406_ELVEN_KNIGHT_BROOCH) {
                out.give(Q406_ELVEN_KNIGHT_BROOCH, 1);
            }
            out.sound(SOUND_FINISH).exit(false);
            return out.with_html(page(
                "Sorius",
                "You have completed the Path to Elven Knight and become an Elven Knight.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page("Sorius", "Continue your trial.", ""));
    }

    if npc_id == Q406_KLUTO {
        if cond == 3 && ctx.has(Q406_SORIUS_LETTER) {
            return ScriptedOutcome::html_only(page(
                "Kluto",
                "Will you accept my request?",
                &link(406, "kluto", "Ask about the favor."),
            ));
        }
        if cond == 4 {
            return ScriptedOutcome::html_only(page(
                "Kluto",
                &format!("Emerald Pieces: {}/20.", ctx.count(Q406_EMERALD_PIECE)),
                "",
            ));
        }
        if cond == 5
            && ctx.count(Q406_EMERALD_PIECE) >= 20
            && ctx.count(Q406_TOPAZ_PIECE) >= 20
            && ctx.has(Q406_KLUTO_MEMO)
        {
            let mut out = ScriptedOutcome::none();
            out.take_all(Q406_EMERALD_PIECE)
                .take_all(Q406_TOPAZ_PIECE)
                .take_all(Q406_KLUTO_MEMO);
            if !ctx.has(Q406_KLUTO_BOX) {
                out.give(Q406_KLUTO_BOX, 1);
            }
            out.set_cond(6).sound(SOUND_MIDDLE);
            return out.with_html(page("Kluto", "Take this box to Sorius.", ""));
        }
        if cond == 6 {
            return ScriptedOutcome::html_only(page("Kluto", "Take the box to Sorius.", ""));
        }
    }

    ScriptedOutcome::html_only(page("Quest", "Continue your trial.", ""))
}

fn q406_on_kill(
    ctx: &ScriptedContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    if !ctx.is_started() {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    if Q406_TOPAZ_MOBS.contains(&npc_id) && ctx.cond() == 1 {
        collect_with_sound(
            &mut out,
            ctx,
            DropSpec {
                item_id: Q406_TOPAZ_PIECE,
                needed: 20,
                chance: 0.7,
                done_cond: Some(2),
            },
            rng,
        );
    } else if npc_id == Q406_OL_MAHUM_NOVICE && ctx.cond() == 4 {
        collect_with_sound(
            &mut out,
            ctx,
            DropSpec {
                item_id: Q406_EMERALD_PIECE,
                needed: 20,
                chance: 0.5,
                done_cond: Some(5),
            },
            rng,
        );
    }
    out
}

// ============================================================================
// Q407: Path to Elven Scout
// ============================================================================

fn q407_torn_letter_count(ctx: &ScriptedContext) -> usize {
    Q407_TORN_LETTERS.iter().filter(|&&id| ctx.has(id)).count()
}

fn q407_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.class_id != 18 || ctx.level < 19 || ctx.has(Q407_REISAS_RECOMMENDATION) {
            return out;
        }
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .give(Q407_REISAS_LETTER, 1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page("Reisa", "Take my letter to Moretti.", ""));
    }
    if event == "moretti"
        && ctx.cond() == 1
        && ctx.has(Q407_REISAS_LETTER)
        && q407_torn_letter_count(ctx) == 0
    {
        out.take_or_none(Q407_REISAS_LETTER).set_cond(2);
        return out.with_html(page(
            "Moretti",
            "Recover my four torn letters from Ol Mahum Patrols.",
            "",
        ));
    }
    out
}

fn q407_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Reisa",
            "You have already completed the Path to Elven Scout.",
            "",
        ));
    }
    if !ctx.is_started() {
        if npc_id != Q407_REISA || ctx.class_id != 18 {
            return ScriptedOutcome::html_only(page(
                "Quest",
                "This path is not for your current class.",
                "",
            ));
        }
        if ctx.has(Q407_REISAS_RECOMMENDATION) {
            return ScriptedOutcome::html_only(page(
                "Reisa",
                "You have already earned my recommendation.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(if ctx.level < 19 {
            page("Reisa", "Come back after reaching level 19.", "")
        } else {
            page(
                "Reisa",
                "Do you seek the path of an Elven Scout?",
                &link(407, "start", "Accept the trial."),
            )
        });
    }

    if npc_id == Q407_REISA {
        if ctx.has(Q407_REISAS_LETTER) {
            return ScriptedOutcome::html_only(page("Reisa", "Take my letter to Moretti.", ""));
        }
        if ctx.has(Q407_HONORARY_GUARD) {
            let mut out = ScriptedOutcome::none();
            out.award_first_prof(
                22,
                Some(page(
                    "Reisa",
                    "Reach level {level} to become an Elven Scout.",
                    "",
                )),
                page(
                    "Reisa",
                    "Your profession could not be granted. Keep the Honorary Guard and try again.",
                    "",
                ),
            )
            .reward_exp_sp(3200, 1000)
            .take(Q407_HONORARY_GUARD)
            .give(Q407_REISAS_RECOMMENDATION, 1)
            .sound(SOUND_FINISH)
            .exit(false);
            return out.with_html(page(
                "Reisa",
                "You have completed the Path to Elven Scout and become an Elven Scout.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page("Reisa", "Continue Moretti's trial.", ""));
    }

    if npc_id == Q407_MORETTI {
        if ctx.has(Q407_REISAS_LETTER) && q407_torn_letter_count(ctx) == 0 {
            return ScriptedOutcome::html_only(page(
                "Moretti",
                "Reisa sent you?",
                &link(407, "moretti", "Accept Moretti\u{2019}s request."),
            ));
        }
        if !ctx.has(Q407_MORETTIS_LETTER)
            && !ctx.has(Q407_PRIAS_LETTER)
            && !ctx.has(Q407_HONORARY_GUARD)
        {
            let letters = q407_torn_letter_count(ctx);
            if letters == 0 {
                return ScriptedOutcome::html_only(page(
                    "Moretti",
                    "Recover my four torn letters from Ol Mahum Patrols.",
                    "",
                ));
            }
            if letters < 4 {
                return ScriptedOutcome::html_only(page(
                    "Moretti",
                    &format!("Torn letters: {letters}/4."),
                    "",
                ));
            }
            let mut out = ScriptedOutcome::none();
            for &item in Q407_TORN_LETTERS {
                out.take(item);
            }
            out.give(Q407_MORETTIS_HERB, 1)
                .give(Q407_MORETTIS_LETTER, 1)
                .set_cond(4)
                .sound(SOUND_MIDDLE);
            return out.with_html(page("Moretti", "Take my herb and letter to Prias.", ""));
        }
        if ctx.has(Q407_PRIAS_LETTER) {
            if ctx.has(Q407_MORETTIS_HERB) {
                return ScriptedOutcome::html_only(page(
                    "Moretti",
                    "Take the herb to Prias before returning.",
                    "",
                ));
            }
            let mut out = ScriptedOutcome::none();
            out.take(Q407_PRIAS_LETTER)
                .give(Q407_HONORARY_GUARD, 1)
                .set_cond(8)
                .sound(SOUND_MIDDLE);
            return out.with_html(page("Moretti", "Take this Honorary Guard to Reisa.", ""));
        }
        if ctx.has(Q407_HONORARY_GUARD) {
            return ScriptedOutcome::html_only(page(
                "Moretti",
                "Take the Honorary Guard to Reisa.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page("Moretti", "Continue your trial.", ""));
    }

    if npc_id == Q407_BABENCO {
        return ScriptedOutcome::html_only(page(
            "Babenco",
            "Ol Mahum Patrols roam east of Gludio.",
            "",
        ));
    }

    if npc_id == Q407_PRIAS && ctx.has(Q407_MORETTIS_LETTER) && ctx.has(Q407_MORETTIS_HERB) {
        if !ctx.has(Q407_RUSTED_KEY) {
            let mut out = ScriptedOutcome::none();
            out.set_cond(5);
            return out.with_html(page(
                "Prias",
                "Find the Rusted Key from an Ol Mahum Sentry.",
                "",
            ));
        }
        let mut out = ScriptedOutcome::none();
        out.take(Q407_RUSTED_KEY)
            .take(Q407_MORETTIS_HERB)
            .take(Q407_MORETTIS_LETTER)
            .give(Q407_PRIAS_LETTER, 1)
            .set_cond(7)
            .sound(SOUND_MIDDLE);
        return out.with_html(page("Prias", "Take my letter to Moretti.", ""));
    }
    if npc_id == Q407_PRIAS && ctx.has(Q407_PRIAS_LETTER) {
        return ScriptedOutcome::html_only(page("Prias", "Take my letter to Moretti.", ""));
    }

    ScriptedOutcome::html_only(page("Quest", "Continue your trial.", ""))
}

fn q407_on_kill(
    ctx: &ScriptedContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    if !ctx.is_started() || ctx.cond() <= 0 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    if npc_id == Q407_OL_MAHUM_PATROL {
        let torn = q407_torn_letter_count(ctx);
        if let Some(&letter) = Q407_TORN_LETTERS.iter().find(|&&item| !ctx.has(item)) {
            out.give(letter, 1);
            if torn.saturating_add(1) == 4 {
                out.set_cond(3).sound(SOUND_MIDDLE);
            } else {
                out.sound(SOUND_ITEMGET);
            }
        }
    } else if npc_id == Q407_OL_MAHUM_SENTRY
        && ctx.has(Q407_MORETTIS_HERB)
        && ctx.has(Q407_MORETTIS_LETTER)
        && !ctx.has(Q407_RUSTED_KEY)
        && rng() < 0.6
    {
        out.give(Q407_RUSTED_KEY, 1)
            .set_cond(6)
            .sound(SOUND_MIDDLE);
    }
    out
}

// ============================================================================
// Q408: Path to Elven Wizard
// ============================================================================

fn q408_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.class_id != 25 || ctx.level < 19 || ctx.has(Q408_ETERNITY_DIAMOND) {
            return out;
        }
        out.set_state(QuestStatus::Started).set_cond(1);
        if !ctx.has(Q408_FERTILITY_PERIDOT) {
            out.give(Q408_FERTILITY_PERIDOT, 1);
        }
        out.sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Rosella",
            "Recover the Ruby, Aquamarine, and Nobility Amethyst.",
            "",
        ));
    }
    if !ctx.is_started() || !ctx.has(Q408_FERTILITY_PERIDOT) {
        return out;
    }
    if event == "ruby" && !ctx.has(Q408_MAGICAL_POWERS_RUBY) && !ctx.has(Q408_ROSELLAS_LETTER) {
        out.give(Q408_ROSELLAS_LETTER, 1).set_cond(2);
        return out.with_html(page("Rosella", "Take my letter to Greenis.", ""));
    }
    if event == "aquamarine" && !ctx.has(Q408_PURE_AQUAMARINE) && !ctx.has(Q408_APPETIZING_APPLE) {
        out.give(Q408_APPETIZING_APPLE, 1);
        return out.with_html(page("Rosella", "Take this apple to Thalia.", ""));
    }
    if event == "amethyst" && !ctx.has(Q408_NOBILITY_AMETHYST) && !ctx.has(Q408_IMMORTAL_LOVE) {
        out.give(Q408_IMMORTAL_LOVE, 1);
        return out.with_html(page("Rosella", "Take Immortal Love to Northwind.", ""));
    }
    if event == "grain" && ctx.has(Q408_ROSELLAS_LETTER) {
        out.take_all(Q408_ROSELLAS_LETTER);
        if !ctx.has(Q408_CHARM_OF_GRAIN) {
            out.give(Q408_CHARM_OF_GRAIN, 1);
        }
        return out.with_html(page(
            "Greenis",
            "Collect five Red Down from Pincer Spiders.",
            "",
        ));
    }
    if event == "sap" && ctx.has(Q408_APPETIZING_APPLE) {
        out.take_all(Q408_APPETIZING_APPLE);
        if !ctx.has(Q408_SAP_OF_MOTHER_TREE) {
            out.give(Q408_SAP_OF_MOTHER_TREE, 1);
        }
        return out.with_html(page(
            "Thalia",
            "Collect five Gold Leaves from Dryad Elders.",
            "",
        ));
    }
    out
}

fn q408_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Rosella",
            "You have already completed the Path to Elven Wizard.",
            "",
        ));
    }
    if !ctx.is_started() {
        if npc_id != Q408_ROSELLA || ctx.class_id != 25 {
            return ScriptedOutcome::html_only(page(
                "Quest",
                "This path is not for your current class.",
                "",
            ));
        }
        if ctx.has(Q408_ETERNITY_DIAMOND) {
            return ScriptedOutcome::html_only(page(
                "Rosella",
                "You have already earned the Eternity Diamond.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(if ctx.level < 19 {
            page("Rosella", "Come back after reaching level 19.", "")
        } else {
            page(
                "Rosella",
                "Do you seek the path of an Elven Wizard?",
                &link(408, "start", "Accept the trial."),
            )
        });
    }

    if npc_id == Q408_ROSELLA {
        if ctx.has(Q408_MAGICAL_POWERS_RUBY)
            && ctx.has(Q408_PURE_AQUAMARINE)
            && ctx.has(Q408_NOBILITY_AMETHYST)
            && ctx.has(Q408_FERTILITY_PERIDOT)
        {
            let mut out = ScriptedOutcome::none();
            out.award_first_prof(
                26,
                Some(page(
                    "Rosella",
                    "Reach level {level} to become an Elven Wizard.",
                    "",
                )),
                page(
                    "Rosella",
                    "Your profession could not be granted. Keep your gems and try again.",
                    "",
                ),
            )
            .reward_exp_sp(3200, 1890)
            .take_all(Q408_MAGICAL_POWERS_RUBY)
            .take_all(Q408_PURE_AQUAMARINE)
            .take_all(Q408_NOBILITY_AMETHYST)
            .take_all(Q408_FERTILITY_PERIDOT);
            if !ctx.has(Q408_ETERNITY_DIAMOND) {
                out.give(Q408_ETERNITY_DIAMOND, 1);
            }
            out.sound(SOUND_FINISH).exit(false);
            return out.with_html(page(
                "Rosella",
                "You have completed the Path to Elven Wizard and become an Elven Wizard.",
                "",
            ));
        }
        if ctx.has(Q408_ROSELLAS_LETTER) {
            return ScriptedOutcome::html_only(page("Rosella", "Take my letter to Greenis.", ""));
        }
        if ctx.has(Q408_CHARM_OF_GRAIN) {
            return ScriptedOutcome::html_only(page(
                "Rosella",
                &format!(
                    "Red Down: {}/5. Return to Greenis when finished.",
                    ctx.count(Q408_RED_DOWN)
                ),
                "",
            ));
        }
        if ctx.has(Q408_APPETIZING_APPLE) {
            return ScriptedOutcome::html_only(page("Rosella", "Take the apple to Thalia.", ""));
        }
        if ctx.has(Q408_SAP_OF_MOTHER_TREE) {
            return ScriptedOutcome::html_only(page(
                "Rosella",
                &format!(
                    "Gold Leaves: {}/5. Return to Thalia when finished.",
                    ctx.count(Q408_GOLD_LEAVES)
                ),
                "",
            ));
        }
        if ctx.has(Q408_IMMORTAL_LOVE) {
            return ScriptedOutcome::html_only(page(
                "Rosella",
                "Take Immortal Love to Northwind.",
                "",
            ));
        }
        if ctx.has(Q408_LUCKY_POTPOURI) {
            return ScriptedOutcome::html_only(page(
                "Rosella",
                &format!(
                    "Amethysts: {}/2. Return to Northwind when finished.",
                    ctx.count(Q408_AMETHYST)
                ),
                "",
            ));
        }
        let mut choices = Vec::new();
        if !ctx.has(Q408_MAGICAL_POWERS_RUBY) {
            choices.push(link(408, "ruby", "Seek the Ruby."));
        }
        if !ctx.has(Q408_PURE_AQUAMARINE) {
            choices.push(link(408, "aquamarine", "Seek the Aquamarine."));
        }
        if !ctx.has(Q408_NOBILITY_AMETHYST) {
            choices.push(link(408, "amethyst", "Seek the Nobility Amethyst."));
        }
        return ScriptedOutcome::html_only(page(
            "Rosella",
            "Choose an elemental trial.",
            &choices.join("<br>"),
        ));
    }

    if npc_id == Q408_GREENIS {
        if ctx.has(Q408_ROSELLAS_LETTER) {
            return ScriptedOutcome::html_only(page(
                "Greenis",
                "Rosella sent you?",
                &link(408, "grain", "Accept Greenis\u{2019}s request."),
            ));
        }
        if ctx.has(Q408_CHARM_OF_GRAIN) && ctx.count(Q408_RED_DOWN) < 5 {
            return ScriptedOutcome::html_only(page(
                "Greenis",
                &format!("Red Down: {}/5.", ctx.count(Q408_RED_DOWN)),
                "",
            ));
        }
        if ctx.has(Q408_CHARM_OF_GRAIN) && ctx.count(Q408_RED_DOWN) >= 5 {
            let mut out = ScriptedOutcome::none();
            out.take_all(Q408_RED_DOWN).take_all(Q408_CHARM_OF_GRAIN);
            if !ctx.has(Q408_MAGICAL_POWERS_RUBY) {
                out.give(Q408_MAGICAL_POWERS_RUBY, 1);
            }
            out.sound(SOUND_MIDDLE);
            return out.with_html(page("Greenis", "Receive the Magical Powers Ruby.", ""));
        }
    }

    if npc_id == Q408_THALIA {
        if ctx.has(Q408_APPETIZING_APPLE) {
            return ScriptedOutcome::html_only(page(
                "Thalia",
                "Bring me this apple?",
                &link(408, "sap", "Offer the apple."),
            ));
        }
        if ctx.has(Q408_SAP_OF_MOTHER_TREE) && ctx.count(Q408_GOLD_LEAVES) < 5 {
            return ScriptedOutcome::html_only(page(
                "Thalia",
                &format!("Gold Leaves: {}/5.", ctx.count(Q408_GOLD_LEAVES)),
                "",
            ));
        }
        if ctx.has(Q408_SAP_OF_MOTHER_TREE) && ctx.count(Q408_GOLD_LEAVES) >= 5 {
            let mut out = ScriptedOutcome::none();
            out.take_all(Q408_GOLD_LEAVES)
                .take_all(Q408_SAP_OF_MOTHER_TREE);
            if !ctx.has(Q408_PURE_AQUAMARINE) {
                out.give(Q408_PURE_AQUAMARINE, 1);
            }
            out.sound(SOUND_MIDDLE);
            return out.with_html(page("Thalia", "Receive the Pure Aquamarine.", ""));
        }
    }

    if npc_id == Q408_NORTHWIND {
        if ctx.has(Q408_IMMORTAL_LOVE) {
            let mut out = ScriptedOutcome::none();
            out.take_all(Q408_IMMORTAL_LOVE);
            if !ctx.has(Q408_LUCKY_POTPOURI) {
                out.give(Q408_LUCKY_POTPOURI, 1);
            }
            return out.with_html(page(
                "Northwind",
                "Collect two Amethysts from Sukar Wererat Leaders.",
                "",
            ));
        }
        if ctx.has(Q408_LUCKY_POTPOURI) && ctx.count(Q408_AMETHYST) < 2 {
            return ScriptedOutcome::html_only(page(
                "Northwind",
                &format!("Amethysts: {}/2.", ctx.count(Q408_AMETHYST)),
                "",
            ));
        }
        if ctx.has(Q408_LUCKY_POTPOURI) && ctx.count(Q408_AMETHYST) >= 2 {
            let mut out = ScriptedOutcome::none();
            out.take_all(Q408_AMETHYST).take_all(Q408_LUCKY_POTPOURI);
            if !ctx.has(Q408_NOBILITY_AMETHYST) {
                out.give(Q408_NOBILITY_AMETHYST, 1);
            }
            out.sound(SOUND_MIDDLE);
            return out.with_html(page("Northwind", "Receive the Nobility Amethyst.", ""));
        }
    }

    ScriptedOutcome::html_only(page("Quest", "Continue your trial.", ""))
}

fn q408_on_kill(
    ctx: &ScriptedContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    if !ctx.is_started() {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    if npc_id == Q408_PINCER_SPIDER && ctx.has(Q408_CHARM_OF_GRAIN) {
        collect_with_sound(
            &mut out,
            ctx,
            DropSpec {
                item_id: Q408_RED_DOWN,
                needed: 5,
                chance: 0.7,
                done_cond: None,
            },
            rng,
        );
    } else if npc_id == Q408_DRYAD_ELDER && ctx.has(Q408_SAP_OF_MOTHER_TREE) {
        collect_with_sound(
            &mut out,
            ctx,
            DropSpec {
                item_id: Q408_GOLD_LEAVES,
                needed: 5,
                chance: 0.4,
                done_cond: None,
            },
            rng,
        );
    } else if npc_id == Q408_SUKAR_WERERAT_LEADER && ctx.has(Q408_LUCKY_POTPOURI) {
        collect_with_sound(
            &mut out,
            ctx,
            DropSpec {
                item_id: Q408_AMETHYST,
                needed: 2,
                chance: 0.4,
                done_cond: None,
            },
            rng,
        );
    }
    out
}

// ============================================================================
// Q409: Path to Elven Oracle
// ============================================================================

fn q409_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.class_id != 25 || ctx.level < 19 || ctx.has(Q409_LEAF_OF_ORACLE) {
            return out;
        }
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .give(Q409_CRYSTAL_MEDALLION, 1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Manuel",
            "Investigate the false prophet Allana.",
            "",
        ));
    }
    // Keep the lizardman encounter retryable until the captain's order is
    // actually obtained so the owner cannot be stranded at cond 2 if another
    // player kills the spawned captain.
    if event == "lizardmen"
        && ctx.is_started()
        && ctx.has(Q409_CRYSTAL_MEDALLION)
        && !ctx.has(Q409_LIZARD_CAPTAIN_ORDER)
    {
        out.spawn(Q409_LIZARDMAN_WARRIOR)
            .spawn(Q409_LIZARDMAN_SCOUT)
            .spawn(Q409_LIZARDMAN)
            .set_cond(2);
        return out.with_html(page(
            "Allana",
            "The lizardmen have appeared. Defend Allana.",
            "",
        ));
    }
    if event == "tamato"
        && ctx.cond() >= 4
        && ctx.has(Q409_LIZARD_CAPTAIN_ORDER)
        && !ctx.has(Q409_TAMATOS_NECKLACE)
    {
        out.spawn(Q409_TAMATO);
        return out.with_html(page("Perrin", "Tamato is coming to defend Perrin.", ""));
    }
    out
}

fn q409_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    let cond = ctx.cond();
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Manuel",
            "You have already completed the Path to Elven Oracle.",
            "",
        ));
    }
    if !ctx.is_started() {
        if npc_id != Q409_MANUEL || ctx.class_id != 25 {
            return ScriptedOutcome::html_only(page(
                "Quest",
                "This path is not for your current class.",
                "",
            ));
        }
        if ctx.has(Q409_LEAF_OF_ORACLE) {
            return ScriptedOutcome::html_only(page(
                "Manuel",
                "You have already earned the Leaf of Oracle.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(if ctx.level < 19 {
            page("Manuel", "Come back after reaching level 19.", "")
        } else {
            page(
                "Manuel",
                "Do you seek the path of an Elven Oracle?",
                &link(409, "start", "Accept the trial."),
            )
        });
    }

    if npc_id == Q409_MANUEL {
        if ctx.has(Q409_MONEY_OF_SWINDLER)
            && ctx.has(Q409_DIARY_OF_ALLANA)
            && ctx.has(Q409_LIZARD_CAPTAIN_ORDER)
            && !ctx.has(Q409_HALF_OF_DIARY)
        {
            let mut out = ScriptedOutcome::none();
            out.award_first_prof(
                29,
                Some(page(
                    "Manuel",
                    "Reach level {level} to become an Elven Oracle.",
                    "",
                )),
                page(
                    "Manuel",
                    "Your profession could not be granted. Keep the evidence and try again.",
                    "",
                ),
            )
            .reward_exp_sp(3200, 1130)
            .take(Q409_MONEY_OF_SWINDLER)
            .take(Q409_DIARY_OF_ALLANA)
            .take(Q409_LIZARD_CAPTAIN_ORDER)
            .take(Q409_CRYSTAL_MEDALLION)
            .give(Q409_LEAF_OF_ORACLE, 1)
            .sound(SOUND_FINISH)
            .exit(false);
            return out.with_html(page(
                "Manuel",
                "You have completed the Path to Elven Oracle and become an Elven Oracle.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page(
            "Manuel",
            "Bring me Allana's diary, Perrin's money, and the Lizard Captain's Order.",
            "",
        ));
    }

    if npc_id == Q409_ALLANA && ctx.has(Q409_CRYSTAL_MEDALLION) {
        if !ctx.has(Q409_LIZARD_CAPTAIN_ORDER) && !ctx.has(Q409_HALF_OF_DIARY) {
            if cond > 2 {
                return ScriptedOutcome::html_only(page(
                    "Allana",
                    "You have driven the lizardmen away.",
                    "",
                ));
            }
            return ScriptedOutcome::html_only(page(
                "Allana",
                "The lizardmen are threatening me.",
                &link(409, "lizardmen", "Defend Allana."),
            ));
        }
        if ctx.has(Q409_LIZARD_CAPTAIN_ORDER) && !ctx.has(Q409_HALF_OF_DIARY) {
            let mut out = ScriptedOutcome::none();
            out.give(Q409_HALF_OF_DIARY, 1)
                .set_cond(4)
                .sound(SOUND_MIDDLE);
            return out.with_html(page(
                "Allana",
                "Take this half of my diary and confront Perrin.",
                "",
            ));
        }
        if ctx.has(Q409_MONEY_OF_SWINDLER)
            && ctx.has(Q409_LIZARD_CAPTAIN_ORDER)
            && ctx.has(Q409_HALF_OF_DIARY)
            && !ctx.has(Q409_DIARY_OF_ALLANA)
        {
            let mut out = ScriptedOutcome::none();
            out.take(Q409_HALF_OF_DIARY)
                .give(Q409_DIARY_OF_ALLANA, 1)
                .set_cond(7)
                .sound(SOUND_MIDDLE);
            return out.with_html(page("Allana", "Take my complete diary to Manuel.", ""));
        }
        if ctx.has(Q409_LIZARD_CAPTAIN_ORDER)
            && ctx.has(Q409_HALF_OF_DIARY)
            && !ctx.has(Q409_TAMATOS_NECKLACE)
        {
            return ScriptedOutcome::html_only(page(
                "Allana",
                "Perrin owes me money. Please find him.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page("Allana", "Continue your investigation.", ""));
    }

    if npc_id == Q409_PERRIN
        && ctx.has(Q409_CRYSTAL_MEDALLION)
        && ctx.has(Q409_LIZARD_CAPTAIN_ORDER)
    {
        if ctx.has(Q409_TAMATOS_NECKLACE) {
            let mut out = ScriptedOutcome::none();
            out.give(Q409_MONEY_OF_SWINDLER, 1)
                .take(Q409_TAMATOS_NECKLACE)
                .set_cond(6)
                .sound(SOUND_MIDDLE);
            return out.with_html(page("Perrin", "Take the money to Allana.", ""));
        }
        if ctx.has(Q409_MONEY_OF_SWINDLER) {
            return ScriptedOutcome::html_only(page("Perrin", "I have already paid Allana.", ""));
        }
        return ScriptedOutcome::html_only(page(
            "Perrin",
            "You will not get Allana's money.",
            &link(409, "tamato", "Challenge Tamato."),
        ));
    }

    ScriptedOutcome::html_only(page("Quest", "Continue your trial.", ""))
}

fn q409_on_kill(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if !ctx.is_started() {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    if npc_id == Q409_LIZARDMAN_WARRIOR && !ctx.has(Q409_LIZARD_CAPTAIN_ORDER) {
        out.give(Q409_LIZARD_CAPTAIN_ORDER, 1)
            .set_cond(3)
            .sound(SOUND_MIDDLE);
    } else if npc_id == Q409_TAMATO && !ctx.has(Q409_TAMATOS_NECKLACE) {
        out.give(Q409_TAMATOS_NECKLACE, 1)
            .set_cond(5)
            .sound(SOUND_MIDDLE);
    }
    out
}
