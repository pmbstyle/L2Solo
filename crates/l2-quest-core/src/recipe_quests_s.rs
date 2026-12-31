//! Pure-safe, zero-dependency state machine for NA/EN Chronicle 4 (protocol 656)
//! S-grade weapon and Tateossian jewelry recipe quests:
//! - `Q619`: *Relics of the Old Empire* (Ghost of Adventurer `8538`, Imperial Tomb)
//! - `Q620`: *Four Goblets* (Nameless Soul `8453`, Ghost of Wigoth `8454`, Four Sepulchers)
//! - `Q621`: *Egg Delivery* (Chef Jeremy `8521` -> Pulin/Naff/Crocus/Kuber/Beorin -> Brewer Valentine `8584`)
//! - `Q622`: *Delivery of Special Liquor* (Chef Jeremy `8521` -> Beorin/Kuber/Crocus/Naff/Pulin -> Warehouse Keeper Lietta `8267`)
//!
//! Every `client_condition` returned matches a valid `progress` row in the NA/EN C4 656 client journal.

use std::collections::BTreeMap;

use crate::declarative::{ActorContext, QuestOutcome, QuestStatus, QuestStepSpec};

const ADENA_ITEM_ID: i32 = 57;
const SOUND_ACCEPT: &str = "ItemSound.quest_accept";
const SOUND_MIDDLE: &str = "ItemSound.quest_middle";
const SOUND_ITEMGET: &str = "ItemSound.quest_itemget";
const SOUND_FINISH: &str = "ItemSound.quest_finish";

// Q619 / Q620 NPCs and items
pub const NPC_GHOST_OF_ADVENTURER: i32 = 8538;
pub const NPC_NAMELESS_SOUL: i32 = 8453;
pub const NPC_GHOST_OF_WIGOTH: i32 = 8454;

pub const ITEM_ENTRANCE_PASS: i32 = 7075;
pub const ITEM_BROKEN_RELIC_PART: i32 = 7254;
pub const ITEM_SEALED_BOX: i32 = 7255;
pub const ITEM_GOBLET_ALECTIA: i32 = 7256;
pub const ITEM_GOBLET_TISHAS: i32 = 7257;
pub const ITEM_GOBLET_MEKARA: i32 = 7258;
pub const ITEM_GOBLET_MORIGUL: i32 = 7259;
pub const ITEM_ANTIQUE_BROOCH: i32 = 7262;

pub const Q619_MIN_LEVEL: i32 = 74;
pub const Q620_MIN_LEVEL: i32 = 74;
pub const RELIC_TURNIN_COST: i64 = 1_000;

/// Ten canonical C4 S-grade weapon 60% recipes shared by Q619 (random) and Q620 (chosen).
pub const S_WEAPON_RECIPES_60: &[(i32, &str)] = &[
    (6881, "Recipe: Forgotten Blade (60%)"),
    (6883, "Recipe: Basalt Battlehammer (60%)"),
    (6885, "Recipe: Imperial Staff (60%)"),
    (6887, "Recipe: Angel Slayer (60%)"),
    (6891, "Recipe: Dragon Hunter Axe (60%)"),
    (6893, "Recipe: Saint Spear (60%)"),
    (6895, "Recipe: Demon Splinter (60%)"),
    (6897, "Recipe: Heavens Divider (60%)"),
    (6899, "Recipe: Arcana Mace (60%)"),
    (7580, "Recipe: Draconic Bow (60%)"),
];

// Q621 / Q622 NPCs and items
pub const NPC_JEREMY: i32 = 8521;
pub const NPC_PULIN: i32 = 8543;
pub const NPC_NAFF: i32 = 8544;
pub const NPC_CROCUS: i32 = 8545;
pub const NPC_KUBER: i32 = 8546;
pub const NPC_BEORIN: i32 = 8547;
pub const NPC_VALENTINE: i32 = 8584;
pub const NPC_LIETTA: i32 = 8267;

pub const ITEM_BOILED_EGGS: i32 = 7195;
pub const ITEM_FEE_OF_BOILED_EGG: i32 = 7196;
pub const ITEM_SPECIAL_DRINK: i32 = 7197;
pub const ITEM_FEE_OF_SPECIAL_DRINK: i32 = 7198;
pub const ITEM_HASTE_POTION: i32 = 734;

pub const ITEM_REC_TATEOSSIAN_EARRING_70: i32 = 6847;
pub const ITEM_REC_TATEOSSIAN_RING_70: i32 = 6849;
pub const ITEM_REC_TATEOSSIAN_NECKLACE_70: i32 = 6851;

pub const Q621_MIN_LEVEL: i32 = 68;
pub const Q622_MIN_LEVEL: i32 = 68;
pub const DELIVERY_COUNT: i64 = 5;
pub const DELIVERY_FALLBACK_ADENA: i64 = 18_800;

/// Canonical quest IDs owned by this module.
pub const IDS: &[i32] = &[619, 620, 621, 622];

/// Static metadata registered in `l2-server`'s `QuestRegistry`.
#[derive(Clone, Copy, Debug)]
pub struct RecipeQuestSMeta {
    pub id: i32,
    pub name: &'static str,
    pub npcs: &'static [i32],
    pub start_npcs: &'static [i32],
    pub kill_npcs: &'static [i32],
    pub quest_items: &'static [i32],
}

/// Q619 Broken Relic Part drop chances (percent; values above 100 grant guaranteed drops plus a fractional roll).
const Q619_DROP_PCT: &[(i32, u32)] = &[
    (1396, 36), (1397, 39), (1398, 48), (1399, 62), (1400, 42), (1401, 48), (1402, 47), (1403, 49),
    (1404, 34), (1405, 36), (1406, 61), (1407, 60), (1408, 70), (1409, 70), (1410, 45), (1411, 46),
    (1412, 52), (1413, 52), (1414, 51), (1415, 51), (1416, 83), (1417, 83), (1418, 43), (1419, 36),
    (1420, 63), (1421, 53), (1422, 68), (1423, 69), (1424, 89), (1425, 69), (1426, 38), (1427, 49),
    (1428, 55), (1429, 65), (1430, 70), (1431, 91), (1432, 156), (1433, 66), (1434, 135),
    (1435, 67), (1436, 67), (1437, 17),
    (1798, 36), (1799, 52), (1800, 31),
    (12955, 138), (12956, 131), (12957, 100), (12958, 138), (12959, 131), (12960, 100),
    (12961, 138), (12962, 131), (12963, 100), (12964, 138), (12965, 131), (12966, 100),
    (12967, 141), (12968, 130), (12969, 98), (12970, 130), (12971, 130), (12972, 96),
    (12973, 129), (12974, 127), (12975, 128), (12976, 64), (12977, 64), (12978, 64), (12979, 64),
    (12980, 53), (12981, 56), (12982, 51), (12983, 60), (12984, 53),
    (13001, 99), (13002, 98), (13003, 101), (13004, 97), (13005, 97), (13006, 101), (13007, 96),
    (13008, 100), (13009, 132), (13010, 101), (13011, 100), (13012, 132), (13013, 101), (13014, 100),
    (13015, 132), (13016, 101), (13017, 100), (13018, 132), (13019, 101),
    (13020, 133), (13021, 134), (13022, 130), (13023, 98), (13024, 130), (13025, 130), (13026, 96),
    (13027, 129), (13028, 127), (13029, 128), (13030, 98),
    (13047, 510), (13048, 510), (13049, 510), (13050, 510), (13051, 510), (13052, 510),
    (13053, 510), (13054, 510),
    (13055, 134), (13056, 138), (13057, 131), (13058, 98), (13059, 132), (13060, 131), (13061, 96),
    (13062, 166), (13063, 125), (13064, 128), (13065, 53),
];

const Q619_KILL_NPCS: &[i32] = &[
    1396, 1397, 1398, 1399, 1400, 1401, 1402, 1403, 1404, 1405, 1406, 1407, 1408, 1409, 1410, 1411,
    1412, 1413, 1414, 1415, 1416, 1417, 1418, 1419, 1420, 1421, 1422, 1423, 1424, 1425, 1426, 1427,
    1428, 1429, 1430, 1431, 1432, 1433, 1434, 1435, 1436, 1437, 1798, 1799, 1800,
    12955, 12956, 12957, 12958, 12959, 12960, 12961, 12962, 12963, 12964, 12965, 12966, 12967,
    12968, 12969, 12970, 12971, 12972, 12973, 12974, 12975, 12976, 12977, 12978, 12979, 12980,
    12981, 12982, 12983, 12984,
    13001, 13002, 13003, 13004, 13005, 13006, 13007, 13008, 13009, 13010, 13011, 13012, 13013,
    13014, 13015, 13016, 13017, 13018, 13019, 13020, 13021, 13022, 13023, 13024, 13025, 13026,
    13027, 13028, 13029, 13030,
    13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054, 13055, 13056, 13057, 13058, 13059,
    13060, 13061, 13062, 13063, 13064, 13065,
];

/// Q620 Sealed Box (`7255`) drop chances (percent) from Sepulcher monsters.
const Q620_BOX_DROP_PCT: &[(i32, u32)] = &[
    (12955, 51), (12956, 44), (12957, 10), (12958, 51), (12959, 44), (12960, 10),
    (12961, 51), (12962, 44), (12963, 10), (12964, 51), (12965, 44), (12966, 10),
    (12967, 54), (12968, 42), (12969, 7), (12970, 42), (12971, 42), (12972, 6),
    (12973, 41), (12974, 39), (12975, 41), (12976, 90), (12977, 90), (12978, 90), (12979, 90),
    (12980, 76), (12981, 78), (12982, 73), (12983, 85), (12984, 75),
    (13001, 8), (13002, 7), (13003, 10), (13004, 6), (13005, 7), (13006, 11), (13007, 6),
    (13008, 17), (13009, 45), (13010, 10), (13011, 17), (13012, 45), (13013, 10), (13014, 17),
    (13015, 45), (13016, 10), (13017, 17), (13018, 45), (13019, 10),
    (13020, 46), (13021, 47), (13022, 42), (13023, 7), (13024, 42), (13025, 42), (13026, 6),
    (13027, 41), (13028, 39), (13029, 41), (13030, 8),
    (13047, 50), (13048, 50), (13049, 50), (13050, 50), (13051, 50), (13052, 50), (13053, 50),
    (13054, 50), (13055, 47), (13056, 51), (13057, 43), (13058, 7), (13059, 44), (13060, 43),
    (13061, 6), (13062, 82), (13063, 36), (13064, 41), (13065, 58),
];

