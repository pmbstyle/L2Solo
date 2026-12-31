//! Scripted starter and racial quests (`Q101..Q108`, `Q151..Q170`).

use crate::declarative::QuestStatus;
use crate::scripted::{
    link, page, quest_drop_amount, ScriptedContext, ScriptedMeta, ScriptedOutcome, COND_ONLY,
    SOUND_ACCEPT, SOUND_FINISH, SOUND_ITEMGET, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[
    101, 102, 103, 104, 105, 106, 107, 108, 151, 152, 153, 154, 155, 156, 157, 158, 159, 160, 161,
    162, 163, 164, 165, 166, 167, 168, 169, 170,
];

const Q102_VARS: &[&str] = &["cond", "medicines"];
const ECHO_CRYSTALS: [i32; 5] = [4412, 4413, 4414, 4415, 4416];

/// Matches `ActorModel.isSpellcaster()` (`[10, 25, 38, 49]` parent class lineages,
/// including all C4 third-profession classes mapped through `Formulas.getParentClassId`).
fn is_spellcaster(class_id: i32) -> bool {
    matches!(
        class_id,
        10..=17
            | 25..=30
            | 38..=43
            | 49..=52
            | 94..=98
            | 103..=105
            | 110..=112
            | 115..=116
    )
}

fn rand_index(rng: &mut impl FnMut() -> f64, len: usize) -> usize {
    if len <= 1 {
        return 0;
    }
    let r = rng();
    if !r.is_finite() || r <= 0.0 {
        return 0;
    }
    let idx = (r * (len as f64)).floor() as usize;
    idx.min(len.saturating_sub(1))
}

fn already_completed() -> ScriptedOutcome {
    ScriptedOutcome::html_only(page(
        "Quest",
        "You have already completed this quest.",
        "",
    ))
}

fn give_echo_crystals(out: &mut ScriptedOutcome) {
    for id in ECHO_CRYSTALS {
        out.give(id, 10);
    }
}

pub fn reward_items(id: i32) -> Vec<i32> {
    let mut items: Vec<i32> = match id {
        101 => vec![738, 1060],
        102 => vec![743, 744, 1060, 1835, 2509],
        103 => vec![975, 1060, 1835, 2509],
        104 => vec![747, 1060, 1835, 2509],
        105 => vec![754, 981, 1060, 1835, 2509],
        106 => vec![989, 1060, 1835, 2509],
        107 => vec![57, 1060, 1510],
        108 => vec![1060, 1511],
        _ => return Vec::new(),
    };
    items.extend_from_slice(&ECHO_CRYSTALS);
    items
}

pub fn meta(id: i32) -> Option<ScriptedMeta> {
    match id {
        101 => Some(ScriptedMeta {
            id: 101,
            name: "Sword of Solidarity",
            npcs: &[7008, 7283],
            start_npcs: &[7008],
            kill_npcs: &[361, 362],
            quest_items: &[739, 740, 741],
            quest_spawns: &[],
            relevant_items: &[740, 741],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        102 => Some(ScriptedMeta {
            id: 102,
            name: "Fungus Fever",
            npcs: &[7284, 7156, 7217, 7219, 7221, 7285],
            start_npcs: &[7284],
            kill_npcs: &[13, 19],
            quest_items: &[964, 965, 966, 1130, 1131, 1132, 1133, 1134, 746],
            quest_spawns: &[],
            relevant_items: &[965, 966, 1131, 1132, 1133, 1134],
            var_keys: Q102_VARS,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        103 => Some(ScriptedMeta {
            id: 103,
            name: "Spirit of Craftsman",
            npcs: &[7307, 7132, 7144],
            start_npcs: &[7307],
            kill_npcs: &[15, 20, 455, 517, 518],
            quest_items: &[968, 969, 970, 1107, 971, 972, 973, 974],
            quest_spawns: &[],
            relevant_items: &[968, 969, 970, 971, 973, 1107],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        104 => Some(ScriptedMeta {
            id: 104,
            name: "Spirit of Mirrors",
            npcs: &[7017, 7041, 7043, 7045],
            start_npcs: &[7017],
            kill_npcs: &[5003, 5004, 5005],
            quest_items: &[748, 1135, 1136, 1137],
            quest_spawns: &[],
            relevant_items: &[1135, 1136, 1137],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: true,
        }),
        105 => Some(ScriptedMeta {
            id: 105,
            name: "Skirmish with the Orcs",
            npcs: &[7218],
            start_npcs: &[7218],
            kill_npcs: &[5059, 5060, 5061, 5062, 5064, 5065, 5067, 5068],
            quest_items: &[1836, 1837, 1838, 1839, 1840, 1841, 1842, 1843, 1844, 1845],
            quest_spawns: &[],
            relevant_items: &[1836, 1837, 1838, 1839, 1840, 1841, 1842, 1843],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        106 => Some(ScriptedMeta {
            id: 106,
            name: "Forgotten Truth",
            npcs: &[7358, 7133],
            start_npcs: &[7358],
            kill_npcs: &[5070],
            quest_items: &[984, 985, 986, 987, 988],
            quest_spawns: &[],
            relevant_items: &[985, 986, 987],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        107 => Some(ScriptedMeta {
            id: 107,
            name: "Merciless Punishment",
            npcs: &[7568, 7580],
            start_npcs: &[7568],
            kill_npcs: &[5041],
            quest_items: &[1553, 1554, 1555, 1557, 1556, 1558],
            quest_spawns: &[],
            relevant_items: &[],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        108 => Some(ScriptedMeta {
            id: 108,
            name: "Jumble Tumble Diamond Fuss",
            npcs: &[7523, 7516, 7521, 7522, 7526, 7529, 7555],
            start_npcs: &[7523],
            kill_npcs: &[323, 324, 480],
            quest_items: &[
                1559, 1560, 1561, 1562, 1563, 1564, 1565, 1566, 1567, 1568, 1569, 1570, 1571,
            ],
            quest_spawns: &[],
            relevant_items: &[1559, 1560, 1561, 1562, 1563, 1564, 1565, 1566, 1567, 1568, 1569],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        151 => Some(ScriptedMeta {
            id: 151,
            name: "Cure for Fever Disease",
            npcs: &[7050, 7032],
            start_npcs: &[7050],
            kill_npcs: &[103, 106, 108],
            quest_items: &[703, 704],
            quest_spawns: &[],
            relevant_items: &[],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        152 => Some(ScriptedMeta {
            id: 152,
            name: "Shards of Golem",
            npcs: &[7035, 7283],
            start_npcs: &[7035],
            kill_npcs: &[16],
            quest_items: &[1008, 1009, 1010, 1011],
            quest_spawns: &[],
            relevant_items: &[1010, 1011],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        153 => Some(ScriptedMeta {
            id: 153,
            name: "Deliver Goods",
            npcs: &[7041, 7002, 7003, 7054],
            start_npcs: &[7041],
            kill_npcs: &[],
            quest_items: &[1012, 1013, 1014, 1015, 1016, 1017, 1018],
            quest_spawns: &[],
            relevant_items: &[1013, 1014, 1015, 1016, 1017, 1018],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: false,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        154 => Some(ScriptedMeta {
            id: 154,
            name: "Sacrifice to the Sea",
            npcs: &[7312, 7051, 7055],
            start_npcs: &[7312],
            kill_npcs: &[481, 544, 545],
            quest_items: &[1032, 1033, 1034],
            quest_spawns: &[],
            relevant_items: &[1032],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        155 => Some(ScriptedMeta {
            id: 155,
            name: "Find Sir Windawood",
            npcs: &[7042, 7311],
            start_npcs: &[7042],
            kill_npcs: &[],
            quest_items: &[1019],
            quest_spawns: &[],
            relevant_items: &[],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: false,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        156 => Some(ScriptedMeta {
            id: 156,
            name: "Millennium Love",
            npcs: &[7368, 7369],
            start_npcs: &[7368],
            kill_npcs: &[],
            quest_items: &[1022, 1023],
            quest_spawns: &[],
            relevant_items: &[],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: false,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        157 => Some(ScriptedMeta {
            id: 157,
            name: "Recover Smuggled Goods",
            npcs: &[7005],
            start_npcs: &[7005],
            kill_npcs: &[121],
            quest_items: &[1024],
            quest_spawns: &[],
            relevant_items: &[1024],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        158 => Some(ScriptedMeta {
            id: 158,
            name: "Seed of Evil",
            npcs: &[7031],
            start_npcs: &[7031],
            kill_npcs: &[5016],
            quest_items: &[1025],
            quest_spawns: &[],
            relevant_items: &[1025],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        159 => Some(ScriptedMeta {
            id: 159,
            name: "Protect the Water Source",
            npcs: &[7154],
            start_npcs: &[7154],
            kill_npcs: &[5017],
            quest_items: &[1035, 1071, 1072],
            quest_spawns: &[],
            relevant_items: &[1035, 1071, 1072],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        160 => Some(ScriptedMeta {
            id: 160,
            name: "Nerupa's Request",
            npcs: &[7370, 7147, 7149, 7152],
            start_npcs: &[7370],
            kill_npcs: &[],
            quest_items: &[1026, 1027, 1028, 1029],
            quest_spawns: &[],
            relevant_items: &[],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: false,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        161 => Some(ScriptedMeta {
            id: 161,
            name: "Fruit of the Mothertree",
            npcs: &[7362, 7371],
            start_npcs: &[7362],
            kill_npcs: &[],
            quest_items: &[1036, 1037],
            quest_spawns: &[],
            relevant_items: &[],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: false,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        162 => Some(ScriptedMeta {
            id: 162,
            name: "Curse of the Underground Fortress",
            npcs: &[7147],
            start_npcs: &[7147],
            kill_npcs: &[33, 345, 371, 463, 464, 504],
            quest_items: &[1158, 1159],
            quest_spawns: &[],
            relevant_items: &[1158, 1159],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        163 => Some(ScriptedMeta {
            id: 163,
            name: "Legacy of the Poet",
            npcs: &[7220],
            start_npcs: &[7220],
            kill_npcs: &[372, 373],
            quest_items: &[1038, 1039, 1040, 1041],
            quest_spawns: &[],
            relevant_items: &[1038, 1039, 1040, 1041],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        164 => Some(ScriptedMeta {
            id: 164,
            name: "Blood Fiend",
            npcs: &[7149],
            start_npcs: &[7149],
            kill_npcs: &[5021],
            quest_items: &[1044],
            quest_spawns: &[],
            relevant_items: &[1044],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        165 => Some(ScriptedMeta {
            id: 165,
            name: "Shilen's Hunt",
            npcs: &[7348],
            start_npcs: &[7348],
            kill_npcs: &[456, 529, 532, 536],
            quest_items: &[1160],
            quest_spawns: &[],
            relevant_items: &[1160],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        166 => Some(ScriptedMeta {
            id: 166,
            name: "Mass of Darkness",
            npcs: &[7130, 7135, 7139, 7143],
            start_npcs: &[7130],
            kill_npcs: &[],
            quest_items: &[1088, 1089, 1090, 1091],
            quest_spawns: &[],
            relevant_items: &[1089, 1090, 1091],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: false,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        167 => Some(ScriptedMeta {
            id: 167,
            name: "Dwarven Kinship",
            npcs: &[7350, 7255, 7210],
            start_npcs: &[7350],
            kill_npcs: &[],
            quest_items: &[1076, 1106],
            quest_spawns: &[],
            relevant_items: &[],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: false,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        168 => Some(ScriptedMeta {
            id: 168,
            name: "Deliver Supplies",
            npcs: &[7349, 7355, 7357, 7360],
            start_npcs: &[7349],
            kill_npcs: &[],
            quest_items: &[1153, 1154, 1155, 1156, 1157],
            quest_spawns: &[],
            relevant_items: &[1155, 1156, 1157],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: false,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        169 => Some(ScriptedMeta {
            id: 169,
            name: "Offspring of Nightmares",
            npcs: &[7145],
            start_npcs: &[7145],
            kill_npcs: &[105, 25],
            quest_items: &[1030, 1031],
            quest_spawns: &[],
            relevant_items: &[1030, 1031],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        170 => Some(ScriptedMeta {
            id: 170,
            name: "Dangerous Seduction",
            npcs: &[7305],
            start_npcs: &[7305],
            kill_npcs: &[5022],
            quest_items: &[1046],
            quest_spawns: &[],
            relevant_items: &[1046],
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
        101 => match event {
            "start" | "handle" => Some(7008),
            "dir" | "note" | "reward" => Some(7283),
            _ => None,
        },
        102 => (event == "start").then_some(7284),
        103 => (event == "start").then_some(7307),
        104 => (event == "start").then_some(7017),
        105 => (event == "start").then_some(7218),
        106 => (event == "start").then_some(7358),
        107 => (event == "start").then_some(7568),
        108 => (event == "start").then_some(7523),
        151 => (event == "start").then_some(7050),
        152 => (event == "start").then_some(7035),
        153 => (event == "start").then_some(7041),
        154 => (event == "start").then_some(7312),
        155 => (event == "start").then_some(7042),
        156 => (event == "start").then_some(7368),
        157 => (event == "start").then_some(7005),
        158 => (event == "start").then_some(7031),
        159 => (event == "start").then_some(7154),
        160 => (event == "start").then_some(7370),
        161 => (event == "start").then_some(7362),
        162 => (event == "start").then_some(7147),
        163 => (event == "start").then_some(7220),
        164 => (event == "start").then_some(7149),
        165 => (event == "start").then_some(7348),
        166 => (event == "start").then_some(7130),
        167 => match event {
            "start" => Some(7350),
            "haprock" | "haprock_finish" => Some(7255),
            "norman_finish" => Some(7210),
            _ => None,
        },
        168 => match event {
            "start" | "jenna" | "reward" => Some(7349),
            "harant" => Some(7360),
            "roselyn" => Some(7355),
            "kristin" => Some(7357),
            _ => None,
        },
        169 => (event == "start").then_some(7145),
        170 => (event == "start").then_some(7305),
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
        101 => q101_on_event(ctx, event),
        102 => q102_on_event(ctx, event),
        103 => q103_on_event(ctx, event),
        104 => q104_on_event(ctx, event),
        105 => q105_on_event(ctx, event, rng),
        106 => q106_on_event(ctx, event),
        107 => q107_on_event(ctx, event),
        108 => q108_on_event(ctx, event),
        151 => q151_on_event(ctx, event),
        152 => q152_on_event(ctx, event),
        153 => q153_on_event(ctx, event),
        154 => q154_on_event(ctx, event),
        155 => q155_on_event(ctx, event),
        156 => q156_on_event(ctx, event),
        157 => q157_on_event(ctx, event),
        158 => q158_on_event(ctx, event),
        159 => q159_on_event(ctx, event),
        160 => q160_on_event(ctx, event),
        161 => q161_on_event(ctx, event),
        162 => q162_on_event(ctx, event),
        163 => q163_on_event(ctx, event),
        164 => q164_on_event(ctx, event),
        165 => q165_on_event(ctx, event),
        166 => q166_on_event(ctx, event),
        167 => q167_on_event(ctx, event),
        168 => q168_on_event(ctx, event),
        169 => q169_on_event(ctx, event),
        170 => q170_on_event(ctx, event),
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
        101 => q101_on_talk(ctx, npc_id),
        102 => q102_on_talk(ctx, npc_id),
        103 => q103_on_talk(ctx, npc_id),
        104 => q104_on_talk(ctx, npc_id),
        105 => q105_on_talk(ctx, rng),
        106 => q106_on_talk(ctx, npc_id),
        107 => q107_on_talk(ctx, npc_id),
        108 => q108_on_talk(ctx, npc_id),
        151 => q151_on_talk(ctx, npc_id),
        152 => q152_on_talk(ctx, npc_id),
        153 => q153_on_talk(ctx, npc_id),
        154 => q154_on_talk(ctx, npc_id),
        155 => q155_on_talk(ctx, npc_id),
        156 => q156_on_talk(ctx, npc_id),
        157 => q157_on_talk(ctx),
        158 => q158_on_talk(ctx),
        159 => q159_on_talk(ctx),
        160 => q160_on_talk(ctx, npc_id),
        161 => q161_on_talk(ctx, npc_id),
        162 => q162_on_talk(ctx),
        163 => q163_on_talk(ctx),
        164 => q164_on_talk(ctx),
        165 => q165_on_talk(ctx),
        166 => q166_on_talk(ctx, npc_id),
        167 => q167_on_talk(ctx, npc_id),
        168 => q168_on_talk(ctx, npc_id),
        169 => q169_on_talk(ctx),
        170 => q170_on_talk(ctx),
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
        101 => q101_on_kill(ctx, rng),
        102 => q102_on_kill(ctx, rng),
        103 => q103_on_kill(ctx, npc_id, rng),
        104 => q104_on_kill(ctx, npc_id),
        105 => q105_on_kill(ctx, npc_id),
        106 => q106_on_kill(ctx, rng),
        107 => q107_on_kill(ctx),
        108 => q108_on_kill(ctx, npc_id, rng),
        151 => q151_on_kill(ctx, rng),
        152 => q152_on_kill(ctx, rng),
        154 => q154_on_kill(ctx, rng),
        157 => q157_on_kill(ctx, rng),
        158 => q158_on_kill(ctx),
        159 => q159_on_kill(ctx, rng),
        162 => q162_on_kill(ctx, npc_id, rng),
        163 => q163_on_kill(ctx, rng),
        164 => q164_on_kill(ctx),
        165 => q165_on_kill(ctx, npc_id, rng),
        169 => q169_on_kill(ctx, rng),
        170 => q170_on_kill(ctx),
        _ => ScriptedOutcome::none(),
    }
}

// ---------------------------------------------------------------------------
// Q101: Sword of Solidarity
// ---------------------------------------------------------------------------

fn q101_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    if event == "start" && !ctx.is_started() {
        if ctx.is_completed() || ctx.race != 0 || ctx.level < 9 {
            return out;
        }
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .give(796, 1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page("Roien", "Take this letter to Altran.", ""));
    }
    let step: Option<(i32, i32, &[i32], i32)> = match event {
        "dir" => Some((1, 2, &[796], 937)),
        "note" => Some((3, 4, &[937, 741, 740], 742)),
        "handle" => Some((4, 5, &[742], 739)),
        _ => None,
    };
    if let Some((need_cond, next_cond, takes, give_id)) = step {
        if ctx.cond() == need_cond {
            for &z in takes {
                out.take_or_none(z);
            }
            out.give(give_id, 1).set_cond(next_cond).sound(SOUND_MIDDLE);
            return out.with_html(page("Quest", "Continue the task.", ""));
        }
    }
    if event == "reward" && ctx.cond() == 5 {
        out.take_or_none(739).give(738, 1).give(1060, 100);
        give_echo_crystals(&mut out);
        // Note: `ActorModel` does not define `isNewbie()`, so `a.isNewbie?.()` is always falsy.
        out.sound(SOUND_FINISH).exit(false);
        return out.with_html(page("Altran", "The Sword of Solidarity is yours.", ""));
    }
    out
}

fn q101_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if npc_id == 7008 && ctx.race == 0 && ctx.level >= 9 {
            page(
                "Roien",
                "Will you restore the sword?",
                &link(101, "start", "Accept."),
            )
        } else {
            page("Roien", "Humans of level 9 or higher only.", "")
        });
    }
    let c = ctx.cond();
    let ev = if npc_id == 7283 {
        match c {
            1 => Some("dir"),
            3 => Some("note"),
            5 => Some("reward"),
            _ => None,
        }
    } else if c == 4 {
        Some("handle")
    } else {
        None
    };
    ScriptedOutcome::html_only(match ev {
        Some(e) => page("Quest", "Continue. ", &link(101, e, "Continue.")),
        None => page("Quest", "Continue the restoration.", ""),
    })
}

fn q101_on_kill(ctx: &ScriptedContext, rng: &mut impl FnMut() -> f64) -> ScriptedOutcome {
    if ctx.cond() != 2 || rng() >= 0.2 {
        return ScriptedOutcome::none();
    }
    let has_t = ctx.has(741);
    let has_b = ctx.has(740);
    let id = if has_t { 740 } else { 741 };
    if ctx.has(id) {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.give(id, 1);
    if (has_t || id == 741) && (has_b || id == 740) {
        out.set_cond(3).sound(SOUND_MIDDLE);
    } else {
        out.sound(SOUND_ITEMGET);
    }
    out
}

// ---------------------------------------------------------------------------
// Q102: Fungus Fever
// ---------------------------------------------------------------------------

fn q102_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.race != 1 || ctx.level < 12 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .give(964, 1)
        .sound(SOUND_ACCEPT);
    out.with_html(page("Alberius", "Take this letter to Cobendell.", ""))
}

fn q102_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if npc_id == 7284 && ctx.race == 1 && ctx.level >= 12 {
            page(
                "Alberius",
                "Will you cure the fever?",
                &link(102, "start", "Accept."),
            )
        } else {
            page("Alberius", "Only level 12 elves may help.", "")
        });
    }
    let c = ctx.cond();
    let mut out = ScriptedOutcome::none();
    if npc_id == 7156 && c == 1 {
        out.take_or_html(
            964,
            page("Cobendell", "You do not have Alberius's Letter.", ""),
        )
        .give(965, 1)
        .set_cond(2)
        .sound(SOUND_MIDDLE);
        return out.with_html(page("Cobendell", "Collect ten Dryad Tears.", ""));
    }
    if npc_id == 7156 && c == 3 {
        if ctx.count(966) < 10 || !ctx.has(965) {
            return ScriptedOutcome::html_only(page(
                "Cobendell",
                "You do not have ten Dryad's Tears and the Evergreen Amulet.",
                "",
            ));
        }
        out.take_all(966).take(965);
        for z in [1130, 1131, 1132, 1133, 1134] {
            out.give(z, 1);
        }
        out.set_cond(4).sound(SOUND_MIDDLE);
        return out.with_html(page("Cobendell", "Deliver the medicines.", ""));
    }
    if npc_id == 7284 && c == 4 {
        out.take_or_html(
            1130,
            page("Alberius", "You do not have Cobendell's Medicine.", ""),
        )
        .give(746, 1)
        .set_cond(5)
        .set_var("medicines", 4)
        .sound(SOUND_MIDDLE);
        return out.with_html(page("Alberius", "Deliver the remaining medicines.", ""));
    }
    if c == 5 {
        let med_item = match npc_id {
            7217 => Some(1131),
            7219 => Some(1132),
            7221 => Some(1133),
            7285 => Some(1134),
            _ => None,
        };
        if let Some(item) = med_item {
            if ctx.has(item) {
                out.take(item);
                let left = ctx.get_int("medicines").saturating_sub(1);
                out.set_var("medicines", left);
                if left == 0 {
                    out.set_cond(6).sound(SOUND_MIDDLE);
                }
            }
            return out.with_html(page("Elf", "Thank you for the medicine.", ""));
        }
    }
    if npc_id == 7284 && c == 6 {
        out.take_or_html(
            746,
            page("Alberius", "You do not have Alberius's List.", ""),
        );
        let mage = is_spellcaster(ctx.class_id);
        out.give(if mage { 744 } else { 743 }, 1)
            .give(if mage { 2509 } else { 1835 }, if mage { 500 } else { 1000 })
            .give(1060, 100);
        give_echo_crystals(&mut out);
        out.sound(SOUND_FINISH).exit(false);
        return out.with_html(page("Alberius", "The fever has passed.", ""));
    }
    ScriptedOutcome::html_only(page("Quest", "Continue your task.", ""))
}

fn q102_on_kill(ctx: &ScriptedContext, rng: &mut impl FnMut() -> f64) -> ScriptedOutcome {
    let cur = ctx.count(966);
    if ctx.cond() != 2 || cur >= 10 || rng() >= 0.3 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.give(966, 1);
    if cur.saturating_add(1) >= 10 {
        out.set_cond(3).sound(SOUND_MIDDLE);
    } else {
        out.sound(SOUND_ITEMGET);
    }
    out
}

// ---------------------------------------------------------------------------
// Q103: Spirit of Craftsman
// ---------------------------------------------------------------------------

struct Q103Step {
    take: &'static [i32],
    give: i32,
    next: i32,
    who: &'static str,
    ok: &'static str,
    what: &'static str,
}

fn q103_step(ctx: &ScriptedContext, step: &Q103Step) -> ScriptedOutcome {
    for &z in step.take {
        let req = if z == 1107 { 10 } else { 1 };
        if ctx.count(z) < req {
            return ScriptedOutcome::html_only(page(
                step.who,
                &format!("You do not have {}.", step.what),
                "",
            ));
        }
    }
    let mut out = ScriptedOutcome::none();
    for &z in step.take {
        out.take_qty(z, if z == 1107 { 10 } else { 1 });
    }
    out.give(step.give, 1)
        .set_cond(step.next)
        .sound(SOUND_MIDDLE);
    out.with_html(page(step.who, step.ok, ""))
}

fn q103_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.race != 2 || ctx.level < 10 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .give(968, 1)
        .sound(SOUND_ACCEPT);
    out.with_html(page("Karrod", "Take this letter to Cecktinon.", ""))
}

fn q103_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if npc_id == 7307 && ctx.race == 2 && ctx.level >= 10 {
            page(
                "Karrod",
                "Will you aid the craftsman?",
                &link(103, "start", "Accept."),
            )
        } else {
            page("Karrod", "Only level 10 dark elves may help.", "")
        });
    }
    match (npc_id, ctx.cond()) {
        (7132, 1) => q103_step(
            ctx,
            &Q103Step {
                take: &[968],
                give: 969,
                next: 2,
                who: "Cecktinon",
                ok: "Speak with Harne.",
                what: "Karrod's Letter",
            },
        ),
        (7144, 2) => q103_step(
            ctx,
            &Q103Step {
                take: &[969],
                give: 970,
                next: 3,
                who: "Harne",
                ok: "Bring ten bone fragments.",
                what: "Cecktinon's First Voucher",
            },
        ),
        (7144, 4) => q103_step(
            ctx,
            &Q103Step {
                take: &[970, 1107],
                give: 971,
                next: 5,
                who: "Harne",
                ok: "Return to Cecktinon.",
                what: "Cecktinon's Second Voucher and ten Bone Fragments",
            },
        ),
        (7132, 5) => q103_step(
            ctx,
            &Q103Step {
                take: &[971],
                give: 972,
                next: 6,
                who: "Cecktinon",
                ok: "Use the oil on a zombie.",
                what: "the Soul Catcher",
            },
        ),
        (7132, 7) => q103_step(
            ctx,
            &Q103Step {
                take: &[973],
                give: 974,
                next: 8,
                who: "Cecktinon",
                ok: "Return to Karrod.",
                what: "the Zombie Head",
            },
        ),
        (7307, 8) => {
            let mut out = ScriptedOutcome::none();
            out.take_or_html(
                974,
                page("Karrod", "You do not have the Steelbender Head.", ""),
            );
            let mage = is_spellcaster(ctx.class_id);
            out.give(975, 1)
                .give(1060, 100)
                .give(if mage { 2509 } else { 1835 }, if mage { 500 } else { 1000 });
            give_echo_crystals(&mut out);
            out.sound(SOUND_FINISH).exit(false);
            out.with_html(page("Karrod", "The spirit is at peace.", ""))
        }
        _ => {
            let who = match npc_id {
                7132 => "Cecktinon",
                7144 => "Harne",
                _ => "Karrod",
            };
            ScriptedOutcome::html_only(page(who, "Continue your task.", ""))
        }
    }
}

fn q103_on_kill(
    ctx: &ScriptedContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    let c = ctx.cond();
    let mut out = ScriptedOutcome::none();
    if c == 3 && matches!(npc_id, 455 | 517 | 518) {
        let cur = ctx.count(1107);
        if cur < 10 && rng() < 0.3 {
            out.give(1107, 1);
            if cur.saturating_add(1) >= 10 {
                out.set_cond(4).sound(SOUND_MIDDLE);
            } else {
                out.sound(SOUND_ITEMGET);
            }
        }
        return out;
    }
    if c == 6 && matches!(npc_id, 15 | 20) && rng() < 0.3 {
        out.take_or_none(972)
            .give(973, 1)
            .set_cond(7)
            .sound(SOUND_MIDDLE);
    }
    out
}

// ---------------------------------------------------------------------------
// Q104: Spirit of Mirrors
// ---------------------------------------------------------------------------

fn q104_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.race != 0 || ctx.level < 10 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started).set_cond(1);
    for _ in 0..3 {
        out.give(748, 1);
    }
    out.sound(SOUND_ACCEPT);
    out.with_html(page("Gallint", "Bind the three Oak Wands.", ""))
}

fn q104_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if npc_id == 7017 && ctx.race == 0 && ctx.level >= 10 {
            page(
                "Gallint",
                "Will you bind the spirits?",
                &link(104, "start", "Accept."),
            )
        } else {
            page("Gallint", "Humans of level 10 or higher only.", "")
        });
    }
    if npc_id != 7017 && ctx.cond() == 1 {
        let mut out = ScriptedOutcome::none();
        out.set_cond(2).sound(SOUND_MIDDLE);
        return out.with_html(page("Quest", "Seek the spirits.", ""));
    }
    if npc_id == 7017 && ctx.has(1135) && ctx.has(1136) && ctx.has(1137) {
        let mut out = ScriptedOutcome::none();
        out.take(1135).take(1136).take(1137);
        let mage = is_spellcaster(ctx.class_id);
        out.give(747, 1)
            .give(1060, 100)
            .give(if mage { 2509 } else { 1835 }, if mage { 500 } else { 1000 });
        give_echo_crystals(&mut out);
        // Note: `ActorModel` does not define `isNewbie()`, so `a.isNewbie?.()` is always falsy.
        out.sound(SOUND_FINISH).exit(false);
        return out.with_html(page("Gallint", "The Wand of Adept is yours.", ""));
    }
    ScriptedOutcome::html_only(page(
        "Gallint",
        "Equip an Oak Wand and defeat each spirit.",
        "",
    ))
}

fn q104_on_kill(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if !ctx.is_started() || ctx.equipped_weapon_id != 748 {
        return ScriptedOutcome::none();
    }
    let item = match npc_id {
        5003 => 1135,
        5004 => 1136,
        5005 => 1137,
        _ => return ScriptedOutcome::none(),
    };
    if ctx.has(item) {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.take(748).give(item, 1);
    let all = [1135, 1136, 1137].iter().all(|&z| z == item || ctx.has(z));
    if all {
        out.set_cond(3).sound(SOUND_MIDDLE);
    } else {
        out.sound(SOUND_ITEMGET);
    }
    out
}

// ---------------------------------------------------------------------------
// Q105: Skirmish with the Orcs
// ---------------------------------------------------------------------------

fn q105_on_event(
    ctx: &ScriptedContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.race != 1 || ctx.level < 10 {
        return ScriptedOutcome::none();
    }
    const ORDERS_1: [i32; 4] = [1836, 1837, 1838, 1839];
    let chosen = ORDERS_1
        .get(rand_index(rng, ORDERS_1.len()))
        .copied()
        .unwrap_or(1836);
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .give(chosen, 1)
        .sound(SOUND_ACCEPT);
    out.with_html(page("Kendell", "Defeat the chief named in my orders.", ""))
}

fn q105_on_talk(ctx: &ScriptedContext, rng: &mut impl FnMut() -> f64) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if ctx.race == 1 && ctx.level >= 10 {
            page(
                "Kendell",
                "Will you fight the Kaboo?",
                &link(105, "start", "Accept."),
            )
        } else {
            page("Kendell", "Only elves of level 10 or higher.", "")
        });
    }
    let c = ctx.cond();
    let mut out = ScriptedOutcome::none();
    if c == 2 {
        out.take_qty_or_html(
            1844,
            -1,
            page("Kendell", "You do not have the Kaboo Chief's 1st Torque.", ""),
        );
        for z in [1836, 1837, 1838, 1839] {
            out.take_all(z);
        }
        const ORDERS_2: [i32; 4] = [1840, 1841, 1842, 1843];
        let chosen = ORDERS_2
            .get(rand_index(rng, ORDERS_2.len()))
            .copied()
            .unwrap_or(1840);
        out.give(chosen, 1).set_cond(3).sound(SOUND_MIDDLE);
        return out.with_html(page("Kendell", "Now defeat another chief.", ""));
    }
    if c == 4 {
        out.take_qty_or_html(
            1845,
            -1,
            page("Kendell", "You do not have the Kaboo Chief's 2nd Torque.", ""),
        );
        for z in [1840, 1841, 1842, 1843] {
            out.take_all(z);
        }
        let mage = is_spellcaster(ctx.class_id);
        out.give(if mage { 754 } else { 981 }, 1)
            .give(1060, 100)
            .give(if mage { 2509 } else { 1835 }, if mage { 500 } else { 1000 });
        give_echo_crystals(&mut out);
        // Note: `ActorModel` does not define `isNewbie()`, so `a.isNewbie?.()` is always falsy.
        out.sound(SOUND_FINISH).exit(false);
        return out.with_html(page("Kendell", "The forest is safer now.", ""));
    }
    ScriptedOutcome::html_only(page("Kendell", "Continue your task.", ""))
}

fn q105_on_kill(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    let c = ctx.cond();
    let mut out = ScriptedOutcome::none();
    if c == 1 {
        let order = match npc_id {
            5059 => Some(1836),
            5060 => Some(1837),
            5061 => Some(1838),
            5062 => Some(1839),
            _ => None,
        };
        if let Some(o) = order {
            if ctx.has(o) {
                out.give(1844, 1).set_cond(2).sound(SOUND_MIDDLE);
            }
        }
    } else if c == 3 {
        let order = match npc_id {
            5064 => Some(1840),
            5065 => Some(1841),
            5067 => Some(1842),
            5068 => Some(1843),
            _ => None,
        };
        if let Some(o) = order {
            if ctx.has(o) {
                out.give(1845, 1).set_cond(4).sound(SOUND_MIDDLE);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Q106: Forgotten Truth
// ---------------------------------------------------------------------------

fn q106_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.race != 2 || ctx.level < 10 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .give(984, 1)
        .sound(SOUND_ACCEPT);
    out.with_html(page("Thifiell", "Take the talisman to Kartia.", ""))
}

fn q106_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if npc_id == 7358 && ctx.race == 2 && ctx.level >= 10 {
            page(
                "Thifiell",
                "Will you recover the truth?",
                &link(106, "start", "Accept."),
            )
        } else {
            page("Thifiell", "Only dark elves of level 10 or higher.", "")
        });
    }
    let c = ctx.cond();
    let mut out = ScriptedOutcome::none();
    if npc_id == 7133 && c == 1 {
        out.take_or_html(
            984,
            page("Kartia", "You do not have the 1st Onyx Talisman.", ""),
        )
        .give(985, 1)
        .set_cond(2)
        .sound(SOUND_MIDDLE);
        return out.with_html(page("Kartia", "Find the scroll and tablet.", ""));
    }
    if npc_id == 7133 && c == 3 {
        if !ctx.has(985) || !ctx.has(986) || !ctx.has(987) {
            return ScriptedOutcome::html_only(page(
                "Kartia",
                "You do not have the 2nd Onyx Talisman, Ancient Scroll and Ancient Clay Tablet.",
                "",
            ));
        }
        out.take(985)
            .take(986)
            .take(987)
            .give(988, 1)
            .set_cond(4)
            .sound(SOUND_MIDDLE);
        return out.with_html(page("Kartia", "Return to Thifiell.", ""));
    }
    if npc_id == 7358 && c == 4 {
        out.take_or_html(
            988,
            page("Thifiell", "You do not have Kartia's Translation.", ""),
        );
        let mage = is_spellcaster(ctx.class_id);
        out.give(989, 1)
            .give(1060, 100)
            .give(if mage { 2509 } else { 1835 }, if mage { 500 } else { 1000 });
        give_echo_crystals(&mut out);
        // Note: `ActorModel` does not define `isNewbie()`, so `a.isNewbie?.()` is always falsy.
        out.sound(SOUND_FINISH).exit(false);
        return out.with_html(page("Thifiell", "The forgotten truth is restored.", ""));
    }
    let who = if npc_id == 7133 { "Kartia" } else { "Thifiell" };
    ScriptedOutcome::html_only(page(who, "Continue your task.", ""))
}

fn q106_on_kill(ctx: &ScriptedContext, rng: &mut impl FnMut() -> f64) -> ScriptedOutcome {
    if ctx.cond() != 2 || rng() >= 0.2 {
        return ScriptedOutcome::none();
    }
    let has_sc = ctx.has(986);
    let has_cl = ctx.has(987);
    let id = if has_sc { 987 } else { 986 };
    if ctx.has(id) {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.give(id, 1);
    if (has_sc || id == 986) && (has_cl || id == 987) {
        out.set_cond(3).sound(SOUND_MIDDLE);
    } else {
        out.sound(SOUND_ITEMGET);
    }
    out
}

// ---------------------------------------------------------------------------
// Q107: Merciless Punishment
// ---------------------------------------------------------------------------

fn q107_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.race != 3 || ctx.level < 12 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .give(1553, 1)
        .sound(SOUND_ACCEPT);
    out.with_html(page("Hatos", "Ask Parugon about the messenger.", ""))
}

fn q107_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if npc_id == 7568 && ctx.race == 3 && ctx.level >= 12 {
            page(
                "Hatos",
                "Will you punish the traitor?",
                &link(107, "start", "Accept."),
            )
        } else {
            page("Hatos", "Only level 12 orcs may help.", "")
        });
    }
    let c = ctx.cond();
    let mut out = ScriptedOutcome::none();
    if npc_id == 7580 && c == 1 {
        out.set_cond(2).sound(SOUND_MIDDLE);
        return out.with_html(page("Parugon", "Find Baranka's messenger.", ""));
    }
    if npc_id == 7568 && (c == 3 || c == 5) {
        let (letter, old_order, new_order, adena, label) = if c == 3 {
            (1557, 1553, 1554, 100, "Letter to Human")
        } else {
            (1556, 1554, 1555, 200, "Letter to Dark Elf")
        };
        if !ctx.has(letter) {
            return ScriptedOutcome::html_only(page(
                "Hatos",
                &format!("You do not have the {label}."),
                "",
            ));
        }
        out.take_all(letter)
            .take_all(old_order)
            .reward_adena(adena)
            .give(new_order, 1)
            .set_cond(c.saturating_add(1))
            .sound(SOUND_MIDDLE);
        return out.with_html(page("Hatos", "The next target awaits.", ""));
    }
    if npc_id == 7568 && c == 7 {
        out.take_qty_or_html(
            1558,
            -1,
            page("Hatos", "You do not have the Letter to Elf.", ""),
        );
        for z in [1553, 1554, 1555, 1557, 1556, 1558] {
            out.take_all(z);
        }
        out.give(1510, 1).give(1060, 100);
        give_echo_crystals(&mut out);
        // Note: `ActorModel` does not define `isNewbie()`, so `a.isNewbie?.()` is always falsy.
        out.sound(SOUND_FINISH).exit(false);
        return out.with_html(page("Hatos", "You have served the tribe.", ""));
    }
    let who = if npc_id == 7580 { "Parugon" } else { "Hatos" };
    ScriptedOutcome::html_only(page(who, "Continue your task.", ""))
}

fn q107_on_kill(ctx: &ScriptedContext) -> ScriptedOutcome {
    let c = ctx.cond();
    let item = match c {
        2 => 1557,
        4 => 1556,
        6 => 1558,
        _ => return ScriptedOutcome::none(),
    };
    let mut out = ScriptedOutcome::none();
    out.give(item, 1)
        .set_cond(c.saturating_add(1))
        .sound(SOUND_MIDDLE);
    out
}

// ---------------------------------------------------------------------------
// Q108: Jumble Tumble Diamond Fuss
// ---------------------------------------------------------------------------

struct Q108Move {
    take: &'static [i32],
    give: i32,
    next: i32,
    msg: &'static str,
    what: &'static str,
}

fn q108_move(ctx: &ScriptedContext, step: &Q108Move) -> ScriptedOutcome {
    if !step.take.iter().all(|&z| ctx.has(z)) {
        return ScriptedOutcome::html_only(page(
            "Quest",
            &format!("You do not have {}.", step.what),
            "",
        ));
    }
    let mut out = ScriptedOutcome::none();
    for &z in step.take {
        out.take_all(z);
    }
    out.give(step.give, 1)
        .set_cond(step.next)
        .sound(SOUND_MIDDLE);
    out.with_html(page("Quest", step.msg, ""))
}

fn q108_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.race != 4 || ctx.level < 10 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .give(1559, 1)
        .sound(SOUND_ACCEPT);
    out.with_html(page("Gouph", "Take the contract to Reep.", ""))
}

fn q108_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if npc_id == 7523 && ctx.race == 4 && ctx.level >= 10 {
            page(
                "Gouph",
                "Will you recover the diamond?",
                &link(108, "start", "Accept."),
            )
        } else {
            page("Gouph", "Only level 10 dwarves may help.", "")
        });
    }
    match (npc_id, ctx.cond()) {
        (7516, 1) => q108_move(
            ctx,
            &Q108Move {
                take: &[1559],
                give: 1560,
                next: 2,
                msg: "Take the contract to Torocco.",
                what: "Gouph's Contract",
            },
        ),
        (7555, 2) => q108_move(
            ctx,
            &Q108Move {
                take: &[1560],
                give: 1561,
                next: 3,
                msg: "Take the wine to Maron.",
                what: "Reep's Contract",
            },
        ),
        (7529, 3) => q108_move(
            ctx,
            &Q108Move {
                take: &[1561],
                give: 1562,
                next: 4,
                msg: "Take the dice to Brunon.",
                what: "Elven Wine",
            },
        ),
        (7526, 4) => q108_move(
            ctx,
            &Q108Move {
                take: &[1562],
                give: 1563,
                next: 5,
                msg: "Recover Aquamarine and Chrysoberyl.",
                what: "Brunon's Dice",
            },
        ),
        (7526, 6) => q108_move(
            ctx,
            &Q108Move {
                take: &[1563, 1564, 1565],
                give: 1566,
                next: 7,
                msg: "Return the gem box to Gouph.",
                what: "Brunon's Contract, Aquamarine and Chrysoberyl",
            },
        ),
        (7523, 7) => q108_move(
            ctx,
            &Q108Move {
                take: &[1566],
                give: 1567,
                next: 8,
                msg: "Take coal to Brunon.",
                what: "the Gem Box",
            },
        ),
        (7526, 8) => q108_move(
            ctx,
            &Q108Move {
                take: &[1567],
                give: 1568,
                next: 9,
                msg: "Take Brunon's letter to Murdoc.",
                what: "the Coal Piece",
            },
        ),
        (7521, 9) => q108_move(
            ctx,
            &Q108Move {
                take: &[1568],
                give: 1569,
                next: 10,
                msg: "Take the tart to Airy.",
                what: "Brunon's Letter",
            },
        ),
        (7522, 10) => q108_move(
            ctx,
            &Q108Move {
                take: &[1569],
                give: 1570,
                next: 11,
                msg: "Hunt Blade Bats for the diamond.",
                what: "the Berry Tart",
            },
        ),
        (7523, 12) => {
            let mut out = ScriptedOutcome::none();
            out.take_qty_or_html(
                1571,
                -1,
                page("Gouph", "You do not have the Star Diamond.", ""),
            )
            .give(1511, 1)
            .give(1060, 100);
            give_echo_crystals(&mut out);
            // Note: `ActorModel` does not define `isNewbie()`, so `a.isNewbie?.()` is always falsy.
            out.sound(SOUND_FINISH).exit(false);
            out.with_html(page("Gouph", "The diamond is safe.", ""))
        }
        _ => ScriptedOutcome::html_only(page("Quest", "Continue your task.", "")),
    }
}

fn q108_on_kill(
    ctx: &ScriptedContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    let c = ctx.cond();
    let mut out = ScriptedOutcome::none();
    if c == 5 && (npc_id == 323 || npc_id == 324) {
        let chance = if npc_id == 323 { 0.8 } else { 0.6 };
        if rng() >= chance {
            return out;
        }
        if !ctx.has(1564) {
            out.give(1564, 1);
        }
        if !ctx.has(1565) {
            out.give(1565, 1);
        }
        out.set_cond(6).sound(SOUND_MIDDLE);
        return out;
    }
    if c == 11 && npc_id == 480 && rng() < 0.2 {
        out.take_or_none(1570)
            .give(1571, 1)
            .set_cond(12)
            .sound(SOUND_MIDDLE);
    }
    out
}

// ---------------------------------------------------------------------------
// Q151: Cure for Fever Disease
// ---------------------------------------------------------------------------

fn q151_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.level < 15 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .sound(SOUND_ACCEPT);
    out.with_html(page("Elias", "Bring a poison sac.", ""))
}

fn q151_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if npc_id == 7050 && ctx.level >= 15 {
            page("Elias", "Will you find a cure for the fever?", &link(151, "start", "Accept."))
        } else {
            page("Elias", "Come back at level 15.", "")
        });
    }
    let c = ctx.cond();
    let mut out = ScriptedOutcome::none();
    if npc_id == 7032 && c == 2 {
        out.take_or_html(703, page("Yohanes", "You do not have the Poison Sac.", ""))
            .give(704, 1)
            .set_cond(3);
        return out.with_html(page("Yohanes", "Take the medicine to Elias.", ""));
    }
    if npc_id == 7050 && c == 3 {
        out.take_or_html(
            704,
            page("Elias", "You do not have the Fever Medicine.", ""),
        )
        .give(102, 1)
        .sound(SOUND_FINISH)
        .exit(false);
        return out.with_html(page("Elias", "Thank you.", ""));
    }
    ScriptedOutcome::html_only(page("Quest", "Continue.", ""))
}

fn q151_on_kill(ctx: &ScriptedContext, rng: &mut impl FnMut() -> f64) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    if ctx.cond() == 1 && rng() < 0.2 {
        out.give(703, 1).set_cond(2).sound(SOUND_MIDDLE);
    }
    out
}

// ---------------------------------------------------------------------------
// Q152: Shards of Golem
// ---------------------------------------------------------------------------

fn q152_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.level < 10 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .give(1008, 1)
        .sound(SOUND_ACCEPT);
    out.with_html(page("Harrys", "Take this receipt to Altran.", ""))
}

fn q152_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if npc_id == 7035 && ctx.level >= 10 {
            page(
                "Harrys",
                "Can you recover the golem shards?",
                &link(152, "start", "Accept."),
            )
        } else {
            page("Harrys", "Return at level 10.", "")
        });
    }
    let c = ctx.cond();
    let mut out = ScriptedOutcome::none();
    if npc_id == 7283 && c == 1 {
        out.take_or_html(
            1008,
            page("Altran", "You do not have Harrys's 1st Receipt.", ""),
        )
        .give(1009, 1)
        .set_cond(2)
        .sound(SOUND_MIDDLE);
        return out.with_html(page("Altran", "Bring five golem shards.", ""));
    }
    if npc_id == 7283 && c == 3 {
        if ctx.count(1010) < 5 {
            return ScriptedOutcome::html_only(page(
                "Altran",
                "You do not have five Golem Shards.",
                "",
            ));
        }
        out.take_all(1010)
            .give(1011, 1)
            .set_cond(4)
            .sound(SOUND_MIDDLE);
        return out.with_html(page("Altran", "Take this tool box to Harrys.", ""));
    }
    if npc_id == 7035 && c == 4 && ctx.has(1011) {
        out.take_or_html(
            1009,
            page("Harrys", "You do not have Harrys's 2nd Receipt.", ""),
        )
        .take(1011)
        .give(23, 1)
        .reward_exp_sp(5000, 0)
        .sound(SOUND_FINISH)
        .exit(false);
        return out.with_html(page("Harrys", "Excellent work.", ""));
    }
    let who = if npc_id == 7283 { "Altran" } else { "Harrys" };
    ScriptedOutcome::html_only(page(who, "Continue your task.", ""))
}

fn q152_on_kill(ctx: &ScriptedContext, rng: &mut impl FnMut() -> f64) -> ScriptedOutcome {
    let cur = ctx.count(1010);
    if ctx.cond() != 2 || rng() >= 0.3 || cur >= 5 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.give(1010, 1);
    if cur.saturating_add(1) >= 5 {
        out.set_cond(3).sound(SOUND_MIDDLE);
    } else {
        out.sound(SOUND_ITEMGET);
    }
    out
}

// ---------------------------------------------------------------------------
// Q153: Deliver Goods
// ---------------------------------------------------------------------------

fn q153_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.level < 2 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started).set_cond(1);
    for z in [1012, 1015, 1014, 1013] {
        out.give(z, 1);
    }
    out.sound(SOUND_ACCEPT);
    out.with_html(page("Arnold", "Deliver the three packages.", ""))
}

fn q153_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if npc_id == 7041 && ctx.level >= 2 {
            page(
                "Arnold",
                "Will you deliver goods?",
                &link(153, "start", "Accept."),
            )
        } else {
            page("Arnold", "Come back at level 2.", "")
        });
    }
    let mut out = ScriptedOutcome::none();
    let mut has_jr = ctx.has(1016);
    let mut has_sr = ctx.has(1017);
    let mut has_rr = ctx.has(1018);
    let mut cond = ctx.cond();

    if npc_id == 7002 && ctx.has(1013) {
        out.take(1013).give(1016, 1);
        has_jr = true;
    }
    if npc_id == 7003 && ctx.has(1014) {
        out.take(1014).give(1017, 1).give(1835, 3);
        has_sr = true;
    }
    if npc_id == 7054 && ctx.has(1015) {
        out.take(1015).give(1018, 1);
        has_rr = true;
    }
    if has_jr && has_sr && has_rr {
        out.set_cond(2).sound(SOUND_MIDDLE);
        cond = 2;
    }
    if npc_id == 7041 && cond == 2 {
        for z in [1012, 1016, 1017, 1018] {
            out.take(z);
        }
        out.give(875, 2)
            .reward_exp_sp(600, 0)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page("Arnold", "Well delivered.", ""));
    }
    out.with_html(page("Quest", "Continue delivering the goods.", ""))
}

// ---------------------------------------------------------------------------
// Q154: Sacrifice to the Sea
// ---------------------------------------------------------------------------

fn q154_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.level < 2 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .sound(SOUND_ACCEPT);
    out.with_html(page("Rockswell", "Bring 10 Fox Fur to Cristel.", ""))
}

fn q154_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if npc_id == 7312 && ctx.level >= 2 {
            page(
                "Rockswell",
                "Will you make a sacrifice?",
                &link(154, "start", "Accept."),
            )
        } else {
            page("Rockswell", "Come back at level 2.", "")
        });
    }
    let c = ctx.cond();
    let mut out = ScriptedOutcome::none();
    if npc_id == 7051 && c == 2 {
        out.take_qty(1032, 10)
            .give(1033, 1)
            .set_cond(3)
            .sound(SOUND_MIDDLE);
        return out.with_html(page("Cristel", "Take the yarn to Rolfe.", ""));
    }
    if npc_id == 7055 && c == 3 {
        out.take(1033).give(1034, 1).set_cond(4).sound(SOUND_MIDDLE);
        return out.with_html(page("Rolfe", "Return the doll to Rockswell.", ""));
    }
    if npc_id == 7312 && c == 4 {
        out.take(1034)
            .give(113, 1)
            .reward_exp_sp(100, 0)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page("Rockswell", "The sacrifice is accepted.", ""));
    }
    ScriptedOutcome::html_only(if c == 1 {
        page("Quest", &format!("Fox Fur: {}/10.", ctx.count(1032)), "")
    } else {
        page("Quest", "Continue the sacrifice.", "")
    })
}

fn q154_on_kill(ctx: &ScriptedContext, rng: &mut impl FnMut() -> f64) -> ScriptedOutcome {
    if ctx.cond() != 1 || rng() >= 0.4 {
        return ScriptedOutcome::none();
    }
    let cur = ctx.count(1032);
    let amt = quest_drop_amount(1, 10, cur);
    if amt <= 0 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.give(1032, amt);
    if cur.saturating_add(amt) >= 10 {
        out.set_cond(2).sound(SOUND_MIDDLE);
    } else {
        out.sound(SOUND_ITEMGET);
    }
    out
}

// ---------------------------------------------------------------------------
// Q155: Find Sir Windawood
// ---------------------------------------------------------------------------

fn q155_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.level < 3 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .give(1019, 1)
        .sound(SOUND_ACCEPT);
    out.with_html(page("Abellos", "Deliver the official letter.", ""))
}

fn q155_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if npc_id == 7042 && ctx.level >= 3 {
            page(
                "Abellos",
                "Find Sir Windawood.",
                &link(155, "start", "Accept."),
            )
        } else {
            page("Abellos", "Come back at level 3.", "")
        });
    }
    if npc_id == 7311 {
        let mut out = ScriptedOutcome::none();
        out.take_or_none(1019)
            .give(734, 1)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page("Sir Windawood", "Thank you for the letter.", ""));
    }
    ScriptedOutcome::html_only(page("Abellos", "Find Sir Windawood.", ""))
}

// ---------------------------------------------------------------------------
// Q156: Millennium Love
// ---------------------------------------------------------------------------

fn q156_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.level < 15 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .give(1022, 1);
    out.with_html(page("Lilith", "Take this letter to Baenedes.", ""))
}

fn q156_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if npc_id == 7368 && ctx.level >= 15 {
            page("Lilith", "Will you deliver my letter?", &link(156, "start", "Accept."))
        } else {
            page("Lilith", "Come back at level 15.", "")
        });
    }
    let c = ctx.cond();
    let mut out = ScriptedOutcome::none();
    if npc_id == 7369 && c == 1 {
        out.take_or_html(
            1022,
            page("Baenedes", "You do not have Lilith's Letter.", ""),
        )
        .give(1023, 1)
        .set_cond(2);
        return out.with_html(page("Baenedes", "Return the diary.", ""));
    }
    if npc_id == 7368 && c == 2 {
        out.take_or_html(1023, page("Lilith", "You do not have Theon's Diary.", ""))
            .give(5250, 1)
            .reward_exp_sp(3000, 0)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page("Lilith", "Our love endures.", ""));
    }
    ScriptedOutcome::html_only(page("Quest", "Continue.", ""))
}