/// Q620 kill hook NPCs: Sepulcher wave mobs plus the four Shadow of Halisha bosses.
const Q620_KILL_NPCS: &[i32] = &[
    10339, 10342, 10346, 10349,
    12955, 12956, 12957, 12958, 12959, 12960, 12961, 12962, 12963, 12964, 12965, 12966, 12967,
    12968, 12969, 12970, 12971, 12972, 12973, 12974, 12975, 12976, 12977, 12978, 12979, 12980,
    12981, 12982, 12983, 12984,
    13001, 13002, 13003, 13004, 13005, 13006, 13007, 13008, 13009, 13010, 13011, 13012, 13013,
    13014, 13015, 13016, 13017, 13018, 13019, 13020, 13021, 13022, 13023, 13024, 13025, 13026,
    13027, 13028, 13029, 13030,
    13047, 13048, 13049, 13050, 13051, 13052, 13053, 13054, 13055, 13056, 13057, 13058, 13059,
    13060, 13061, 13062, 13063, 13064, 13065,
];

const Q619_NPCS: &[i32] = &[NPC_GHOST_OF_ADVENTURER];
const Q619_ITEMS: &[i32] = &[ITEM_BROKEN_RELIC_PART, ITEM_ENTRANCE_PASS];

const Q620_NPCS: &[i32] = &[NPC_NAMELESS_SOUL, NPC_GHOST_OF_WIGOTH];
const Q620_START_NPCS: &[i32] = &[NPC_NAMELESS_SOUL];
const Q620_ITEMS: &[i32] = &[
    ITEM_SEALED_BOX,
    ITEM_GOBLET_ALECTIA,
    ITEM_GOBLET_TISHAS,
    ITEM_GOBLET_MEKARA,
    ITEM_GOBLET_MORIGUL,
    ITEM_ANTIQUE_BROOCH,
];

const Q621_NPCS: &[i32] = &[
    NPC_JEREMY,
    NPC_PULIN,
    NPC_NAFF,
    NPC_CROCUS,
    NPC_KUBER,
    NPC_BEORIN,
    NPC_VALENTINE,
];
const Q621_START_NPCS: &[i32] = &[NPC_JEREMY];
const Q621_ITEMS: &[i32] = &[ITEM_BOILED_EGGS, ITEM_FEE_OF_BOILED_EGG];

const Q622_NPCS: &[i32] = &[
    NPC_JEREMY,
    NPC_BEORIN,
    NPC_KUBER,
    NPC_CROCUS,
    NPC_NAFF,
    NPC_PULIN,
    NPC_LIETTA,
];
const Q622_START_NPCS: &[i32] = &[NPC_JEREMY];
const Q622_ITEMS: &[i32] = &[ITEM_SPECIAL_DRINK, ITEM_FEE_OF_SPECIAL_DRINK];

const Q621_CHAIN: &[(i32, &str)] = &[
    (NPC_PULIN, "Pulin"),
    (NPC_NAFF, "Naff"),
    (NPC_CROCUS, "Crocus"),
    (NPC_KUBER, "Kuber"),
    (NPC_BEORIN, "Beorin"),
];

const Q622_CHAIN: &[(i32, &str)] = &[
    (NPC_BEORIN, "Beorin"),
    (NPC_KUBER, "Kuber"),
    (NPC_CROCUS, "Crocus"),
    (NPC_NAFF, "Naff"),
    (NPC_PULIN, "Pulin"),
];

/// Cumulative per-mille `(upper_exclusive, item_id, qty, display_name)` tables for
/// Q620 Sealed Box (`7255`) openings across its five equal top-level buckets.
type SealedBoxEntry = (u32, i32, i64, &'static str);

const SEALED_BOX_B1_PRIMARY: &[SealedBoxEntry] = &[
    (43, 1884, 42, "Cord"),
    (66, 1895, 36, "Metallic Fiber"),
    (184, 1876, 4, "Mithril Ore"),
    (250, 1881, 6, "Coarse Bone Powder"),
    (287, 5549, 8, "Metallic Thread"),
    (484, 1874, 1, "Oriharukon Ore"),
    (681, 1889, 1, "Compound Braid"),
    (799, 1877, 1, "Adamantite Nugget"),
    (902, 1894, 1, "Crafted Leather"),
    (1000, 4043, 1, "Asofe"),
];

const SEALED_BOX_B1_SECONDARY: &[SealedBoxEntry] = &[
    (335, 1888, 1, "Synthetic Cokes"),
    (556, 4040, 1, "Mold Lubricant"),
    (725, 1890, 1, "Mithril Alloy"),
    (872, 5550, 1, "Durable Metal Plate"),
    (962, 1893, 1, "Oriharukon"),
    (986, 4046, 1, "Maestro Anvil Lock"),
    (1000, 4048, 1, "Maestro Mold"),
];

const SEALED_BOX_B2_PRIMARY: &[SealedBoxEntry] = &[
    (148, 1878, 8, "Braided Hemp"),
    (175, 1882, 24, "Leather"),
    (273, 1879, 4, "Cokes"),
    (322, 1880, 6, "Steel"),
    (357, 1885, 6, "High Grade Suede"),
    (554, 1875, 1, "Stone of Purity"),
    (685, 1883, 1, "Steel Mold"),
    (803, 5220, 1, "Metal Hardener"),
    (901, 4039, 1, "Mold Glue"),
    (1000, 4044, 1, "Thons"),
];

const SEALED_BOX_B2_SECONDARY: &[SealedBoxEntry] = &[
    (350, 1887, 1, "Varnish of Purity"),
    (587, 4042, 1, "Enria"),
    (798, 1886, 1, "Silver Mold"),
    (922, 4041, 1, "Mold Hardener"),
    (966, 1892, 1, "Blacksmith's Frame"),
    (996, 1891, 1, "Artisan's Frame"),
    (1000, 4047, 1, "Craftsman Mold"),
];

const SEALED_BOX_B3_ARMOR_ENCHANTS: &[SealedBoxEntry] = &[
    (223, 730, 1, "Scroll: Enchant Armor (Grade A)"),
    (893, 948, 1, "Scroll: Enchant Armor (Grade B)"),
    (1000, 960, 1, "Scroll: Enchant Armor (Grade S)"),
];

const SEALED_BOX_B3_WEAPON_ENCHANTS: &[SealedBoxEntry] = &[
    (202, 729, 1, "Scroll: Enchant Weapon (Grade A)"),
    (928, 947, 1, "Scroll: Enchant Weapon (Grade B)"),
    (1000, 959, 1, "Scroll: Enchant Weapon (Grade S)"),
];

const SEALED_BOX_B4_ARMOR_JEWEL_PARTS: &[SealedBoxEntry] = &[
    (88, 6698, 1, "Sealed Tateossian Earring Part"),
    (185, 6699, 1, "Sealed Tateossian Ring Gem"),
    (238, 6700, 1, "Sealed Tateossian Necklace Chain"),
    (262, 6701, 1, "Sealed Imperial Crusader Breastplate Part"),
    (292, 6702, 1, "Sealed Imperial Crusader Gaiters Pattern"),
    (356, 6703, 1, "Sealed Imperial Crusader Gauntlets Design"),
    (420, 6704, 1, "Sealed Imperial Crusader Boots Design"),
    (482, 6705, 1, "Sealed Imperial Crusader Shield Part"),
    (554, 6706, 1, "Sealed Imperial Crusader Helmet Pattern"),
    (576, 6707, 1, "Sealed Draconic Leather Armor Part"),
    (640, 6708, 1, "Sealed Draconic Leather Gloves Fabric"),
    (704, 6709, 1, "Sealed Draconic Leather Boots Design"),
    (777, 6710, 1, "Sealed Draconic Leather Helmet Pattern"),
    (799, 6711, 1, "Sealed Major Arcana Robe Part"),
    (863, 6712, 1, "Sealed Major Arcana Gloves Fabric"),
    (927, 6713, 1, "Sealed Major Arcana Boots Design"),
    (1000, 6714, 1, "Sealed Major Arcana Circlet Pattern"),
];

const SEALED_BOX_B4_WEAPON_PARTS: &[SealedBoxEntry] = &[
    (100, 6688, 1, "Forgotten Blade Edge"),
    (198, 6689, 1, "Basalt Battlehammer Head"),
    (298, 6690, 1, "Imperial Staff Head"),
    (398, 6691, 1, "Angel Slayer Blade"),
    (499, 7579, 1, "Draconic Bow Shaft"),
    (601, 6693, 1, "Dragon Hunter Axe Blade"),
    (703, 6694, 1, "Saint Spear Blade"),
    (801, 6695, 1, "Demon Splinter Blade"),
    (902, 6696, 1, "Heavens Divider Edge"),
    (1000, 6697, 1, "Arcana Mace Head"),
];

const METAS: &[RecipeQuestSMeta] = &[
    RecipeQuestSMeta {
        id: 619,
        name: "Relics of the Old Empire",
        npcs: Q619_NPCS,
        start_npcs: Q619_NPCS,
        kill_npcs: Q619_KILL_NPCS,
        quest_items: Q619_ITEMS,
    },
    RecipeQuestSMeta {
        id: 620,
        name: "Four Goblets",
        npcs: Q620_NPCS,
        start_npcs: Q620_START_NPCS,
        kill_npcs: Q620_KILL_NPCS,
        quest_items: Q620_ITEMS,
    },
    RecipeQuestSMeta {
        id: 621,
        name: "Egg Delivery",
        npcs: Q621_NPCS,
        start_npcs: Q621_START_NPCS,
        kill_npcs: &[],
        quest_items: Q621_ITEMS,
    },
    RecipeQuestSMeta {
        id: 622,
        name: "Delivery of Special Liquor",
        npcs: Q622_NPCS,
        start_npcs: Q622_START_NPCS,
        kill_npcs: &[],
        quest_items: Q622_ITEMS,
    },
];

pub fn all_ids() -> &'static [i32] {
    IDS
}