// ---------------------------------------------------------------------------
// Q157: Recover Smuggled Goods
// ---------------------------------------------------------------------------

fn q157_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.level < 5 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .sound(SOUND_ACCEPT);
    out.with_html(page("Wilford", "Recover 20 Adamantite Ore.", ""))
}

fn q157_on_talk(ctx: &ScriptedContext) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if ctx.level >= 5 {
            page(
                "Wilford",
                "Will you recover the goods?",
                &link(157, "start", "Accept."),
            )
        } else {
            page("Wilford", "Come back at level 5.", "")
        });
    }
    let cur = ctx.count(1024);
    if cur >= 20 {
        let mut out = ScriptedOutcome::none();
        out.take_qty(1024, 20)
            .give(20, 1)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page("Wilford", "Here is your Buckler.", ""));
    }
    ScriptedOutcome::html_only(page("Wilford", &format!("Adamantite Ore: {cur}/20."), ""))
}

fn q157_on_kill(ctx: &ScriptedContext, rng: &mut impl FnMut() -> f64) -> ScriptedOutcome {
    if ctx.cond() != 1 || rng() >= 0.4 {
        return ScriptedOutcome::none();
    }
    let cur = ctx.count(1024);
    let amt = quest_drop_amount(1, 20, cur);
    if amt <= 0 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.give(1024, amt);
    if cur.saturating_add(amt) >= 20 {
        out.set_cond(2).sound(SOUND_MIDDLE);
    } else {
        out.sound(SOUND_ITEMGET);
    }
    out
}

// ---------------------------------------------------------------------------
// Q158: Seed of Evil
// ---------------------------------------------------------------------------

fn q158_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.level < 21 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .sound(SOUND_ACCEPT);
    out.with_html(page("Biotin", "Defeat Nerkas.", ""))
}

fn q158_on_talk(ctx: &ScriptedContext) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if ctx.level >= 21 {
            page("Biotin", "Will you destroy the seed of evil?", &link(158, "start", "Accept."))
        } else {
            page("Biotin", "Come back at level 21.", "")
        });
    }
    if !ctx.has(1025) {
        return ScriptedOutcome::html_only(page("Biotin", "The clay tablet is missing.", ""));
    }
    let mut out = ScriptedOutcome::none();
    out.take(1025).give(956, 1).sound(SOUND_FINISH).exit(false);
    out.with_html(page("Biotin", "The seed is destroyed.", ""))
}

fn q158_on_kill(ctx: &ScriptedContext) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    if ctx.cond() == 1 {
        out.give(1025, 1).set_cond(2).sound(SOUND_MIDDLE);
    }
    out
}

// ---------------------------------------------------------------------------
// Q159: Protect the Water Source
// ---------------------------------------------------------------------------

fn q159_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.race != 1 || ctx.level < 12 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .give(1071, 1)
        .sound(SOUND_ACCEPT);
    out.with_html(page("Asterios", "Destroy the plague zombies.", ""))
}