pub fn meta(id: i32) -> Option<&'static RecipeQuestSMeta> {
    METAS.iter().find(|m| m.id == id)
}

/// Maps internal quest step state onto valid NA/EN C4 656 `questname-e.dat` progress IDs.
pub fn client_condition(id: i32, cond: i32) -> Option<i32> {
    match id {
        619 => Some(1),
        620 => Some(if cond >= 2 { 2 } else { 1 }),
        621 | 622 => Some(cond.clamp(1, 6)),
        _ => None,
    }
}

fn cond_of(ctx: &ActorContext) -> i32 {
    ctx.variables
        .get("cond")
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or(0)
}

fn item_count(ctx: &ActorContext, item_id: i32) -> i64 {
    ctx.item_counts.get(&item_id).copied().unwrap_or(0)
}

fn scaled_adena(ctx: &ActorContext, base: i64) -> i64 {
    let rate = if ctx.quest_adena_rate.is_finite() && ctx.quest_adena_rate > 0.0 {
        ctx.quest_adena_rate
    } else {
        1.0
    };
    ((base as f64) * rate).floor().max(0.0) as i64
}

fn rng_int(upper: usize, roll: f64) -> usize {
    if upper <= 1 {
        return 0;
    }
    let clamped = roll.clamp(0.0, 1.0 - f64::EPSILON);
    ((clamped * upper as f64).floor() as usize).min(upper - 1)
}

fn cond_vars(cond: i32) -> BTreeMap<String, String> {
    let mut vars = BTreeMap::new();
    vars.insert("cond".to_owned(), cond.to_string());
    vars
}

fn page(speaker: &str, body: &str, actions: &[String]) -> String {
    if actions.is_empty() {
        format!("<html><body>{speaker}:<br>{body}</body></html>")
    } else {
        format!(
            "<html><body>{speaker}:<br>{body}<br><br>{}</body></html>",
            actions.join("<br>")
        )
    }
}

fn link(quest_id: i32, event: &str, label: &str) -> String {
    format!(r#"<a action="bypass -h quest {quest_id} {event}">{label}</a>"#)
}

fn step(
    status: QuestStatus,
    variables: BTreeMap<String, String>,
    takes: Vec<(i32, i64)>,
    gives: Vec<(i32, i64)>,
) -> QuestStepSpec {
    QuestStepSpec {
        takes,
        gives,
        exp: 0,
        sp: 0,
        status,
        variables,
        beginner_received: None,
    }
}

fn apply_step(
    status: QuestStatus,
    variables: BTreeMap<String, String>,
    takes: Vec<(i32, i64)>,
    gives: Vec<(i32, i64)>,
    sound: Option<&'static str>,
    html: Option<String>,
) -> QuestOutcome {
    QuestOutcome::ApplyStep {
        step: step(status, variables, takes, gives),
        sound,
        html,
        retalk: false,
    }
}

pub fn can_talk(id: i32, ctx: &ActorContext, npc_id: i32) -> bool {
    let started = ctx.status == QuestStatus::Started;
    match id {
        619 => npc_id == NPC_GHOST_OF_ADVENTURER && (started || ctx.level >= Q619_MIN_LEVEL),
        620 => {
            if started {
                Q620_NPCS.contains(&npc_id)
            } else {
                npc_id == NPC_NAMELESS_SOUL && ctx.level >= Q620_MIN_LEVEL
            }
        }
        621 => {
            if started {
                Q621_NPCS.contains(&npc_id)
            } else {
                npc_id == NPC_JEREMY && ctx.level >= Q621_MIN_LEVEL
            }
        }
        622 => {
            if started {
                Q622_NPCS.contains(&npc_id)
            } else {
                npc_id == NPC_JEREMY && ctx.level >= Q622_MIN_LEVEL
            }
        }
        _ => false,
    }
}

pub fn event_permits_npc(id: i32, event: &str, npc_id: i32) -> bool {
    match (id, event) {
        (619, "start" | "reward" | "quit") => npc_id == NPC_GHOST_OF_ADVENTURER,
        (620, "start" | "goblets" | "quit") => npc_id == NPC_NAMELESS_SOUL,
        (620, "open_box") => npc_id == NPC_NAMELESS_SOUL || npc_id == NPC_GHOST_OF_WIGOTH,
        (620, ev) if parse_recipe_event(ev).is_some() => npc_id == NPC_GHOST_OF_WIGOTH,
        (621, "start" | "deliver_fees" | "quit") => npc_id == NPC_JEREMY,
        (621, "deliver") => Q621_CHAIN.iter().any(|&(nid, _)| nid == npc_id),
        (621, "reward") => npc_id == NPC_VALENTINE,
        (622, "start" | "deliver_fees" | "quit") => npc_id == NPC_JEREMY,
        (622, "deliver") => Q622_CHAIN.iter().any(|&(nid, _)| nid == npc_id),
        (622, "reward") => npc_id == NPC_LIETTA,
        _ => false,
    }
}

fn parse_recipe_event(event: &str) -> Option<i32> {
    let raw = event.strip_prefix("recipe_")?;
    let recipe_id = raw.parse::<i32>().ok()?;
    S_WEAPON_RECIPES_60
        .iter()
        .any(|&(id, _)| id == recipe_id)
        .then_some(recipe_id)
}

fn q619_drop_pct(npc_id: i32) -> Option<u32> {
    Q619_DROP_PCT
        .iter()
        .find(|&&(id, _)| id == npc_id)
        .map(|&(_, pct)| pct)
}

fn q620_box_drop_pct(npc_id: i32) -> Option<u32> {
    Q620_BOX_DROP_PCT
        .iter()
        .find(|&&(id, _)| id == npc_id)
        .map(|&(_, pct)| pct)
}

fn goblet_for_halisha(npc_id: i32) -> Option<i32> {
    match npc_id {
        10339 => Some(ITEM_GOBLET_ALECTIA),
        10342 => Some(ITEM_GOBLET_TISHAS),
        10346 => Some(ITEM_GOBLET_MEKARA),
        10349 => Some(ITEM_GOBLET_MORIGUL),
        _ => None,
    }
}

fn has_all_four_goblets(ctx: &ActorContext) -> bool {
    item_count(ctx, ITEM_GOBLET_ALECTIA) >= 1
        && item_count(ctx, ITEM_GOBLET_TISHAS) >= 1
        && item_count(ctx, ITEM_GOBLET_MEKARA) >= 1
        && item_count(ctx, ITEM_GOBLET_MORIGUL) >= 1
}

pub fn on_talk(id: i32, ctx: &ActorContext, npc_id: i32) -> QuestOutcome {
    match id {
        619 => q619_on_talk(ctx, npc_id),
        620 => q620_on_talk(ctx, npc_id),
        621 => delivery_on_talk(621, ctx, npc_id),
        622 => delivery_on_talk(622, ctx, npc_id),
        _ => QuestOutcome::None,
    }
}

pub fn on_event(
    id: i32,
    ctx: &ActorContext,
    npc_id: i32,
    event: &str,
    rng: &mut dyn FnMut() -> f64,
) -> QuestOutcome {
    if !event_permits_npc(id, event, npc_id) {
        return QuestOutcome::None;
    }
    match id {
        619 => q619_on_event(ctx, event, rng),
        620 => q620_on_event(ctx, npc_id, event, rng),
        621 => delivery_on_event(621, ctx, npc_id, event, rng),
        622 => delivery_on_event(622, ctx, npc_id, event, rng),
        _ => QuestOutcome::None,
    }
}

pub fn on_kill(
    id: i32,
    ctx: &ActorContext,
    npc_id: i32,
    rng: &mut dyn FnMut() -> f64,
) -> QuestOutcome {
    if ctx.status != QuestStatus::Started {
        return QuestOutcome::None;
    }
    match id {
        619 => q619_on_kill(ctx, npc_id, rng),
        620 => q620_on_kill(ctx, npc_id, rng),
        _ => QuestOutcome::None,
    }
}

pub fn on_abort(id: i32, ctx: &ActorContext) -> QuestStepSpec {
    let mut takes = Vec::new();
    match id {
        619 => {
            let relics = item_count(ctx, ITEM_BROKEN_RELIC_PART);
            if relics > 0 {
                takes.push((ITEM_BROKEN_RELIC_PART, relics));
            }
        }
        620 => {
            for item_id in [
                ITEM_SEALED_BOX,
                ITEM_GOBLET_ALECTIA,
                ITEM_GOBLET_TISHAS,
                ITEM_GOBLET_MEKARA,
                ITEM_GOBLET_MORIGUL,
            ] {
                let qty = item_count(ctx, item_id);
                if qty > 0 {
                    takes.push((item_id, qty));
                }
            }
        }
        621 => {
            for item_id in [ITEM_BOILED_EGGS, ITEM_FEE_OF_BOILED_EGG] {
                let qty = item_count(ctx, item_id);
                if qty > 0 {
                    takes.push((item_id, qty));
                }
            }
        }
        622 => {
            for item_id in [ITEM_SPECIAL_DRINK, ITEM_FEE_OF_SPECIAL_DRINK] {
                let qty = item_count(ctx, item_id);
                if qty > 0 {
                    takes.push((item_id, qty));
                }
            }
        }
        _ => {}
    }
    step(QuestStatus::Created, BTreeMap::new(), takes, Vec::new())
}

/// Returns the deduplicated catalog of non-quest reward item IDs granted by `id`.
pub fn reward_items(id: i32) -> Vec<i32> {
    let mut items = Vec::new();
    match id {
        619 => {
            items.extend(S_WEAPON_RECIPES_60.iter().map(|&(rid, _)| rid));
        }
        620 => {
            items.push(ADENA_ITEM_ID);
            items.extend(S_WEAPON_RECIPES_60.iter().map(|&(rid, _)| rid));
            for table in [
                SEALED_BOX_B1_PRIMARY,
                SEALED_BOX_B1_SECONDARY,
                SEALED_BOX_B2_PRIMARY,
                SEALED_BOX_B2_SECONDARY,
                SEALED_BOX_B3_ARMOR_ENCHANTS,
                SEALED_BOX_B3_WEAPON_ENCHANTS,
                SEALED_BOX_B4_ARMOR_JEWEL_PARTS,
                SEALED_BOX_B4_WEAPON_PARTS,
            ] {
                items.extend(table.iter().map(|&(_, iid, _, _)| iid));
            }
        }
        621 | 622 => {
            items.extend_from_slice(&[
                ADENA_ITEM_ID,
                ITEM_HASTE_POTION,
                ITEM_REC_TATEOSSIAN_EARRING_70,
                ITEM_REC_TATEOSSIAN_RING_70,
                ITEM_REC_TATEOSSIAN_NECKLACE_70,
            ]);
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
        619 => Some(Q619_MIN_LEVEL),
        620 => Some(Q620_MIN_LEVEL),
        621 => Some(Q621_MIN_LEVEL),
        622 => Some(Q622_MIN_LEVEL),
        _ => None,
    }
}

// =========================================================================
// Q619: Relics of the Old Empire (Ghost of Adventurer, 8538)
// =========================================================================

fn q619_on_talk(ctx: &ActorContext, npc_id: i32) -> QuestOutcome {
    if npc_id != NPC_GHOST_OF_ADVENTURER {
        return QuestOutcome::None;
    }
    if ctx.status != QuestStatus::Started {
        if ctx.level < Q619_MIN_LEVEL {
            return QuestOutcome::HtmlOnly {
                html: page(
                    "Ghost of Adventurer",
                    "Only adventurers of level 74 or higher can face the terrors inside the Imperial Tomb.",
                    &[],
                ),
            };
        }
        return QuestOutcome::HtmlOnly {
            html: page(
                "Ghost of Adventurer",
                "Bring me 1000 Broken Relic Parts from the monsters inside the Imperial Tomb and I will reward you with a random S-grade weapon recipe (60%).",
                &[link(619, "start", "Accept Relics of the Old Empire.")],
            ),
        };
    }
    let relics = item_count(ctx, ITEM_BROKEN_RELIC_PART);
    let mut actions = Vec::new();
    let body = if relics >= RELIC_TURNIN_COST {
        actions.push(link(
            619,
            "reward",
            "Trade 1000 Broken Relic Parts for a random S-grade weapon recipe.",
        ));
        format!(
            "You hold {relics} Broken Relic Parts. Trade 1000 for a random S-grade weapon recipe (60%)?"
        )
    } else {
        format!("Broken Relic Parts collected: {relics}/{RELIC_TURNIN_COST}.")
    };
    actions.push(link(619, "quit", "Quit quest."));
    QuestOutcome::HtmlOnly {
        html: page("Ghost of Adventurer", &body, &actions),
    }
}

fn q619_on_event(
    ctx: &ActorContext,
    event: &str,
    rng: &mut dyn FnMut() -> f64,
) -> QuestOutcome {
    match event {
        "start" if ctx.status != QuestStatus::Started && ctx.level >= Q619_MIN_LEVEL => apply_step(
            QuestStatus::Started,
            cond_vars(1),
            Vec::new(),
            Vec::new(),
            Some(SOUND_ACCEPT),
            Some(page(
                "Ghost of Adventurer",
                "Hunt monsters inside the Imperial Tomb and bring back 1000 Broken Relic Parts.",
                &[],
            )),
        ),
        "reward"
            if ctx.status == QuestStatus::Started
                && item_count(ctx, ITEM_BROKEN_RELIC_PART) >= RELIC_TURNIN_COST =>
        {
            let &(recipe_id, recipe_name) =
                &S_WEAPON_RECIPES_60[rng_int(S_WEAPON_RECIPES_60.len(), rng())];
            apply_step(
                QuestStatus::Started,
                cond_vars(1),
                vec![(ITEM_BROKEN_RELIC_PART, RELIC_TURNIN_COST)],
                vec![(recipe_id, 1)],
                Some(SOUND_ITEMGET),
                Some(page(
                    "Ghost of Adventurer",
                    &format!(
                        "You received {recipe_name}. Bring another 1000 Broken Relic Parts anytime."
                    ),
                    &[link(619, "quit", "Quit quest.")],
                )),
            )
        }
        "quit" if ctx.status == QuestStatus::Started => QuestOutcome::Abort {
            step: on_abort(619, ctx),
            html: Some(page(
                "Ghost of Adventurer",
                "Return whenever you are ready to recover the fallen empire's relics.",
                &[],
            )),
        },
        _ => QuestOutcome::None,
    }
}

fn q619_on_kill(
    ctx: &ActorContext,
    npc_id: i32,
    rng: &mut dyn FnMut() -> f64,
) -> QuestOutcome {
    let Some(pct) = q619_drop_pct(npc_id) else {
        return QuestOutcome::None;
    };
    let guaranteed = (pct / 100) as i64;
    let rem = (pct % 100) as f64 / 100.0;
    let relic_qty = guaranteed + i64::from(rem > 0.0 && rng() < rem);
    let pass_qty = i64::from(rng() < 0.05);
    let mut gives = Vec::new();
    if relic_qty > 0 {
        gives.push((ITEM_BROKEN_RELIC_PART, relic_qty));
    }
    if pass_qty > 0 {
        gives.push((ITEM_ENTRANCE_PASS, pass_qty));
    }
    if gives.is_empty() {
        return QuestOutcome::None;
    }
    apply_step(
        QuestStatus::Started,
        ctx.variables.clone(),
        Vec::new(),
        gives,
        Some(SOUND_ITEMGET),
        None,
    )
}

// =========================================================================
// Q620: Four Goblets (Nameless Soul 8453, Ghost of Wigoth 8454)
// =========================================================================

fn q620_on_talk(ctx: &ActorContext, npc_id: i32) -> QuestOutcome {
    match npc_id {
        NPC_NAMELESS_SOUL => q620_soul_talk(ctx),
        NPC_GHOST_OF_WIGOTH => q620_wigoth_talk(ctx),
        _ => QuestOutcome::None,
    }
}

fn q620_soul_talk(ctx: &ActorContext) -> QuestOutcome {
    if ctx.status != QuestStatus::Started {
        if ctx.level < Q620_MIN_LEVEL {
            return QuestOutcome::HtmlOnly {
                html: page(
                    "Nameless Soul",
                    "Only adventurers of level 74 or higher can endure the Four Sepulchers.",
                    &[],
                ),
            };
        }
        return QuestOutcome::HtmlOnly {
            html: page(
                "Nameless Soul",
                "Slay the four Shadows of Halisha deep within the Four Sepulchers and bring me their four goblets. I will reward you with an Antique Brooch and open Sealed Boxes.",
                &[link(620, "start", "Accept Four Goblets.")],
            ),
        };
    }
    let cond = cond_of(ctx);
    let boxes = item_count(ctx, ITEM_SEALED_BOX);
    let mut actions = Vec::new();
    let body = if cond < 2 && has_all_four_goblets(ctx) {
        actions.push(link(
            620,
            "goblets",
            "Deliver the four goblets for the Antique Brooch.",
        ));
        format!("You carry all four goblets! Hand them over for the Antique Brooch. Sealed Boxes: {boxes}.")
    } else if cond >= 2 {
        format!(
            "Continue purging the evil spirits inside the Four Sepulchers. Sealed Boxes: {boxes}."
        )
    } else {
        format!(
            "Goblets collected: Alectia {}/1, Tishas {}/1, Mekara {}/1, Morigul {}/1. Sealed Boxes: {boxes}.",
            item_count(ctx, ITEM_GOBLET_ALECTIA).min(1),
            item_count(ctx, ITEM_GOBLET_TISHAS).min(1),
            item_count(ctx, ITEM_GOBLET_MEKARA).min(1),
            item_count(ctx, ITEM_GOBLET_MORIGUL).min(1),
        )
    };
    if boxes >= 1 {
        actions.push(link(620, "open_box", "Open a Sealed Box."));
    }
    actions.push(link(620, "quit", "Quit quest."));
    QuestOutcome::HtmlOnly {
        html: page("Nameless Soul", &body, &actions),
    }
}

fn q620_wigoth_talk(ctx: &ActorContext) -> QuestOutcome {
    if ctx.status != QuestStatus::Started {
        return QuestOutcome::None;
    }
    let boxes = item_count(ctx, ITEM_SEALED_BOX);
    let relics = item_count(ctx, ITEM_BROKEN_RELIC_PART);
    let mut actions = Vec::new();
    if boxes >= 1 {
        actions.push(link(620, "open_box", "Open a Sealed Box."));
    }
    if relics >= RELIC_TURNIN_COST {
        for &(recipe_id, recipe_name) in S_WEAPON_RECIPES_60 {
            actions.push(link(
                620,
                &format!("recipe_{recipe_id}"),
                &format!("Trade 1000 Broken Relic Parts: {recipe_name}"),
            ));
        }
    }
    let body = format!(
        "Sealed Boxes: {boxes}. Broken Relic Parts: {relics}/{RELIC_TURNIN_COST}."
    );
    QuestOutcome::HtmlOnly {
        html: page("Ghost of Wigoth", &body, &actions),
    }
}

fn pick_sealed_box_entry(
    table: &[SealedBoxEntry],
    rng: &mut dyn FnMut() -> f64,
) -> (i32, i64, &'static str) {
    let roll = rng_int(1000, rng()) as u32;
    let entry = table
        .iter()
        .find(|&&(upper, _, _, _)| roll < upper)
        .unwrap_or(&table[table.len() - 1]);
    (entry.1, entry.2, entry.3)
}

fn roll_sealed_box_pair(
    rng: &mut dyn FnMut() -> f64,
    first_chance: u32,
    first_table: &[SealedBoxEntry],
    second_chance: u32,
    second_table: &[SealedBoxEntry],
) -> (Vec<(i32, i64)>, Vec<String>) {
    let mut gives = Vec::new();
    let mut labels = Vec::new();
    if (rng_int(1000, rng()) as u32) < first_chance {
        let (iid, qty, name) = pick_sealed_box_entry(first_table, rng);
        gives.push((iid, qty));
        labels.push(format!("{qty} {name}"));
    }
    if (rng_int(1000, rng()) as u32) < second_chance {
        let (iid, qty, name) = pick_sealed_box_entry(second_table, rng);
        gives.push((iid, qty));
        labels.push(format!("{qty} {name}"));
    }
    (gives, labels)
}

fn roll_sealed_box(ctx: &ActorContext, rng: &mut dyn FnMut() -> f64) -> (Vec<(i32, i64)>, String) {
    let bucket = rng_int(5, rng());
    if bucket == 0 {
        let adena = scaled_adena(ctx, 10_000);
        return (
            vec![(ADENA_ITEM_ID, adena)],
            format!("You found {adena} Adena inside the Sealed Box."),
        );
    }
    let (gives, labels) = match bucket {
        1 => roll_sealed_box_pair(rng, 848, SEALED_BOX_B1_PRIMARY, 323, SEALED_BOX_B1_SECONDARY),
        2 => roll_sealed_box_pair(rng, 847, SEALED_BOX_B2_PRIMARY, 251, SEALED_BOX_B2_SECONDARY),
        3 => roll_sealed_box_pair(rng, 31, SEALED_BOX_B3_ARMOR_ENCHANTS, 5, SEALED_BOX_B3_WEAPON_ENCHANTS),
        _ => roll_sealed_box_pair(
            rng,
            329,
            SEALED_BOX_B4_ARMOR_JEWEL_PARTS,
            54,
            SEALED_BOX_B4_WEAPON_PARTS,
        ),
    };
    let msg = match labels.as_slice() {
        [] => "The Sealed Box crumbled into dust.".to_owned(),
        [one] => format!("You found {one} inside the Sealed Box."),
        [first, second] => format!("You found {first} and {second} inside the Sealed Box."),
        _ => format!("You found {} inside the Sealed Box.", labels.join(", ")),
    };
    (gives, msg)
}

fn q620_on_event(
    ctx: &ActorContext,
    npc_id: i32,
    event: &str,
    rng: &mut dyn FnMut() -> f64,
) -> QuestOutcome {
    match event {
        "start"
            if npc_id == NPC_NAMELESS_SOUL
                && ctx.status != QuestStatus::Started
                && ctx.level >= Q620_MIN_LEVEL =>
        {
            apply_step(
                QuestStatus::Started,
                cond_vars(1),
                Vec::new(),
                Vec::new(),
                Some(SOUND_ACCEPT),
                Some(page(
                    "Nameless Soul",
                    "Enter the Four Sepulchers, slay the four Shadows of Halisha, and recover their four goblets.",
                    &[],
                )),
            )
        }
        "goblets"
            if npc_id == NPC_NAMELESS_SOUL
                && ctx.status == QuestStatus::Started
                && cond_of(ctx) < 2
                && has_all_four_goblets(ctx) =>
        {
            apply_step(
                QuestStatus::Started,
                cond_vars(2),
                vec![
                    (ITEM_GOBLET_ALECTIA, 1),
                    (ITEM_GOBLET_TISHAS, 1),
                    (ITEM_GOBLET_MEKARA, 1),
                    (ITEM_GOBLET_MORIGUL, 1),
                ],
                vec![(ITEM_ANTIQUE_BROOCH, 1)],
                Some(SOUND_MIDDLE),
                Some(page(
                    "Nameless Soul",
                    "You have delivered all four goblets and earned the Antique Brooch. Continue destroying the evil spirits inside the Four Sepulchers.",
                    &[],
                )),
            )
        }
        "open_box"
            if (npc_id == NPC_NAMELESS_SOUL || npc_id == NPC_GHOST_OF_WIGOTH)
                && ctx.status == QuestStatus::Started
                && item_count(ctx, ITEM_SEALED_BOX) >= 1 =>
        {
            let speaker = if npc_id == NPC_GHOST_OF_WIGOTH {
                "Ghost of Wigoth"
            } else {
                "Nameless Soul"
            };
            let (gives, msg) = roll_sealed_box(ctx, rng);
            let sound = if gives.is_empty() {
                None
            } else {
                Some(SOUND_ITEMGET)
            };
            let mut actions = Vec::new();
            if item_count(ctx, ITEM_SEALED_BOX) > 1 {
                actions.push(link(620, "open_box", "Open another Sealed Box."));
            }
            apply_step(
                QuestStatus::Started,
                ctx.variables.clone(),
                vec![(ITEM_SEALED_BOX, 1)],
                gives,
                sound,
                Some(page(speaker, &msg, &actions)),
            )
        }
        ev if npc_id == NPC_GHOST_OF_WIGOTH && ctx.status == QuestStatus::Started => {
            let Some(recipe_id) = parse_recipe_event(ev) else {
                return QuestOutcome::None;
            };
            if item_count(ctx, ITEM_BROKEN_RELIC_PART) < RELIC_TURNIN_COST {
                return QuestOutcome::None;
            }
            let recipe_name = S_WEAPON_RECIPES_60
                .iter()
                .find(|&&(id, _)| id == recipe_id)
                .map(|&(_, name)| name)
                .unwrap_or("S-grade weapon recipe");
            apply_step(
                QuestStatus::Started,
                ctx.variables.clone(),
                vec![(ITEM_BROKEN_RELIC_PART, RELIC_TURNIN_COST)],
                vec![(recipe_id, 1)],
                Some(SOUND_ITEMGET),
                Some(page(
                    "Ghost of Wigoth",
                    &format!("You received {recipe_name}."),
                    &[],
                )),
            )
        }
        "quit" if npc_id == NPC_NAMELESS_SOUL && ctx.status == QuestStatus::Started => {
            QuestOutcome::Abort {
                step: on_abort(620, ctx),
                html: Some(page(
                    "Nameless Soul",
                    "May your spirit find peace until you return to the Four Sepulchers.",
                    &[],
                )),
            }
        }
        _ => QuestOutcome::None,
    }
}

fn q620_on_kill(
    ctx: &ActorContext,
    npc_id: i32,
    rng: &mut dyn FnMut() -> f64,
) -> QuestOutcome {
    if let Some(goblet_id) = goblet_for_halisha(npc_id) {
        if cond_of(ctx) >= 2 || item_count(ctx, goblet_id) > 0 {
            return QuestOutcome::None;
        }
        return apply_step(
            QuestStatus::Started,
            ctx.variables.clone(),
            Vec::new(),
            vec![(goblet_id, 1)],
            Some(SOUND_MIDDLE),
            None,
        );
    }
    let Some(pct) = q620_box_drop_pct(npc_id) else {
        return QuestOutcome::None;
    };
    if rng() >= (pct as f64 / 100.0) {
        return QuestOutcome::None;
    }
    apply_step(
        QuestStatus::Started,
        ctx.variables.clone(),
        Vec::new(),
        vec![(ITEM_SEALED_BOX, 1)],
        Some(SOUND_ITEMGET),
        None,
    )
}

// =========================================================================
// Q621 (Egg Delivery) & Q622 (Delivery of Special Liquor)
// =========================================================================

struct DeliveryConfig {
    min_level: i32,
    cargo_item: i32,
    cargo_name: &'static str,
    fee_item: i32,
    fee_name: &'static str,
    chain: &'static [(i32, &'static str)],
    payout_npc: i32,
    payout_name: &'static str,
    accept_text: &'static str,
    handoff_text: &'static str,
}