fn q159_on_talk(ctx: &ScriptedContext) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if ctx.race == 1 && ctx.level >= 12 {
            page(
                "Asterios",
                "Will you protect the water?",
                &link(159, "start", "Accept."),
            )
        } else {
            page("Asterios", "Only elves of level 12 or higher.", "")
        });
    }
    let c = ctx.cond();
    let mut out = ScriptedOutcome::none();
    if c == 2 {
        if !ctx.has(1035) || !ctx.has(1071) {
            return ScriptedOutcome::html_only(page(
                "Asterios",
                "You do not have the Plague Dust and the Hyacinth Charm.",
                "",
            ));
        }
        out.take_all(1035)
            .take(1071)
            .give(1072, 1)
            .set_cond(3)
            .sound(SOUND_MIDDLE);
        return out.with_html(page("Asterios", "The source is not clean yet.", ""));
    }
    if c == 4 {
        if ctx.count(1035) < 5 || !ctx.has(1072) {
            return ScriptedOutcome::html_only(page(
                "Asterios",
                "You do not have five Plague Dust and the Hyacinth Charm.",
                "",
            ));
        }
        out.take(1072)
            .take_all(1035)
            .reward_adena(18250)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page("Asterios", "The water is safe.", ""));
    }
    ScriptedOutcome::html_only(page("Asterios", "Continue your task.", ""))
}