fn delivery_cfg(quest_id: i32) -> &'static DeliveryConfig {
    match quest_id {
        621 => &DeliveryConfig {
            min_level: Q621_MIN_LEVEL,
            cargo_item: ITEM_BOILED_EGGS,
            cargo_name: "Boiled Eggs",
            fee_item: ITEM_FEE_OF_BOILED_EGG,
            fee_name: "Fee of Boiled Egg",
            chain: Q621_CHAIN,
            payout_npc: NPC_VALENTINE,
            payout_name: "Brewer Valentine",
            accept_text: "Deliver these 5 Boiled Eggs in order: Pulin, Naff, Crocus, Kuber, and Beorin.",
            handoff_text: "Thank you for collecting the fees! Visit Brewer Valentine in the Town of Goddard to claim your reward.",
        },
        _ => &DeliveryConfig {
            min_level: Q622_MIN_LEVEL,
            cargo_item: ITEM_SPECIAL_DRINK,
            cargo_name: "Special Drink",
            fee_item: ITEM_FEE_OF_SPECIAL_DRINK,
            fee_name: "Fee of Special Drink",
            chain: Q622_CHAIN,
            payout_npc: NPC_LIETTA,
            payout_name: "Warehouse Keeper Lietta",
            accept_text: "Deliver these 5 Special Drinks in order: Beorin, Kuber, Crocus, Naff, and Pulin.",
            handoff_text: "Thank you for collecting the fees! Visit Warehouse Keeper Lietta in the Town of Goddard to claim your reward.",
        },
    }
}