fn q159_on_kill(ctx: &ScriptedContext, rng: &mut impl FnMut() -> f64) -> ScriptedOutcome {
    let c = ctx.cond();
    let need = match c {
        1 => 1,
        3 => 5,
        _ => return ScriptedOutcome::none(),
    };
    let cur = ctx.count(1035);
    if rng() >= 0.4 || cur >= need {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.give(1035, 1);
    if cur.saturating_add(1) >= need {
        out.set_cond(c.saturating_add(1)).sound(SOUND_MIDDLE);
    } else {
        out.sound(SOUND_ITEMGET);
    }
    out
}

// ---------------------------------------------------------------------------
// Q160: Nerupa's Request
// ---------------------------------------------------------------------------

fn q160_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.race != 1 || ctx.level < 3 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .give(1026, 1)
        .sound(SOUND_ACCEPT);
    out.with_html(page("Nerupa", "Take the silk to Unoren.", ""))
}

fn q160_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if npc_id == 7370 && ctx.race == 1 && ctx.level >= 3 {
            page("Nerupa", "Will you help?", &link(160, "start", "Accept."))
        } else {
            page("Nerupa", "Elves of level 3 or higher only.", "")
        });
    }
    let c = ctx.cond();
    let step = match (npc_id, c) {
        (7147, 1) => Some((1026, 1027, 2)),
        (7149, 2) => Some((1027, 1028, 3)),
        (7152, 3) => Some((1028, 1029, 4)),
        _ => None,
    };
    let mut out = ScriptedOutcome::none();
    if let Some((take_id, give_id, next_cond)) = step {
        out.take_or_none(take_id)
            .give(give_id, 1)
            .set_cond(next_cond)
            .sound(SOUND_MIDDLE);
        return out.with_html(page("Quest", "Continue the errand.", ""));
    }
    if npc_id == 7370 && c == 4 {
        out.take(1029)
            .give(1060, 5)
            .reward_exp_sp(1000, 0)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page("Nerupa", "Thank you.", ""));
    }
    ScriptedOutcome::html_only(page("Quest", "Continue your errand.", ""))
}

// ---------------------------------------------------------------------------
// Q161: Fruit of the Mothertree
// ---------------------------------------------------------------------------

fn q161_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.race != 1 || ctx.level < 3 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .give(1036, 1)
        .sound(SOUND_ACCEPT);
    out.with_html(page("Andellia", "Take this letter to Thalia.", ""))
}

fn q161_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if npc_id == 7362 && ctx.race == 1 && ctx.level >= 3 {
            page(
                "Andellia",
                "Will you help the Mother Tree?",
                &link(161, "start", "Accept."),
            )
        } else {
            page(
                "Andellia",
                "This task is for Elves of level 3 or higher.",
                "",
            )
        });
    }
    let c = ctx.cond();
    let mut out = ScriptedOutcome::none();
    if npc_id == 7371 && c == 1 {
        out.take_or_none(1036)
            .give(1037, 1)
            .set_cond(2)
            .sound(SOUND_MIDDLE);
        return out.with_html(page("Thalia", "Return the fruit to Andellia.", ""));
    }
    if npc_id == 7362 && c == 2 {
        out.take_or_none(1037)
            .reward_adena(1000)
            .reward_exp_sp(1000, 0)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page("Andellia", "The Mother Tree thanks you.", ""));
    }
    ScriptedOutcome::html_only(page("Quest", "Continue your errand.", ""))
}