fn delivery_on_talk(quest_id: i32, ctx: &ActorContext, npc_id: i32) -> QuestOutcome {
    let cfg = delivery_cfg(quest_id);
    let cond = cond_of(ctx);

    if ctx.status != QuestStatus::Started {
        if npc_id != NPC_JEREMY {
            return QuestOutcome::None;
        }
        if ctx.level < cfg.min_level {
            return QuestOutcome::HtmlOnly {
                html: page(
                    "Jeremy",
                    "Come back once you have reached level 68.",
                    &[],
                ),
            };
        }
        return QuestOutcome::HtmlOnly {
            html: page(
                "Jeremy",
                cfg.accept_text,
                &[link(quest_id, "start", "Accept the delivery job.")],
            ),
        };
    }

    if npc_id == NPC_JEREMY {
        let fees = item_count(ctx, cfg.fee_item);
        if cond == 6 && fees >= DELIVERY_COUNT {
            return QuestOutcome::HtmlOnly {
                html: page(
                    "Jeremy",
                    &format!("You collected all {DELIVERY_COUNT} {}. Hand them over so I can authorize your payment.", cfg.fee_name),
                    &[link(quest_id, "deliver_fees", "Hand over the fees.")],
                ),
            };
        }
        if cond >= 7 {
            return QuestOutcome::HtmlOnly {
                html: page("Jeremy", cfg.handoff_text, &[]),
            };
        }
        let next_name = cfg
            .chain
            .get((cond.max(1) - 1) as usize)
            .map(|&(_, name)| name)
            .unwrap_or("the next customer");
        return QuestOutcome::HtmlOnly {
            html: page(
                "Jeremy",
                &format!(
                    "Please deliver the next {} to {next_name}. Fees collected: {fees}/{DELIVERY_COUNT}.",
                    cfg.cargo_name
                ),
                &[link(quest_id, "quit", "Quit quest.")],
            ),
        };
    }

    if let Some((idx, &(_, customer_name))) = cfg
        .chain
        .iter()
        .enumerate()
        .find(|&(_, &(nid, _))| nid == npc_id)
    {
        let step_cond = (idx + 1) as i32;
        if cond == step_cond && item_count(ctx, cfg.cargo_item) >= 1 {
            return QuestOutcome::HtmlOnly {
                html: page(
                    customer_name,
                    &format!("Just in time! Do you have my {} from Chef Jeremy?", cfg.cargo_name),
                    &[link(
                        quest_id,
                        "deliver",
                        &format!("Deliver the {}.", cfg.cargo_name),
                    )],
                ),
            };
        }
        return QuestOutcome::HtmlOnly {
            html: page(
                customer_name,
                "I do not expect a delivery from you right now.",
                &[],
            ),
        };
    }

    if npc_id == cfg.payout_npc {
        if cond == 7 {
            return QuestOutcome::HtmlOnly {
                html: page(
                    cfg.payout_name,
                    "Chef Jeremy sent word of your hard work. Ready to collect your payment?",
                    &[link(quest_id, "reward", "Collect my reward.")],
                ),
            };
        }
        return QuestOutcome::HtmlOnly {
            html: page(
                cfg.payout_name,
                "Finish your deliveries and report back to Chef Jeremy first.",
                &[],
            ),
        };
    }

    QuestOutcome::None
}

fn roll_tateossian_reward(
    ctx: &ActorContext,
    rng: &mut dyn FnMut() -> f64,
) -> (Vec<(i32, i64)>, &'static str) {
    let roll = rng_int(100, rng());
    match roll {
        0..=7 => (
            vec![(ITEM_REC_TATEOSSIAN_RING_70, 1)],
            "Recipe: Sealed Tateossian Ring (70%)",
        ),
        8..=15 => (
            vec![(ITEM_REC_TATEOSSIAN_EARRING_70, 1)],
            "Recipe: Sealed Tateossian Earring (70%)",
        ),
        16..=19 => (
            vec![(ITEM_REC_TATEOSSIAN_NECKLACE_70, 1)],
            "Recipe: Sealed Tateossian Necklace (70%)",
        ),
        _ => (
            vec![
                (ADENA_ITEM_ID, scaled_adena(ctx, DELIVERY_FALLBACK_ADENA)),
                (ITEM_HASTE_POTION, 1),
            ],
            "Adena and a Haste Potion",
        ),
    }
}