// ---------------------------------------------------------------------------
// Q162: Curse of the Underground Fortress
// ---------------------------------------------------------------------------

fn q162_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.race == 2 || ctx.level < 12 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .sound(SOUND_ACCEPT);
    out.with_html(page("Unoren", "Collect bones and elven skulls.", ""))
}

fn q162_on_talk(ctx: &ScriptedContext) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if ctx.race != 2 && ctx.level >= 12 {
            page(
                "Unoren",
                "Will you lift the curse?",
                &link(162, "start", "Accept."),
            )
        } else {
            page("Unoren", "I cannot ask this of you.", "")
        });
    }
    if ctx.cond() != 2 {
        return ScriptedOutcome::html_only(page(
            "Unoren",
            "Bring ten bone fragments and three skulls.",
            "",
        ));
    }
    if ctx.count(1158) < 10 || ctx.count(1159) < 3 {
        return ScriptedOutcome::html_only(page(
            "Unoren",
            "You do not have ten Bone Fragments and three Elf Skulls.",
            "",
        ));
    }
    let mut out = ScriptedOutcome::none();
    out.take_all(1159)
        .take_all(1158)
        .give(625, 1)
        .reward_adena(24000)
        .sound(SOUND_FINISH)
        .exit(false);
    out.with_html(page("Unoren", "The curse is lifted.", ""))
}

fn q162_on_kill(
    ctx: &ScriptedContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    if ctx.cond() != 1 {
        return ScriptedOutcome::none();
    }
    let skull = matches!(npc_id, 33 | 345 | 371);
    let item = if skull { 1159 } else { 1158 };
    let cap = if skull { 3 } else { 10 };
    if ctx.count(item) >= cap {
        return ScriptedOutcome::none();
    }
    let chance = if npc_id == 504 {
        0.3
    } else if npc_id == 463 || npc_id == 464 {
        0.25
    } else {
        0.2
    };
    if rng() >= chance {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.give(item, 1);
    let b_after = ctx.count(1158).saturating_add(i64::from(item == 1158));
    let s_after = ctx.count(1159).saturating_add(i64::from(item == 1159));
    if b_after >= 10 && s_after >= 3 {
        out.set_cond(2).sound(SOUND_MIDDLE);
    } else {
        out.sound(SOUND_ITEMGET);
    }
    out
}

// ---------------------------------------------------------------------------
// Q163: Legacy of the Poet
// ---------------------------------------------------------------------------

fn q163_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.race == 2 || ctx.level < 11 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .sound(SOUND_ACCEPT);
    out.with_html(page("Starden", "Find Rumiel's poems.", ""))
}

fn q163_on_talk(ctx: &ScriptedContext) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if ctx.race != 2 && ctx.level >= 11 {
            page(
                "Starden",
                "Will you search for the poems?",
                &link(163, "start", "Accept."),
            )
        } else {
            page("Starden", "I cannot ask this of you.", "")
        });
    }
    if ctx.cond() != 2 {
        return ScriptedOutcome::html_only(page("Starden", "The poems are still missing.", ""));
    }
    if !ctx.has(1038) || !ctx.has(1039) || !ctx.has(1040) || !ctx.has(1041) {
        return ScriptedOutcome::html_only(page(
            "Starden",
            "You do not have all four of Rumiel's Poems.",
            "",
        ));
    }
    let mut out = ScriptedOutcome::none();
    for id in [1038, 1039, 1040, 1041] {
        out.take_all(id);
    }
    out.reward_adena(13890).sound(SOUND_FINISH).exit(false);
    out.with_html(page("Starden", "Rumiel will not be forgotten.", ""))
}

fn q163_on_kill(ctx: &ScriptedContext, rng: &mut impl FnMut() -> f64) -> ScriptedOutcome {
    if ctx.cond() != 1 {
        return ScriptedOutcome::none();
    }
    const POEMS: [(i32, f64); 4] = [(1038, 0.1), (1039, 0.2), (1040, 0.2), (1041, 0.4)];
    let Some((poem_id, chance)) = POEMS.iter().copied().find(|&(id, _)| !ctx.has(id)) else {
        return ScriptedOutcome::none();
    };
    if rng() >= chance {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.give(poem_id, 1);
    let all = POEMS.iter().all(|&(id, _)| id == poem_id || ctx.has(id));
    if all {
        out.set_cond(2).sound(SOUND_MIDDLE);
    } else {
        out.sound(SOUND_ITEMGET);
    }
    out
}

// ---------------------------------------------------------------------------
// Q164: Blood Fiend
// ---------------------------------------------------------------------------

fn q164_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.race == 2 || ctx.level < 21 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started).set_cond(1);
    out.with_html(page("Creamees", "Defeat Kirunak.", ""))
}

fn q164_on_talk(ctx: &ScriptedContext) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if ctx.race != 2 && ctx.level >= 21 {
            page("Creamees", "Will you defeat Kirunak?", &link(164, "start", "Accept."))
        } else {
            page("Creamees", "Non-Dark Elves of level 21 or higher only.", "")
        });
    }
    if !ctx.has(1044) {
        return ScriptedOutcome::html_only(page("Creamees", "Bring Kirunak's skull.", ""));
    }
    let mut out = ScriptedOutcome::none();
    out.take(1044)
        .reward_adena(42130)
        .sound(SOUND_FINISH)
        .exit(false);
    out.with_html(page("Creamees", "Well done.", ""))
}

fn q164_on_kill(ctx: &ScriptedContext) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    if ctx.cond() == 1 {
        out.give(1044, 1).set_cond(2).sound(SOUND_MIDDLE);
    }
    out
}

// ---------------------------------------------------------------------------
// Q165: Shilen's Hunt
// ---------------------------------------------------------------------------

fn q165_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.race != 2 || ctx.level < 3
    {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .sound(SOUND_ACCEPT);
    out.with_html(page("Nelsya", "Bring 13 Dark Bezoars.", ""))
}

fn q165_on_talk(ctx: &ScriptedContext) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if ctx.race == 2 && ctx.level >= 3 {
            page(
                "Nelsya",
                "Will you hunt for Shilen?",
                &link(165, "start", "Accept."),
            )
        } else {
            page("Nelsya", "Dark Elves of level 3 or higher only.", "")
        });
    }
    let cur = ctx.count(1160);
    if cur >= 13 {
        let mut out = ScriptedOutcome::none();
        out.take_qty(1160, 13)
            .give(1060, 5)
            .reward_exp_sp(1000, 0)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page("Nelsya", "Your hunt is complete.", ""));
    }
    ScriptedOutcome::html_only(page("Nelsya", &format!("Dark Bezoars: {cur}/13."), ""))
}

fn q165_on_kill(
    ctx: &ScriptedContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    if ctx.cond() != 1 {
        return ScriptedOutcome::none();
    }
    let chance = match npc_id {
        456 => 1.0,
        529 | 532 => 1.0 / 3.0,
        536 => 2.0 / 3.0,
        _ => return ScriptedOutcome::none(),
    };
    if rng() >= chance {
        return ScriptedOutcome::none();
    }
    let cur = ctx.count(1160);
    let amt = quest_drop_amount(1, 13, cur);
    if amt <= 0 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.give(1160, amt);
    if cur.saturating_add(amt) >= 13 {
        out.set_cond(2).sound(SOUND_MIDDLE);
    } else {
        out.sound(SOUND_ITEMGET);
    }
    out
}

// ---------------------------------------------------------------------------
// Q166: Mass of Darkness
// ---------------------------------------------------------------------------

fn q166_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.race != 2 || ctx.level < 2
    {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .give(1088, 1)
        .sound(SOUND_ACCEPT);
    out.with_html(page(
        "Undrias",
        "Collect the three ceremonial articles.",
        "",
    ))
}

fn q166_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if npc_id == 7130 && ctx.race == 2 && ctx.level >= 2 {
            page(
                "Undrias",
                "Will you prepare for the Mass?",
                &link(166, "start", "Accept."),
            )
        } else {
            page(
                "Undrias",
                "This task is for Dark Elves of level 2 or higher.",
                "",
            )
        });
    }
    let c = ctx.cond();
    let mut out = ScriptedOutcome::none();
    if npc_id == 7130 && c == 2 {
        for z in [1089, 1090, 1091, 1088] {
            out.take(z);
        }
        out.reward_adena(500)
            .reward_exp_sp(500, 0)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page("Undrias", "The Mass is complete.", ""));
    }
    let item = match npc_id {
        7135 => 1089,
        7139 => 1090,
        7143 => 1091,
        _ => 0,
    };
    if item != 0 && c == 1 && !ctx.has(item) {
        out.give(item, 1);
        let all = [1089, 1090, 1091].iter().all(|&z| z == item || ctx.has(z));
        if all {
            out.set_cond(2).sound(SOUND_MIDDLE);
        } else {
            out.sound(SOUND_ITEMGET);
        }
        return out.with_html(page("Quest", "You receive a ceremonial article.", ""));
    }
    ScriptedOutcome::html_only(page("Quest", "Continue the ceremony.", ""))
}

// ---------------------------------------------------------------------------
// Q167: Dwarven Kinship
// ---------------------------------------------------------------------------

fn q167_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(page("Carlon", &link(167, "start", "Accept."), ""));
    }
    ScriptedOutcome::html_only(match (npc_id, ctx.cond()) {
        (7255, 1) => page(
            "Haprock",
            &link(167, "haprock", "Deliver the letter."),
            "",
        ),
        (7255, 2) => page("Haprock", &link(167, "haprock_finish", "Finish here."), ""),
        (7210, 2) => page(
            "Norman",
            &link(167, "norman_finish", "Deliver to Norman."),
            "",
        ),
        _ => page("Quest", "Continue.", ""),
    })
}

fn q167_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if ctx.is_completed() {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    if event == "start" && !ctx.is_started() {
        if ctx.level < 15 {
            return out;
        }
        out.give(1076, 1)
            .set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page("Carlon", "Take my letter to Haprock.", ""));
    }
    if !ctx.is_started() {
        return out;
    }
    match (event, ctx.cond()) {
        ("haprock", 1) => {
            out.take_or_html(1076, page("Haprock", "You do not have the letter.", ""))
                .give(1106, 1)
                .reward_adena(2000)
                .set_cond(2);
            out.with_html(page("Haprock", "Take this to Norman, or finish here.", ""))
        }
        ("haprock_finish", 2) => {
            out.take_or_html(
                1106,
                page("Quest", "You do not have the letter for Norman.", ""),
            )
            .reward_adena(3000)
            .sound(SOUND_FINISH)
            .exit(false);
            out.with_html(page("Haprock", "Farewell.", ""))
        }
        ("norman_finish", 2) => {
            out.take_or_html(
                1106,
                page("Quest", "You do not have the letter for Norman.", ""),
            )
            .reward_adena(20000)
            .sound(SOUND_FINISH)
            .exit(false);
            out.with_html(page("Norman", "Welcome, kin.", ""))
        }
        _ => out,
    }
}

// ---------------------------------------------------------------------------
// Q168: Deliver Supplies
// ---------------------------------------------------------------------------

fn q168_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.race != 2 || ctx.level < 3 {
            return out;
        }
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .give(1153, 1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page("Jenna", "Deliver this letter to Harant.", ""));
    }
    if !ctx.is_started() {
        return out;
    }
    let c = ctx.cond();
    if event == "harant" && c == 1 {
        out.take_or_none(1153)
            .give(1154, 1)
            .give(1155, 1)
            .give(1156, 1)
            .set_cond(2)
            .sound(SOUND_MIDDLE);
        return out.with_html(page("Harant", "Return the first blade to Jenna.", ""));
    }
    if event == "jenna" && c == 2 {
        out.take_or_none(1154).set_cond(3).sound(SOUND_MIDDLE);
        return out.with_html(page("Jenna", "Deliver the other blades.", ""));
    }
    let blade = match event {
        "roselyn" => 1155,
        "kristin" => 1156,
        _ => 0,
    };
    if blade != 0 && c == 3 && ctx.has(blade) {
        out.take(blade).give(1157, 1);
        if ctx.count(1157).saturating_add(1) == 2 {
            out.set_cond(4).sound(SOUND_MIDDLE);
        } else {
            out.sound(SOUND_ITEMGET);
        }
        return out.with_html(page("Quest", "You receive an Old Bronze Sword.", ""));
    }
    if event == "reward" && c == 4 {
        out.take_qty_or_none(1157, 2)
            .reward_adena(820)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page("Jenna", "Thank you for delivering the supplies.", ""));
    }
    out
}

fn q168_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if npc_id == 7349 && ctx.race == 2 && ctx.level >= 3 {
            page(
                "Jenna",
                "Will you deliver supplies?",
                &link(168, "start", "Accept."),
            )
        } else {
            page("Jenna", "Dark Elves of level 3 or higher only.", "")
        });
    }
    let c = ctx.cond();
    let ev = match npc_id {
        7360 => Some("harant"),
        7355 => Some("roselyn"),
        7357 => Some("kristin"),
        _ => match c {
            2 => Some("jenna"),
            4 => Some("reward"),
            _ => None,
        },
    };
    ScriptedOutcome::html_only(match ev {
        Some(e) => page("Quest", "Continue the delivery.", &link(168, e, "Continue.")),
        None => page("Jenna", "Continue delivering the supplies.", ""),
    })
}

// ---------------------------------------------------------------------------
// Q169: Offspring of Nightmares
// ---------------------------------------------------------------------------

fn q169_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.race != 2 || ctx.level < 15
    {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .sound(SOUND_ACCEPT);
    out.with_html(page("Vlasty", "Bring me a perfect skull.", ""))
}

fn q169_on_talk(ctx: &ScriptedContext) -> ScriptedOutcome {
    if ctx.is_completed() {
        return already_completed();
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(page("Vlasty", &link(169, "start", "Accept."), ""));
    }
    // Inventory remains authoritative if saving the drop's condition failed.
    if ctx.count(1031) < 1 {
        return ScriptedOutcome::html_only(page(
            "Vlasty",
            "The perfect skull is still missing.",
            "",
        ));
    }
    let cracked = ctx.count(1030);
    let adena = 17_000_i64.saturating_add(cracked.saturating_mul(20));
    let mut out = ScriptedOutcome::none();
    out.take_all(1031)
        .take_all(1030)
        .give(31, 1)
        .reward_adena(adena)
        .sound(SOUND_FINISH)
        .exit(false);
    out.with_html(page("Vlasty", "The nightmare is ended.", ""))
}

fn q169_on_kill(ctx: &ScriptedContext, rng: &mut impl FnMut() -> f64) -> ScriptedOutcome {
    if ctx.cond() != 1 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    if rng() < 0.2 {
        out.give(1031, 1).set_cond(2).sound(SOUND_MIDDLE);
    } else if rng() < 0.5 {
        out.give(1030, 1).sound(SOUND_ITEMGET);
    }
    out
}

// ---------------------------------------------------------------------------
// Q170: Dangerous Seduction
// ---------------------------------------------------------------------------

fn q170_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    if event != "start" || ctx.is_started() || ctx.is_completed() || ctx.race != 2 || ctx.level < 21
    {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.set_state(QuestStatus::Started)
        .set_cond(1)
        .sound(SOUND_ACCEPT);
    out.with_html(page("Vellior", "Defeat Merkenis.", ""))
}

fn q170_on_talk(ctx: &ScriptedContext) -> ScriptedOutcome {
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Vellior",
            "Dangerous Seduction: You have already completed this quest.",
            "",
        ));
    }
    if !ctx.is_started() {
        if ctx.race != 2 {
            return ScriptedOutcome::html_only(page(
                "Vellior",
                "Dangerous Seduction: This task is for Dark Elves only.",
                "",
            ));
        }
        if ctx.level < 21 {
            return ScriptedOutcome::html_only(page(
                "Vellior",
                "Dangerous Seduction: Come back after reaching level 21.",
                "",
            ));
        }
        return ScriptedOutcome::html_only(page(
            "Vellior",
            "Dangerous Seduction: Defeat Merkenis and bring me the nightmare crystal.",
            &link(170, "start", "Accept the task."),
        ));
    }
    if !ctx.has(1046) {
        return ScriptedOutcome::html_only(page("Vellior", "Bring the nightmare crystal.", ""));
    }
    let mut out = ScriptedOutcome::none();
    out.take_all(1046)
        .reward_adena(102_680)
        .sound(SOUND_FINISH)
        .exit(false);
    out.with_html(page("Vellior", "You have resisted temptation.", ""))
}

fn q170_on_kill(ctx: &ScriptedContext) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    if ctx.cond() == 1 {
        out.give(1046, 1).set_cond(2).sound(SOUND_MIDDLE);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scripted::{QuestAction, TakeFail};

    fn give_qty(out: &ScriptedOutcome, item_id: i32) -> i64 {
        out.actions
            .iter()
            .filter_map(|a| match a {
                QuestAction::GiveItem {
                    item_id: id,
                    amount,
                } if *id == item_id => Some(*amount),
                _ => None,
            })
            .sum()
    }

    #[test]
    fn q105_reward_grants_potions_and_shots_by_archetype() {
        let mut rng = || 0.0;
        let mut fighter = ScriptedContext {
            status: QuestStatus::Started,
            class_id: 18, // Elven Fighter
            ..Default::default()
        };
        fighter.variables.insert("cond".to_owned(), 4);
        fighter.item_counts.insert(1845, 1);

        let f_out = q105_on_talk(&fighter, &mut rng);
        assert_eq!(give_qty(&f_out, 981), 1);
        assert_eq!(give_qty(&f_out, 1060), 100);
        assert_eq!(give_qty(&f_out, 1835), 1000);
        assert_eq!(give_qty(&f_out, 2509), 0);
        for echo in ECHO_CRYSTALS {
            assert_eq!(give_qty(&f_out, echo), 10);
        }

        let mut mage = fighter.clone();
        mage.class_id = 25; // Elven Mystic
        let m_out = q105_on_talk(&mage, &mut rng);
        assert_eq!(give_qty(&m_out, 754), 1);
        assert_eq!(give_qty(&m_out, 1060), 100);
        assert_eq!(give_qty(&m_out, 2509), 500);
        assert_eq!(give_qty(&m_out, 1835), 0);
        for echo in ECHO_CRYSTALS {
            assert_eq!(give_qty(&m_out, echo), 10);
        }

        // Negative control: cond != 4 does not emit completion rewards.
        let mut early = fighter;
        early.variables.insert("cond".to_owned(), 3);
        let bad = q105_on_talk(&early, &mut rng);
        assert!(bad.actions.is_empty());
        assert_eq!(give_qty(&bad, 1060), 0);

        // Negative control: cond == 4 guards 1845 with AbortHtml before granting rewards.
        let mut missing_torque = early;
        missing_torque.variables.insert("cond".to_owned(), 4);
        missing_torque.item_counts.clear();
        let guarded = q105_on_talk(&missing_torque, &mut rng);
        assert!(matches!(
            guarded.actions.first(),
            Some(QuestAction::TakeItem {
                item_id: 1845,
                on_fail: TakeFail::AbortHtml(_),
                ..
            })
        ));
    }
}