fn delivery_on_event(
    quest_id: i32,
    ctx: &ActorContext,
    npc_id: i32,
    event: &str,
    rng: &mut dyn FnMut() -> f64,
) -> QuestOutcome {
    let cfg = delivery_cfg(quest_id);
    let cond = cond_of(ctx);

    match event {
        "start"
            if npc_id == NPC_JEREMY
                && ctx.status != QuestStatus::Started
                && ctx.level >= cfg.min_level =>
        {
            apply_step(
                QuestStatus::Started,
                cond_vars(1),
                Vec::new(),
                vec![(cfg.cargo_item, DELIVERY_COUNT)],
                Some(SOUND_ACCEPT),
                Some(page("Jeremy", cfg.accept_text, &[])),
            )
        }
        "deliver" if ctx.status == QuestStatus::Started => {
            let Some((idx, &(_, customer_name))) = cfg
                .chain
                .iter()
                .enumerate()
                .find(|&(_, &(nid, _))| nid == npc_id)
            else {
                return QuestOutcome::None;
            };
            let step_cond = (idx + 1) as i32;
            if cond != step_cond || item_count(ctx, cfg.cargo_item) < 1 {
                return QuestOutcome::None;
            }
            let next_cond = step_cond + 1;
            let body = if let Some(&(_, next_customer)) = cfg.chain.get(idx + 1) {
                format!(
                    "Delicious! Here is my {}. Next, take Chef Jeremy's delivery to {next_customer}.",
                    cfg.fee_name
                )
            } else {
                format!(
                    "Delicious! Here is my {}. You have made every delivery; return to Chef Jeremy.",
                    cfg.fee_name
                )
            };
            apply_step(
                QuestStatus::Started,
                cond_vars(next_cond),
                vec![(cfg.cargo_item, 1)],
                vec![(cfg.fee_item, 1)],
                Some(SOUND_MIDDLE),
                Some(page(customer_name, &body, &[])),
            )
        }
        "deliver_fees"
            if npc_id == NPC_JEREMY
                && ctx.status == QuestStatus::Started
                && cond == 6
                && item_count(ctx, cfg.fee_item) >= DELIVERY_COUNT =>
        {
            apply_step(
                QuestStatus::Started,
                cond_vars(7),
                vec![(cfg.fee_item, DELIVERY_COUNT)],
                Vec::new(),
                Some(SOUND_MIDDLE),
                Some(page("Jeremy", cfg.handoff_text, &[])),
            )
        }
        "reward"
            if npc_id == cfg.payout_npc && ctx.status == QuestStatus::Started && cond == 7 =>
        {
            let (gives, label) = roll_tateossian_reward(ctx, rng);
            apply_step(
                QuestStatus::Created,
                BTreeMap::new(),
                Vec::new(),
                gives,
                Some(SOUND_FINISH),
                Some(page(
                    cfg.payout_name,
                    &format!("Here is your payment: {label}. Come back anytime Jeremy needs a runner."),
                    &[],
                )),
            )
        }
        "quit" if npc_id == NPC_JEREMY && ctx.status == QuestStatus::Started => {
            QuestOutcome::Abort {
                step: on_abort(quest_id, ctx),
                html: Some(page("Jeremy", "Let me know if you want to make deliveries again.", &[])),
            }
        }
        _ => QuestOutcome::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeSet, HashMap};

    fn ctx(status: QuestStatus, level: i32, cond: i32, items: &[(i32, i64)]) -> ActorContext {
        let mut variables = BTreeMap::new();
        if cond > 0 {
            variables.insert("cond".to_owned(), cond.to_string());
        }
        let mut item_counts = HashMap::new();
        for &(id, qty) in items {
            item_counts.insert(id, qty);
        }
        ActorContext {
            status,
            variables,
            level,
            race: 0,
            class_id: 2,
            newbie_flag: 0,
            newbie_shots_received: 0,
            newbie_policy: crate::beginner_reward::NewbiePolicy::Strict,
            quest_adena_rate: 1.0,
            unequipped_item_counts: item_counts.clone(),
            item_counts,
        }
    }

    fn fixed_rng(vals: &'static [f64]) -> impl FnMut() -> f64 {
        let mut idx = 0;
        move || {
            let v = vals.get(idx).copied().unwrap_or(0.0);
            idx += 1;
            v
        }
    }

    #[test]
    fn client_conditions_match_na_c4_656_progress_sets() {
        let q619: BTreeSet<i32> = (0..=10).filter_map(|c| client_condition(619, c)).collect();
        assert_eq!(q619, BTreeSet::from([1]));

        let q620: BTreeSet<i32> = (0..=10).filter_map(|c| client_condition(620, c)).collect();
        assert_eq!(q620, BTreeSet::from([1, 2]));

        for qid in [621, 622] {
            let set: BTreeSet<i32> = (0..=10).filter_map(|c| client_condition(qid, c)).collect();
            assert_eq!(set, BTreeSet::from([1, 2, 3, 4, 5, 6]));
            assert_eq!(client_condition(qid, 7), Some(6));
        }
    }

    #[test]
    fn q619_level_gate_multidrop_random_recipe_and_abort() {
        let low = ctx(QuestStatus::Created, 73, 0, &[]);
        assert!(!can_talk(619, &low, NPC_GHOST_OF_ADVENTURER));
        assert!(matches!(
            on_event(619, &low, NPC_GHOST_OF_ADVENTURER, "start", &mut fixed_rng(&[0.0])),
            QuestOutcome::None
        ));

        let fresh = ctx(QuestStatus::Created, 74, 0, &[]);
        assert!(can_talk(619, &fresh, NPC_GHOST_OF_ADVENTURER));
        assert!(matches!(
            on_event(619, &fresh, NPC_GHOST_OF_ADVENTURER, "start", &mut fixed_rng(&[0.0])),
            QuestOutcome::ApplyStep { ref step, sound: Some(SOUND_ACCEPT), .. }
                if step.status == QuestStatus::Started && step.variables.get("cond").map(String::as_str) == Some("1")
        ));

        // Multi-drop monster: 1432 has 156% (1 guaranteed + 56% extra) and 5% Entrance Pass (7075).
        let started = ctx(QuestStatus::Started, 74, 1, &[]);
        match on_kill(619, &started, 1432, &mut fixed_rng(&[0.20, 0.01])) {
            QuestOutcome::ApplyStep { step, .. } => {
                assert_eq!(step.gives, vec![(ITEM_BROKEN_RELIC_PART, 2), (ITEM_ENTRANCE_PASS, 1)]);
            }
            other => panic!("expected multidrop + pass, got {other:?}"),
        }
        // Archon of Halisha (13047) has 510% (5 guaranteed + 10% extra).
        match on_kill(619, &started, 13047, &mut fixed_rng(&[0.50, 0.90])) {
            QuestOutcome::ApplyStep { step, .. } => {
                assert_eq!(step.gives, vec![(ITEM_BROKEN_RELIC_PART, 5)]);
            }
            other => panic!("expected 5 guaranteed relics, got {other:?}"),
        }
        // Sacrifice mobs (1435: 67%, 1436: 67%, 1437: 17%) drop Broken Relic Parts.
        for (npc_id, pass_rolls, miss_rolls) in [
            (1435, &[0.66, 0.90][..], &[0.67, 0.90][..]),
            (1436, &[0.66, 0.90][..], &[0.67, 0.90][..]),
            (1437, &[0.16, 0.90][..], &[0.17, 0.90][..]),
        ] {
            assert!(meta(619).unwrap().kill_npcs.contains(&npc_id));
            match on_kill(619, &started, npc_id, &mut fixed_rng(pass_rolls)) {
                QuestOutcome::ApplyStep { step, .. } => {
                    assert_eq!(step.gives, vec![(ITEM_BROKEN_RELIC_PART, 1)]);
                }
                other => panic!("expected relic drop from {npc_id}, got {other:?}"),
            }
            assert!(matches!(
                on_kill(619, &started, npc_id, &mut fixed_rng(miss_rolls)),
                QuestOutcome::None
            ));
        }
        // Reject turn-in below 1000.
        let short = ctx(QuestStatus::Started, 74, 1, &[(ITEM_BROKEN_RELIC_PART, 999)]);
        assert!(matches!(
            on_event(619, &short, NPC_GHOST_OF_ADVENTURER, "reward", &mut fixed_rng(&[0.0])),
            QuestOutcome::None
        ));
        // Wrong NPC cannot trigger reward.
        let ready = ctx(
            QuestStatus::Started,
            74,
            1,
            &[(ITEM_BROKEN_RELIC_PART, 1250), (ITEM_ENTRANCE_PASS, 3)],
        );
        assert!(!event_permits_npc(619, "reward", NPC_GHOST_OF_WIGOTH));
        // Every recipe bucket in S_WEAPON_RECIPES_60 is reachable.
        let mut seen = BTreeSet::new();
        for i in 0..S_WEAPON_RECIPES_60.len() {
            let roll = (i as f64 + 0.5) / S_WEAPON_RECIPES_60.len() as f64;
            let mut rng = || roll;
            match on_event(619, &ready, NPC_GHOST_OF_ADVENTURER, "reward", &mut rng) {
                QuestOutcome::ApplyStep { step, .. } => {
                    assert_eq!(step.status, QuestStatus::Started);
                    assert_eq!(step.takes, vec![(ITEM_BROKEN_RELIC_PART, 1_000)]);
                    assert_eq!(step.gives.len(), 1);
                    seen.insert(step.gives[0].0);
                }
                other => panic!("expected recipe reward, got {other:?}"),
            }
        }
        let expected: BTreeSet<i32> = S_WEAPON_RECIPES_60.iter().map(|&(id, _)| id).collect();
        assert_eq!(seen, expected);

        // Abort clears relics while preserving Entrance Passes.
        let abort_step = on_abort(619, &ready);
        assert_eq!(abort_step.status, QuestStatus::Created);
        assert_eq!(abort_step.takes, vec![(ITEM_BROKEN_RELIC_PART, 1250)]);
    }

    #[test]
    fn q620_goblets_brooch_sealed_box_and_chosen_recipe() {
        let low = ctx(QuestStatus::Created, 73, 0, &[]);
        assert!(!can_talk(620, &low, NPC_NAMELESS_SOUL));
        assert!(!can_talk(620, &low, NPC_GHOST_OF_WIGOTH));

        let fresh = ctx(QuestStatus::Created, 74, 0, &[]);
        assert!(can_talk(620, &fresh, NPC_NAMELESS_SOUL));
        assert!(!can_talk(620, &fresh, NPC_GHOST_OF_WIGOTH));
        assert!(matches!(
            on_event(620, &fresh, NPC_NAMELESS_SOUL, "start", &mut fixed_rng(&[0.0])),
            QuestOutcome::ApplyStep { ref step, sound: Some(SOUND_ACCEPT), .. }
                if step.status == QuestStatus::Started && step.variables.get("cond").map(String::as_str) == Some("1")
        ));

        // Shadow of Halisha boss awards goblet once, never duplicates.
        let s1 = ctx(QuestStatus::Started, 74, 1, &[]);
        match on_kill(620, &s1, 10339, &mut fixed_rng(&[0.0])) {
            QuestOutcome::ApplyStep { step, .. } => {
                assert_eq!(step.gives, vec![(ITEM_GOBLET_ALECTIA, 1)]);
            }
            other => panic!("expected goblet Alectia, got {other:?}"),
        }
        let has_alectia = ctx(QuestStatus::Started, 74, 1, &[(ITEM_GOBLET_ALECTIA, 1)]);
        assert!(matches!(
            on_kill(620, &has_alectia, 10339, &mut fixed_rng(&[0.0])),
            QuestOutcome::None
        ));
        // After turning in goblets (cond >= 2, Antique Brooch), Halisha bosses stop dropping goblets.
        let post_turnin = ctx(QuestStatus::Started, 74, 2, &[(ITEM_ANTIQUE_BROOCH, 1)]);
        for boss_id in [10339, 10342, 10346, 10349] {
            assert!(
                matches!(
                    on_kill(620, &post_turnin, boss_id, &mut fixed_rng(&[0.0])),
                    QuestOutcome::None
                ),
                "boss {boss_id} must not drop a goblet at cond=2"
            );
        }

        // Sepulcher mob drops Sealed Box (7255).
        match on_kill(620, &s1, 12976, &mut fixed_rng(&[0.50])) {
            QuestOutcome::ApplyStep { step, .. } => {
                assert_eq!(step.gives, vec![(ITEM_SEALED_BOX, 1)]);
            }
            other => panic!("expected Sealed Box, got {other:?}"),
        }

        // Turning in all 4 goblets at 8453 grants Antique Brooch and sets cond=2.
        let all_goblets = ctx(
            QuestStatus::Started,
            74,
            1,
            &[
                (ITEM_GOBLET_ALECTIA, 1),
                (ITEM_GOBLET_TISHAS, 1),
                (ITEM_GOBLET_MEKARA, 1),
                (ITEM_GOBLET_MORIGUL, 1),
                (ITEM_SEALED_BOX, 2),
                (ITEM_BROKEN_RELIC_PART, 1000),
            ],
        );
        match on_event(620, &all_goblets, NPC_NAMELESS_SOUL, "goblets", &mut fixed_rng(&[0.0])) {
            QuestOutcome::ApplyStep { step, sound, .. } => {
                assert_eq!(sound, Some(SOUND_MIDDLE));
                assert_eq!(step.variables.get("cond").map(String::as_str), Some("2"));
                assert_eq!(step.gives, vec![(ITEM_ANTIQUE_BROOCH, 1)]);
                assert_eq!(step.takes.len(), 4);
            }
            other => panic!("expected Antique Brooch grant, got {other:?}"),
        }

        // Sealed Box opening covers all five buckets: adena, empty, single/double drops,
        // A/B/S enchant scrolls, and armor/jewel/weapon parts.
        let box_ctx = ctx(QuestStatus::Started, 74, 2, &[(ITEM_SEALED_BOX, 1), (ITEM_ANTIQUE_BROOCH, 1), (ITEM_BROKEN_RELIC_PART, 1000)]);
        // Bucket 0: Adena
        assert!(matches!(
            on_event(620, &box_ctx, NPC_GHOST_OF_WIGOTH, "open_box", &mut fixed_rng(&[0.05])),
            QuestOutcome::ApplyStep { ref step, .. } if step.gives == vec![(ADENA_ITEM_ID, 10_000)]
        ));
        // Bucket 1: empty (both rolls miss) and double drop (Cord + Synthetic Cokes)
        assert!(matches!(
            on_event(620, &box_ctx, NPC_NAMELESS_SOUL, "open_box", &mut fixed_rng(&[0.25, 0.90, 0.50])),
            QuestOutcome::ApplyStep { ref step, sound: None, .. } if step.gives.is_empty() && step.takes == vec![(ITEM_SEALED_BOX, 1)]
        ));
        assert!(matches!(
            on_event(620, &box_ctx, NPC_GHOST_OF_WIGOTH, "open_box", &mut fixed_rng(&[0.25, 0.50, 0.01, 0.10, 0.10])),
            QuestOutcome::ApplyStep { ref step, sound: Some(SOUND_ITEMGET), .. }
                if step.gives == vec![(1884, 42), (1888, 1)]
        ));
        // Bucket 2: Braided Hemp (1878) + Stone of Purity (1875) coverage
        assert!(matches!(
            on_event(620, &box_ctx, NPC_GHOST_OF_WIGOTH, "open_box", &mut fixed_rng(&[0.45, 0.50, 0.05, 0.90])),
            QuestOutcome::ApplyStep { ref step, .. } if step.gives == vec![(1878, 8)]
        ));
        assert!(matches!(
            on_event(620, &box_ctx, NPC_GHOST_OF_WIGOTH, "open_box", &mut fixed_rng(&[0.45, 0.50, 0.40, 0.90])),
            QuestOutcome::ApplyStep { ref step, .. } if step.gives == vec![(1875, 1)]
        ));
        // Bucket 3: A/B/S armor & weapon enchant scrolls
        assert!(matches!(
            on_event(620, &box_ctx, NPC_GHOST_OF_WIGOTH, "open_box", &mut fixed_rng(&[0.65, 0.01, 0.10, 0.001, 0.10])),
            QuestOutcome::ApplyStep { ref step, .. } if step.gives == vec![(730, 1), (729, 1)]
        ));
        assert!(matches!(
            on_event(620, &box_ctx, NPC_GHOST_OF_WIGOTH, "open_box", &mut fixed_rng(&[0.65, 0.01, 0.50, 0.001, 0.50])),
            QuestOutcome::ApplyStep { ref step, .. } if step.gives == vec![(948, 1), (947, 1)]
        ));
        assert!(matches!(
            on_event(620, &box_ctx, NPC_GHOST_OF_WIGOTH, "open_box", &mut fixed_rng(&[0.65, 0.01, 0.95, 0.001, 0.95])),
            QuestOutcome::ApplyStep { ref step, .. } if step.gives == vec![(960, 1), (959, 1)]
        ));
        // Bucket 4: armor/jewel part (6698) + weapon part (6688)
        assert!(matches!(
            on_event(620, &box_ctx, NPC_GHOST_OF_WIGOTH, "open_box", &mut fixed_rng(&[0.85, 0.10, 0.05, 0.02, 0.05])),
            QuestOutcome::ApplyStep { ref step, .. } if step.gives == vec![(6698, 1), (6688, 1)]
        ));
        let rewards = reward_items(620);
        for req in [729, 730, 947, 948, 959, 960, 1875, 1878, 1882, 1888, 4048, 5220, 6700, 6714, 7579, 7580] {
            assert!(rewards.contains(&req), "reward_items(620) missing {req}");
        }
        assert_eq!(rewards.len(), 78);

        // Chosen S-grade recipe only allowed at Ghost of Wigoth (8454).
        assert!(!event_permits_npc(620, "recipe_7580", NPC_NAMELESS_SOUL));
        for &(rid, _) in S_WEAPON_RECIPES_60 {
            let ev = format!("recipe_{rid}");
            match on_event(620, &box_ctx, NPC_GHOST_OF_WIGOTH, &ev, &mut fixed_rng(&[0.0])) {
                QuestOutcome::ApplyStep { step, .. } => {
                    assert_eq!(step.takes, vec![(ITEM_BROKEN_RELIC_PART, 1000)]);
                    assert_eq!(step.gives, vec![(rid, 1)]);
                }
                other => panic!("expected chosen recipe {rid}, got {other:?}"),
            }
        }
        assert!(matches!(
            on_event(620, &box_ctx, NPC_GHOST_OF_WIGOTH, "recipe_6889", &mut fixed_rng(&[0.0])),
            QuestOutcome::None
        ));

        // Abort removes goblets & boxes, keeps Antique Brooch and Broken Relic Parts.
        let abort = on_abort(620, &all_goblets);
        assert!(abort.takes.iter().any(|&(id, _)| id == ITEM_SEALED_BOX));
        assert!(!abort.takes.iter().any(|&(id, _)| id == ITEM_BROKEN_RELIC_PART || id == ITEM_ANTIQUE_BROOCH));
    }

    fn verify_delivery_chain(
        qid: i32,
        cargo_item: i32,
        fee_item: i32,
        chain: &[(i32, &str)],
        payout_npc: i32,
    ) {
        let low = ctx(QuestStatus::Created, 67, 0, &[]);
        assert!(!can_talk(qid, &low, NPC_JEREMY));
        let fresh = ctx(QuestStatus::Created, 68, 0, &[]);
        assert!(can_talk(qid, &fresh, NPC_JEREMY));
        assert!(!can_talk(qid, &fresh, chain[0].0));

        // Start grants 5 cargo items and cond = 1.
        match on_event(qid, &fresh, NPC_JEREMY, "start", &mut fixed_rng(&[0.0])) {
            QuestOutcome::ApplyStep { step, sound, .. } => {
                assert_eq!(sound, Some(SOUND_ACCEPT));
                assert_eq!(step.gives, vec![(cargo_item, 5)]);
                assert_eq!(step.variables.get("cond").map(String::as_str), Some("1"));
            }
            other => panic!("Q{qid} start failed: {other:?}"),
        }

        // Wrong customer rejected at cond = 1.
        let c1 = ctx(QuestStatus::Started, 68, 1, &[(cargo_item, 5)]);
        assert!(matches!(
            on_event(qid, &c1, chain[1].0, "deliver", &mut fixed_rng(&[0.0])),
            QuestOutcome::None
        ));

        // Walk full 5-NPC delivery chain.
        let mut eggs = 5i64;
        let mut fees = 0i64;
        for (idx, &(npc_id, _)) in chain.iter().enumerate() {
            let cond = (idx + 1) as i32;
            let state_ctx = ctx(
                QuestStatus::Started,
                68,
                cond,
                &[(cargo_item, eggs), (fee_item, fees)],
            );
            match on_event(qid, &state_ctx, npc_id, "deliver", &mut fixed_rng(&[0.0])) {
                QuestOutcome::ApplyStep { step, sound, .. } => {
                    assert_eq!(sound, Some(SOUND_MIDDLE));
                    assert_eq!(step.takes, vec![(cargo_item, 1)]);
                    assert_eq!(step.gives, vec![(fee_item, 1)]);
                    assert_eq!(
                        step.variables.get("cond").map(String::as_str),
                        Some((cond + 1).to_string().as_str())
                    );
                }
                other => panic!("Q{qid} step {cond} npc {npc_id} failed: {other:?}"),
            }
            eggs -= 1;
            fees += 1;
        }
        assert_eq!((eggs, fees), (0, 5));

        // Turn in 5 fees to Jeremy -> internal cond 7 (client_condition == 6).
        let c6 = ctx(QuestStatus::Started, 68, 6, &[(fee_item, 5)]);
        match on_event(qid, &c6, NPC_JEREMY, "deliver_fees", &mut fixed_rng(&[0.0])) {
            QuestOutcome::ApplyStep { step, .. } => {
                assert_eq!(step.takes, vec![(fee_item, 5)]);
                assert_eq!(step.variables.get("cond").map(String::as_str), Some("7"));
                assert_eq!(client_condition(qid, 7), Some(6));
            }
            other => panic!("Q{qid} deliver_fees failed: {other:?}"),
        }

        // Payout NPC rolls all 4 reward buckets and resets to Created.
        let mut c7 = ctx(QuestStatus::Started, 68, 7, &[]);
        c7.quest_adena_rate = 2.0;
        let expected_rewards = [
            (0.02, vec![(ITEM_REC_TATEOSSIAN_RING_70, 1)]),
            (0.10, vec![(ITEM_REC_TATEOSSIAN_EARRING_70, 1)]),
            (0.18, vec![(ITEM_REC_TATEOSSIAN_NECKLACE_70, 1)]),
            (0.50, vec![(ADENA_ITEM_ID, 37_600), (ITEM_HASTE_POTION, 1)]),
        ];
        for (roll, want_gives) in expected_rewards {
            let mut rng = || roll;
            match on_event(qid, &c7, payout_npc, "reward", &mut rng) {
                QuestOutcome::ApplyStep { step, sound, .. } => {
                    assert_eq!(sound, Some(SOUND_FINISH));
                    assert_eq!(step.status, QuestStatus::Created);
                    assert_eq!(step.gives, want_gives);
                }
                other => panic!("Q{qid} reward roll {roll} failed: {other:?}"),
            }
        }

        // Abort clears both cargo and fee items.
        let mid = ctx(QuestStatus::Started, 68, 3, &[(cargo_item, 3), (fee_item, 2)]);
        let abort = on_abort(qid, &mid);
        assert_eq!(abort.status, QuestStatus::Created);
        assert_eq!(abort.takes, vec![(cargo_item, 3), (fee_item, 2)]);
    }

    #[test]
    fn q621_and_q622_full_delivery_chains_and_reward_rolls() {
        verify_delivery_chain(621, ITEM_BOILED_EGGS, ITEM_FEE_OF_BOILED_EGG, Q621_CHAIN, NPC_VALENTINE);
        verify_delivery_chain(622, ITEM_SPECIAL_DRINK, ITEM_FEE_OF_SPECIAL_DRINK, Q622_CHAIN, NPC_LIETTA);
    }
}
