//! Gatekeeper teleport core (`teleport_to`) and C4 gatekeeper dialogs/bypasses.
//!
//! Mirrors `Actor/Generics/TeleportTo.js`, `World/C4GatekeeperTeleports.js`,
//! `World/C4CrumaTowerTeleports.js`, `World/C4SevenSignsDungeonTeleports.js`,
//! and `World/Generics/NpcBypasses/{GatekeeperTeleport,GatekeeperQuest,CrumaTowerTeleport,SevenSignsDungeonTeleport}.js`.

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_delete_ob, encode_speak, encode_teleport_to_location,
};
use l2_world_data::ADENA_ITEM_ID;

use super::aoi::{broadcast_to_player_and_viewers, refresh_all_aoi};
use super::combat::cancel_player_attack_and_approach;
use super::items::refresh_actor_equipment_and_stats;
use super::npc_dialog::send_npc_html;
use super::summon::{begin_summon_travel, finish_summon_travel};
use super::*;

const NEARBY_TALK_RANGE: f64 = 250.0;
const NOBLESSE_GATE_PASS_ID: u32 = 6651;
const NOBLESSE_DESTINATIONS: &[(u32, &str, i32, i32, i32, i64)] = &[
    (1, "Giran Castle Town", 83_400, 147_943, -3_404, 1),
    (2, "Aden Castle Town", 146_783, 25_808, -2_008, 1),
    (3, "Goddard Castle Town", 147_725, -56_517, -2_780, 1),
    (4, "Antharas' Lair Entrance", 131_116, 114_333, -3_704, 1),
    (5, "Coliseum", 146_440, 46_723, -3_432, 1),
];

fn noblesse_teleport_html() -> String {
    let mut links = String::new();
    for &(id, label, _, _, _, cost) in NOBLESSE_DESTINATIONS {
        links.push_str(&format!(
            r#"<a action="bypass -h gatekeeper-teleport noble-{id}" msg="811;{label}">{label} - {cost} Noblesse Gate Pass</a><br1>"#
        ));
    }
    format!("<html><body>Noblesse Exclusive Teleport:<br>{links}<br></body></html>")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct GatekeeperDestination {
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub price: i64,
}

const DESTINATIONS: &[(u32, i32, i32, i32, i64)] = &[
    (1, -80826, 149775, -3043, 6400),
    (2, -12672, 122776, -3116, 3700),
    (3, 46934, 51467, -2977, 3700),
    (4, 9745, 15606, -4574, 3700),
    (5, -80826, 149775, -3043, 2900),
    (6, 15670, 142983, -2705, 4100),
    (7, -44836, -112524, -235, 6000),
    (8, 115113, -178212, -901, 6000),
    (9, -84318, 244579, -3730, 18000),
    (10, 46934, 51467, -2977, 6400),
    (11, 9745, 15606, -4574, 6400),
    (12, -12672, 122776, -3116, 2900),
    (13, -16730, 209417, -3664, 2400),
    (14, -12672, 122776, -3116, 4300),
    (15, -80826, 149775, -3043, 18000),
    (16, -80826, 149775, -3043, 3000),
    (17, 169008, -208272, -3504, 700),
    (18, -12672, 122776, -3116, 4100),
    (19, 83400, 147943, -3404, 8100),
    (20, 47942, 186764, -3485, 6500),
    (25, 15670, 142983, -2705, 8100),
    (26, 82956, 53162, -1495, 11000),
    (27, 117088, 76931, -2696, 9400),
    (28, 105918, 109759, -3207, 5300),
    (30, 48736, 248463, -6162, 0),
    (32, 85399, 16197, -3679, 0),
    (33, 85399, 16197, -2809, 0),
    (34, 85399, 16197, -2293, 0),
    (35, 85399, 16197, -1776, 0),
    (39, 85348, 16142, -3699, 12000),
    (40, 82956, 53162, -1495, 13000),
    (41, 117088, 76931, -2696, 11000),
    (42, 83400, 147943, -3404, 9400),
    (43, 82956, 53162, -1495, 4900),
    (44, 85348, 16142, -3699, 8200),
    (45, 105918, 109759, -3207, 4100),
    (46, 146783, 25808, -2008, 11000),
    (47, 83400, 147943, -3404, 11000),
    (48, 85348, 16142, -3699, 4400),
    (49, 117088, 76931, -2696, 4900),
    (50, 105918, 109759, -3207, 7300),
    (51, 146783, 25808, -2008, 13000),
    (59, 83400, 147943, -3404, 9200),
    (60, 47942, 186764, -3485, 8500),
    (65, 15670, 142983, -2705, 9800),
    (66, 94021, 179973, -3019, 2400),
    (67, 73350, 221370, -3556, 2400),
    (68, 114481, 193033, -3759, 3500),
    (69, 122881, 110792, -3722, 6400),
    (70, 111409, 219364, -3545, 9200),
    (71, -25472, 77728, -3440, 15500),
    (72, -55385, 78667, -3012, 18600),
    (73, 79296, 209584, -3704, 9800),
    (74, -23165, 13827, -3172, 20400),
    (76, 146440, 46723, -3432, 4100),
    (77, -25472, 77728, -3440, 35000),
    (78, -55385, 78667, -3012, 41000),
    (79, 79296, 209584, -3704, 39000),
    (80, -23165, 13827, -3172, 33000),
    (81, 159455, -12931, -2872, 1400),
    (82, 185319, 20218, -3264, 1400),
    (83, 163341, 91374, -3320, 2400),
    (84, 167285, 37109, -4008, 840),
    (85, 111409, 219364, -3545, 9800),
    (86, 46467, 126885, -3720, 1900),
    (87, 20505, 189036, -3344, 2500),
    (88, -23789, 169683, -3424, 1000),
    (89, -16730, 209417, -3664, 2400),
    (90, -46932, 140883, -2936, 900),
    (91, -70387, 115501, -3472, 1000),
    (92, -45210, 202654, -3592, 1700),
    (93, -8804, -114748, -3088, 410),
    (94, -4190, -80040, -2696, 620),
    (96, 7603, -138871, -920, 720),
    (97, 87252, 85514, -3056, 2700),
    (98, 64328, 26803, -3768, 2700),
    (99, 104426, 33746, -3800, 3700),
    (100, 124904, 61992, -3920, 1400),
    (101, 142065, 81300, -3000, 2100),
    (102, 163341, 91374, -3320, 4000),
    (103, -25472, 77728, -3446, 11900),
    (104, -56064, 78720, -3011, 14500),
    (105, 79296, 209584, -3709, 11500),
    (106, -22480, 13872, -3174, 12800),
    (108, 43799, -47727, -798, 20000),
    (109, 125543, -40953, -3724, 950),
    (110, 146954, -67390, -3660, 420),
    (111, 169178, -116244, -2421, 2300),
    (112, 115358, 132811, -3103, 38000),
    (113, 137480, 79641, -3701, 27000),
    (114, -55385, 78667, -3012, 48000),
    (115, 110399, 84041, -4813, 29000),
    (116, 79296, 209584, -3704, 54000),
    (117, -23165, 13827, -3172, 36000),
    (118, 168882, -18057, -3173, 8500),
    (119, 147928, -55273, -2734, 12000),
    (120, 83400, 147943, -3404, 23000),
    (121, 146783, 25808, -2008, 15000),
    (122, 38320, -48092, -1153, 150),
    (123, 38275, -48065, 896, 150),
    (124, 52112, -53939, -3159, 290),
    (125, 70006, -49902, -3251, 710),
    (126, 74379, 78887, -3397, 25000),
    (127, -25472, 77728, -3440, 28000),
    (128, 115358, 132811, -3103, 38000),
    (129, 137480, 79641, -3701, 31000),
    (130, -55385, 78667, -3012, 32000),
    (131, 43799, -47727, -798, 150),
    (132, 146783, 25808, -2008, 16000),
    (134, 43799, -47727, -798, 25000),
    (135, 147928, -55273, -2734, 16000),
    (136, 47942, 186764, -3485, 6300),
    (418, 139714, -177456, -1536, 290),
    (419, 171946, -173352, 3440, 680),
    (462, 49315, 248452, -5960, 2500),
    (464, -22224, 14168, -3232, 380),
    (465, -61095, 75104, -3383, 1800),
    (466, -21966, 40544, -3192, 480),
    (467, -10612, 75881, -3592, 760),
    (468, 21362, 51122, -3688, 300),
    (469, -10612, 75881, -3592, 740),
    (470, 29294, 74968, -3776, 2500),
    (471, 9340, -112509, -2536, 650),
    (1001, -99678, 237562, -3567, 200),
    (1002, -106696, 214691, -3424, 3000),
    (1003, -113329, 235327, -3653, 0),
    (1004, -107456, 242669, -3493, 2300),
];

const GATEKEEPER_LISTS: &[(u32, &[(u32, &str)])] = &[
    (7427, &[(30, "Teleport into the ruins")]),
    (7429, &[(1003, "Exit the ruins")]),
    (
        8698,
        &[
            (131, "Rune Castle Town Store"),
            (122, "Rune Castle Town Guild"),
        ],
    ),
    (
        8699,
        &[
            (131, "Rune Castle Town Store"),
            (123, "Rune Castle Town Temple"),
        ],
    ),
    (
        7899,
        &[
            (59, "The Town of Giran"),
            (60, "Giran Harbor"),
            (65, "The Town of Dion"),
            (66, "Field of Silence"),
            (67, "Field of Whispers"),
            (68, "Entrance to Alligator Island"),
        ],
    ),
    (
        7006,
        &[
            (15, "The Village of Gludin"),
            (1001, "Obelisk of Victory"),
            (1002, "Western Territory of Talking Island"),
            (462, "Elven Ruins"),
            (1004, "Singing Waterfall"),
        ],
    ),
    (
        7059,
        &[
            (18, "The Town of Gludio"),
            (19, "The Town of Giran"),
            (20, "Giran Harbor"),
            (85, "Heine"),
            (86, "Partisan Hideaway"),
            (87, "Bee Hive"),
        ],
    ),
    (
        7080,
        &[
            (25, "The Town of Dion"),
            (26, "Oren Castle Town"),
            (27, "Hunter's Village"),
            (136, "Giran Harbor"),
            (69, "Dragon Valley"),
            (28, "Hardin's Private Academy"),
            (70, "Heine"),
            (71, "Patriots Necropolis"),
            (72, "Ascetics Necropolis"),
            (73, "Saints Necropolis"),
            (74, "Catacomb of Dark Omens"),
        ],
    ),
    (
        7134,
        &[
            (1, "The Village of Gludin"),
            (14, "The Town of Gludio"),
            (464, "Dark Forest"),
            (465, "Spider Nest"),
            (466, "Swampland"),
            (467, "Neutral Zone"),
        ],
    ),
    (
        7146,
        &[
            (1, "The Village of Gludin"),
            (2, "The Town of Gludio"),
            (468, "Elven Forest"),
            (469, "Neutral Zone"),
            (470, "Elven Fortress"),
        ],
    ),
    (
        7162,
        &[
            (32, "Ground Floor Lobby"),
            (33, "1st Floor Human Wizard Guild"),
            (34, "2nd Floor Elven Wizard Guild"),
            (35, "3rd Floor Dark Wizard Guild"),
        ],
    ),
    (
        7727,
        &[
            (33, "1st Floor Human Wizard Guild"),
            (34, "2nd Floor Elven Wizard Guild"),
            (35, "3rd Floor Dark Wizard Guild"),
            (43, "Oren Castle Town"),
        ],
    ),
    (
        7716,
        &[
            (32, "Ground Floor Lobby"),
            (34, "2nd Floor Elven Wizard Guild"),
            (35, "3rd Floor Dark Wizard Guild"),
        ],
    ),
    (
        7719,
        &[
            (32, "Ground Floor Lobby"),
            (33, "1st Floor Human Wizard Guild"),
            (35, "3rd Floor Dark Wizard Guild"),
        ],
    ),
    (
        7722,
        &[
            (32, "Ground Floor Lobby"),
            (33, "1st Floor Human Wizard Guild"),
            (34, "2nd Floor Elven Wizard Guild"),
        ],
    ),
    (
        7836,
        &[
            (47, "The Town of Giran"),
            (43, "Oren Castle Town"),
            (49, "Hunter's Village"),
            (46, "Aden Castle Town"),
            (25, "The Town of Dion"),
        ],
    ),
    (
        7878,
        &[
            (59, "The Town of Giran"),
            (65, "The Town of Dion"),
            (70, "Heine"),
            (9, "Talking Island Village"),
        ],
    ),
    (
        7177,
        &[
            (47, "The Town of Giran"),
            (48, "Ivory Tower"),
            (49, "Hunter's Village"),
            (50, "Hardin's Private Academy"),
            (51, "Aden Castle Town"),
            (97, "Plains of the Lizardmen"),
            (98, "Sea of Spores"),
        ],
    ),
    (
        7233,
        &[
            (42, "The Town of Giran"),
            (43, "Oren Castle Town"),
            (44, "Ivory Tower"),
            (45, "Hardin's Private Academy"),
            (46, "Aden Castle Town"),
            (99, "Northern Pathway of the Enchanted Valley"),
            (100, "Southern Pathway of the Enchanted Valley"),
            (101, "Entrance to the Forest of Mirrors"),
            (102, "The Front of Anghel Waterfall"),
            (103, "Patriots Necropolis"),
            (104, "Ascetics Necropolis"),
            (105, "Saints Necropolis"),
            (106, "Catacomb of Dark Omens"),
        ],
    ),
    (
        7848,
        &[
            (41, "Hunter's Village"),
            (40, "Oren Castle Town"),
            (134, "Rune Castle Town"),
            (135, "Goddard Castle Town"),
            (39, "Ivory Tower"),
            (76, "Coliseum"),
            (84, "Forsaken Plains"),
            (82, "The Forbidden Gateway"),
            (81, "Blazing Swamp"),
            (83, "The Front of Anghell Waterfall"),
            (77, "Patriots Necropolis"),
            (78, "Ascetics Necropolis"),
            (79, "Saints Necropolis"),
            (80, "Catacomb of Dark Omens"),
        ],
    ),
    (
        8275,
        &[
            (132, "Aden Castle Town"),
            (108, "Rune Castle Town"),
            (109, "Varka Silenos Stronghold"),
            (110, "Ketra Orc Outpost"),
            (111, "Entrance to the Forge of the Gods"),
            (112, "Martyrs Necropolis"),
            (113, "Catacomb of the Witch"),
            (114, "Ascetics Necropolis"),
            (115, "Catacomb of the Forbidden Path"),
            (116, "Saints Necropolis"),
            (117, "Catacomb of Dark Omens"),
            (118, "Disciples Necropolis"),
        ],
    ),
    (
        8320,
        &[
            (119, "Goddard Castle Town"),
            (120, "The Town of Giran"),
            (121, "Aden Castle Town"),
            (122, "Rune Castle Town Guild"),
            (123, "Rune Castle Town Temple"),
            (124, "Entrance to the Forest of the Dead"),
            (125, "Western Entrance to the Swamp of Screams"),
            (126, "Catacomb of the Apostate"),
            (127, "Patriots Necropolis"),
            (128, "Martyrs Necropolis"),
            (129, "Catacomb of the Witch"),
            (130, "Ascetics Necropolis"),
        ],
    ),
    (
        7256,
        &[
            (3, "The Elven Village"),
            (4, "The Dark Elven Village"),
            (5, "The Village of Gludin"),
            (6, "The Town of Dion"),
            (7, "Orc Village"),
            (8, "Dwarven Village"),
            (88, "Windawood Manor"),
            (89, "Southern Pathway to the Wasteland"),
        ],
    ),
    (
        7320,
        &[
            (9, "Talking Island Village"),
            (10, "The Elven Village"),
            (11, "The Dark Elven Village"),
            (12, "The Town of Gludio"),
            (7, "Orc Village"),
            (8, "Dwarven Village"),
            (13, "The Southern Entrance of the Wastelands"),
            (90, "Abandoned Camp"),
            (91, "Fellmere Harvest Grounds"),
            (92, "Langk Lizardman Dwelling"),
        ],
    ),
    (
        7540,
        &[
            (16, "The Village of Gludin"),
            (17, "The Northeast Coast"),
            (418, "Entrance to the Abandoned Coal Mines"),
            (419, "Entrance to the Mithril Mines"),
        ],
    ),
    (
        7576,
        &[
            (16, "The Village of Gludin"),
            (93, "Immortal Plateau, Northern Region"),
            (94, "Immortal Plateau, Southern Region"),
            (96, "Frozen Waterfall"),
            (471, "Entrance to the Cave of Trials"),
        ],
    ),
];

use l2_siege_core::seven_signs::DIAMOND_EXCHANGE_NPCS;

const CRUMA_DESTINATIONS: &[(u32, i32, i32, i32)] = &[
    (21, 17724, 114004, -11672),
    (22, 17192, 114178, -3439),
    (23, 17730, 108301, -9057),
    (24, 17714, 107923, -11850),
    (55, 17719, 115590, -6584),
    (57, 17719, 115590, -6584),
];

const CRUMA_ROUTES: &[(u32, &str, &[(u32, &str)])] = &[
    (7483, "Gatekeeper Mozella", &[(21, "Teleport into the tower")]),
    (7484, "Gatekeeper Ponti", &[(22, "Return to the ground")]),
    (7485, "Gatekeeper Capella", &[(24, "Return to the 1st floor")]),
    (7486, "Gatekeeper Hanna", &[(55, "Go to the 3rd floor")]),
    (7487, "Gatekeeper Penelope", &[(23, "Teleport to the 2nd floor")]),
    (
        12053,
        "Teleport Cube",
        &[(57, "Return to the 3rd floor"), (22, "Go above ground")],
    ),
];

struct ZigguratEndpoint {
    npc_id: u32,
    dungeon_name: &'static str,
    outside: bool,
    loc_x: i32,
    loc_y: i32,
    loc_z: i32,
}

const ZIGGURAT_ENDPOINTS: &[ZigguratEndpoint] = &[
    ZigguratEndpoint { npc_id: 8095, dungeon_name: "Necropolis of Sacrifice", outside: true, loc_x: -41570, loc_y: 209785, loc_z: -5089 },
    ZigguratEndpoint { npc_id: 8103, dungeon_name: "Necropolis of Sacrifice", outside: false, loc_x: -41567, loc_y: 209292, loc_z: -5091 },
    ZigguratEndpoint { npc_id: 8096, dungeon_name: "Necropolis of Pilgrims", outside: true, loc_x: 45251, loc_y: 123890, loc_z: -5415 },
    ZigguratEndpoint { npc_id: 8104, dungeon_name: "Necropolis of Pilgrims", outside: false, loc_x: 45250, loc_y: 124366, loc_z: -5417 },
    ZigguratEndpoint { npc_id: 8097, dungeon_name: "Necropolis of Worshipers", outside: true, loc_x: 111273, loc_y: 174015, loc_z: -5417 },
    ZigguratEndpoint { npc_id: 8105, dungeon_name: "Necropolis of Worshipers", outside: false, loc_x: 110818, loc_y: 174010, loc_z: -5443 },
    ZigguratEndpoint { npc_id: 8098, dungeon_name: "Necropolis of Patriots", outside: true, loc_x: -21726, loc_y: 77385, loc_z: -5177 },
    ZigguratEndpoint { npc_id: 8106, dungeon_name: "Necropolis of Patriots", outside: false, loc_x: -22197, loc_y: 77369, loc_z: -5177 },
    ZigguratEndpoint { npc_id: 8099, dungeon_name: "Necropolis of Ascetics", outside: true, loc_x: -52254, loc_y: 79103, loc_z: -4743 },
    ZigguratEndpoint { npc_id: 8107, dungeon_name: "Necropolis of Ascetics", outside: false, loc_x: -52716, loc_y: 79106, loc_z: -4745 },
    ZigguratEndpoint { npc_id: 8100, dungeon_name: "Necropolis of Martyrs", outside: true, loc_x: 118308, loc_y: 132800, loc_z: -4833 },
    ZigguratEndpoint { npc_id: 8108, dungeon_name: "Necropolis of Martyrs", outside: false, loc_x: 117793, loc_y: 132810, loc_z: -4835 },
    ZigguratEndpoint { npc_id: 8101, dungeon_name: "Necropolis of Saints", outside: true, loc_x: 83000, loc_y: 209213, loc_z: -5443 },
    ZigguratEndpoint { npc_id: 8109, dungeon_name: "Necropolis of Saints", outside: false, loc_x: 82608, loc_y: 209225, loc_z: -5443 },
    ZigguratEndpoint { npc_id: 8102, dungeon_name: "Necropolis of the Disciples", outside: true, loc_x: 172251, loc_y: -17605, loc_z: -4903 },
    ZigguratEndpoint { npc_id: 8110, dungeon_name: "Necropolis of the Disciples", outside: false, loc_x: 171902, loc_y: -17595, loc_z: -4905 },
    ZigguratEndpoint { npc_id: 8114, dungeon_name: "Catacomb of the Heretics", outside: true, loc_x: 43050, loc_y: 143933, loc_z: -5383 },
    ZigguratEndpoint { npc_id: 8120, dungeon_name: "Catacomb of the Heretics", outside: false, loc_x: 42514, loc_y: 143917, loc_z: -5385 },
    ZigguratEndpoint { npc_id: 8115, dungeon_name: "Catacomb of the Branded", outside: true, loc_x: 46217, loc_y: 170290, loc_z: -4983 },
    ZigguratEndpoint { npc_id: 8121, dungeon_name: "Catacomb of the Branded", outside: false, loc_x: 45770, loc_y: 170299, loc_z: -4985 },
    ZigguratEndpoint { npc_id: 8116, dungeon_name: "Catacomb of the Apostate", outside: true, loc_x: 78042, loc_y: 78404, loc_z: -5128 },
    ZigguratEndpoint { npc_id: 8122, dungeon_name: "Catacomb of the Apostate", outside: false, loc_x: 77225, loc_y: 78362, loc_z: -5119 },
    ZigguratEndpoint { npc_id: 8117, dungeon_name: "Catacomb of the Witch", outside: true, loc_x: 140404, loc_y: 79678, loc_z: -5431 },
    ZigguratEndpoint { npc_id: 8123, dungeon_name: "Catacomb of the Witch", outside: false, loc_x: 139965, loc_y: 79678, loc_z: -5433 },
    ZigguratEndpoint { npc_id: 8118, dungeon_name: "Catacomb of Dark Omens", outside: true, loc_x: -19500, loc_y: 13508, loc_z: -4905 },
    ZigguratEndpoint { npc_id: 8124, dungeon_name: "Catacomb of Dark Omens", outside: false, loc_x: -19931, loc_y: 13502, loc_z: -4905 },
    ZigguratEndpoint { npc_id: 8119, dungeon_name: "Catacomb of the Forbidden Path", outside: true, loc_x: 113865, loc_y: 84543, loc_z: -6545 },
    ZigguratEndpoint { npc_id: 8125, dungeon_name: "Catacomb of the Forbidden Path", outside: false, loc_x: 113429, loc_y: 84540, loc_z: -6545 },
];

#[inline]
fn gatekeeper_price(dest_id: u32) -> Option<(i32, i32, i32, i64)> {
    DESTINATIONS
        .iter()
        .find(|&&(id, _, _, _, _)| id == dest_id)
        .map(|&(_, x, y, z, price)| (x, y, z, price))
}

pub(super) fn gatekeeper_destination(npc_id: u32, dest_id: u32) -> Option<GatekeeperDestination> {
    let (_, rows) = GATEKEEPER_LISTS.iter().find(|&&(id, _)| id == npc_id)?;
    if !rows.iter().any(|&(candidate, _)| candidate == dest_id) {
        return None;
    }
    let (loc_x, loc_y, loc_z, price) = gatekeeper_price(dest_id)?;
    Some(GatekeeperDestination {
        loc_x,
        loc_y,
        loc_z,
        price,
    })
}

pub(super) fn gatekeeper_html(npc_id: u32) -> Option<String> {
    let (_, rows) = GATEKEEPER_LISTS.iter().find(|&&(id, _)| id == npc_id)?;
    let mut links = String::new();
    for &(id, label) in *rows {
        let (_, _, _, price) = gatekeeper_price(id)?;
        if price > 0 {
            links.push_str(&format!(
                r#"<a action="bypass -h gatekeeper-teleport {id}" msg="811;{label}">{label} - {price} Adena</a><br1>"#
            ));
        } else {
            links.push_str(&format!(
                r#"<a action="bypass -h gatekeeper-teleport {id}" msg="811;{label}">{label}</a><br1>"#
            ));
        }
    }
    Some(format!(
        "<html><body>Region where teleporting is possible<br>{links}<br></body></html>"
    ))
}

pub(super) fn gatekeeper_menu(npc_id: u32, has_quest: bool, is_noble: bool) -> Option<String> {
    if !GATEKEEPER_LISTS.iter().any(|&(id, _)| id == npc_id) {
        return None;
    }
    let noblesse = if is_noble {
        r#"<a action="bypass -h gatekeeper-teleport noblesse-list">Noblesse Only Teleport</a><br1>"#
    } else {
        ""
    };
    let diamonds = if DIAMOND_EXCHANGE_NPCS.contains(&npc_id) {
        r#"<a action="bypass -h diamond-exchange">Exchange Dimensional Diamonds</a><br1>"#
    } else {
        ""
    };
    let quest = if has_quest {
        r#"<a action="bypass -h gatekeeper-quest">Quest</a><br1>"#
    } else {
        ""
    };
    Some(format!(
        r#"<html><body>How can I help you?<br><br><a action="bypass -h gatekeeper-teleport">Teleport</a><br1>{noblesse}{diamonds}{quest}</body></html>"#
    ))
}

pub(super) fn cruma_tower_html(npc_id: u32) -> Option<String> {
    let (_, name, routes) = CRUMA_ROUTES.iter().find(|&&(id, _, _)| id == npc_id)?;
    let mut links = String::new();
    for &(teleport_id, label) in *routes {
        links.push_str(&format!(
            r#"<a action="bypass -h cruma-tower-teleport {teleport_id}">{label}</a><br>"#
        ));
    }
    Some(format!("<html><body>{name}:<br>{links}</body></html>"))
}

pub(super) fn cruma_tower_destination(npc_id: u32, teleport_id: u32) -> Option<GatekeeperDestination> {
    let (_, _, routes) = CRUMA_ROUTES.iter().find(|&&(id, _, _)| id == npc_id)?;
    if !routes.iter().any(|&(route_id, _)| route_id == teleport_id) {
        return None;
    }
    CRUMA_DESTINATIONS
        .iter()
        .find(|&&(id, _, _, _)| id == teleport_id)
        .map(|&(_, loc_x, loc_y, loc_z)| GatekeeperDestination {
            loc_x,
            loc_y,
            loc_z,
            price: 0,
        })
}

#[inline]
fn is_grand_boss_alive(state: &WorldState, boss_id: u32) -> bool {
    if state.npc_world.suppressed_boss_spawns.contains(&boss_id) {
        return false;
    }
    state
        .npc_world
        .npcs
        .values()
        .any(|n| n.template.self_id == boss_id && !n.dead)
}

#[derive(Clone, Copy)]
struct GrandBossLairEntry {
    boss_id: u32,
    stone_id: u32,
    stone_name: &'static str,
    npc_title: &'static str,
    boss_name: &'static str,
    lair_name: &'static str,
    dest: (i32, i32, i32),
}

fn grand_boss_lair_entry(npc_self_id: u32, raw_dest: &str) -> Option<GrandBossLairEntry> {
    match (npc_self_id, raw_dest) {
        (12_250, "antharas") => Some(GrandBossLairEntry {
            boss_id: l2_world_data::spawn::ANTHARAS_SELF_ID,
            stone_id: 3865,
            stone_name: "Portal Stone",
            npc_title: "Heart of Warding",
            boss_name: "Antharas",
            lair_name: "Antharas' Lair",
            dest: (173_826, 115_333, -7_708),
        }),
        (8_540, "valakas") => Some(GrandBossLairEntry {
            boss_id: l2_world_data::spawn::VALAKAS_SELF_ID,
            stone_id: 7267,
            stone_name: "Floating Stone",
            npc_title: "Watcher of Valakas Klein",
            boss_name: "Valakas",
            lair_name: "Valakas' Lair",
            dest: (212_552, -114_842, -1_632),
        }),
        _ => None,
    }
}

pub(super) fn seven_signs_dungeon_html(npc_id: u32) -> Option<String> {
    if npc_id == 12_250 {
        return Some(
            "<html><body>Heart of Warding:<br>\
             A faint glow pulses from the stone guarding the entrance to Antharas' Lair.<br><br>\
             <a action=\"bypass -h gatekeeper-teleport antharas\">Enter Antharas' Lair</a>\
             </body></html>"
                .to_string(),
        );
    }
    if npc_id == 8_540 {
        return Some(
            "<html><body>Watcher of Valakas Klein:<br>\
             The flames beyond this passage belong to Valakas, the Fire Dragon.<br><br>\
             <a action=\"bypass -h gatekeeper-teleport valakas\">Enter Valakas' Lair</a><br>\
             <a action=\"bypass -h html 8540-quest\">Quest</a>\
             </body></html>"
                .to_string(),
        );
    }
    let ep = ZIGGURAT_ENDPOINTS.iter().find(|e| e.npc_id == npc_id)?;
    let action = if ep.outside {
        "Enter the Forbidden Sanctum"
    } else {
        "Leave the Forbidden Sanctum"
    };
    let dir = if ep.outside { "into" } else { "out of" };
    Some(format!(
        "<html><body>Gatekeeper Ziggurat:<br>\
         Behold, the sphere speaks...<br>\
         This portal leads {dir} {}.<br><br>\
         <a action=\"bypass -h seven-signs-dungeon-teleport\">{action}</a><br>\
         <a action=\"bypass -h html {npc_id}-quest\">Quest</a>\
         </body></html>",
        ep.dungeon_name
    ))
}

/// Checks `NpcIndex.nearbyTalkNpc`: alive player, alive matching NPC within 250 units (2D and Z).
pub(super) fn has_nearby_talk_npc(state: &WorldState, conn_id: u64) -> Option<(u32, u32)> {
    let (player_id, talk) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        let talk = s.active_npc_talk.as_ref()?;
        Some((actor.char_id as u32, talk.clone()))
    })?;
    let psnap = state.hot_world.get_entity(player_id)?;
    if (psnap.flags & FLAG_ALIVE) == 0 {
        return None;
    }
    let npc = state.npc_world.npcs.get(&talk.object_id)?;
    if npc.dead || npc.template.self_id != talk.self_id {
        return None;
    }
    let nsnap = state.hot_world.get_entity(talk.object_id)?;
    let dx = f64::from(psnap.x) - f64::from(nsnap.x);
    let dy = f64::from(psnap.y) - f64::from(nsnap.y);
    let dz = (f64::from(psnap.z) - f64::from(nsnap.z)).abs();
    if dx * dx + dy * dy <= NEARBY_TALK_RANGE * NEARBY_TALK_RANGE && dz <= NEARBY_TALK_RANGE {
        Some((talk.object_id, talk.self_id))
    } else {
        None
    }
}

/// Returns `true` when `npc_object_id` stands inside Floran Village
/// (the chaotic/PK sanctuary town zone modeled in `C4Spec/PvpParty.lean`).
#[inline]
pub(super) fn is_floran_sanctuary_npc(
    world_data: &LoadedWorldData,
    state: &WorldState,
    npc_object_id: u32,
) -> bool {
    if npc_object_id == 0 {
        return false;
    }
    let Some(snap) = state.hot_world.get_entity(npc_object_id) else {
        return false;
    };
    world_data
        .zones
        .town_zone_at(f64::from(snap.x), f64::from(snap.y), Some(snap.z.round() as i32))
        .is_some_and(|z| z.name == "Floran Village")
}

/// Refuses regular non-Floran town NPC services (merchant, warehouse, fisherman,
/// multisell) when actor karma > 0 under L2Solo's `closesTowns` policy, exempting
/// Floran Village sanctuary NPCs. Emits Speak + ActionFailed before any transfer.
pub(super) fn refuse_karma_town_service(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    conn_id: u64,
    npc_object_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((char_id, name, karma)) = state.sessions.get(&conn_id).and_then(|s| {
        let actor = s.actor.as_ref()?;
        Some((actor.char_id as i32, actor.name.clone(), actor.karma))
    }) else {
        return false;
    };
    let in_floran = is_floran_sanctuary_npc(world_data, state, npc_object_id);
    let check = l2_c4_rules_core::pvp::check_town_service_karma_access(karma, in_floran);
    if !check.refused {
        return false;
    }
    let speak = encode_speak(
        char_id,
        0,
        &name,
        check
            .text
            .unwrap_or(l2_c4_rules_core::pvp::GATEKEEPER_KARMA_REFUSAL_TEXT),
    );
    let fail = encode_action_failed();
    queue_send(&mut state.sessions, conn_id, &speak, outbound);
    queue_send(&mut state.sessions, conn_id, &fail, outbound);
    true
}

/// Mirrors `TeleporterKarmaRefusal.js`: gatekeepers always refuse karma > 0
/// before taking Adena (including teleport and Dimensional Diamond exchange).
fn refuse_karma_teleport(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((char_id, name, karma)) = state.sessions.get(&conn_id).and_then(|s| {
        let actor = s.actor.as_ref()?;
        Some((actor.char_id as i32, actor.name.clone(), actor.karma))
    }) else {
        return false;
    };
    let check = l2_c4_rules_core::pvp::check_gatekeeper_karma_access(karma);
    if !check.refused {
        return false;
    }
    let speak = encode_speak(
        char_id,
        0,
        &name,
        check
            .text
            .unwrap_or(l2_c4_rules_core::pvp::GATEKEEPER_KARMA_REFUSAL_TEXT),
    );
    let fail = encode_action_failed();
    queue_send(&mut state.sessions, conn_id, &speak, outbound);
    queue_send(&mut state.sessions, conn_id, &fail, outbound);
    true
}

/// Teleports `conn_id` to `(loc_x, loc_y, loc_z, head)` mirroring `Actor/Generics/TeleportTo.js`,
/// `UpdatePosition.js`, and `UpdateEnvironment.js`.
///
/// Handles combat/approach cancellation, `TeleportToLocation` (0x28), known-actor/NPC/ground-item
/// reset, active summon relocation (`PetTravel.js` begin/finish), `HotWorldEngine` & `SpatialGrid2D`
/// relocation, durable `WorldStore::record_location`, `UserInfo` refresh, and full destination AOI
/// reload (`CharInfo` / `NpcInfo` / `SpawnItem`).
#[allow(clippy::too_many_arguments)]
pub(super) fn teleport_to(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    loc_x: i32,
    loc_y: i32,
    loc_z: i32,
    head: i32,
    allow_dead: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    teleport_to_with_deps(
        &runtime.world_data,
        &runtime.store,
        state,
        conn_id,
        loc_x,
        loc_y,
        loc_z,
        head,
        allow_dead,
        runtime.opts.aoi_radius,
        runtime.opts.show_monster_level,
        outbound,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn teleport_to_with_deps(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    loc_x: i32,
    loc_y: i32,
    loc_z: i32,
    head: i32,
    allow_dead: bool,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if !coords_within_world_bounds(loc_x, loc_y, loc_z) {
        return false;
    }
    let Some((char_id, is_alive)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        let snap = state.hot_world.get_entity(actor.char_id as u32)?;
        Some((actor.char_id, (snap.flags & FLAG_ALIVE) != 0))
    }) else {
        return false;
    };
    if (!is_alive && !allow_dead) || super::olympiad::is_spectating(state, char_id) {
        return false;
    }

    let entity_id = char_id as u32;
    cancel_player_attack_and_approach(state, conn_id);
    let _ = state.hot_world.stop_movement(entity_id);
    if let Some(snap) = state.hot_world.get_entity(entity_id) {
        let _ = state
            .hot_world
            .set_flags(entity_id, snap.flags & !FLAG_COMBAT & !FLAG_SEATED);
    }

    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.target_id = None;
        session.pickup_approach = None;
        session.combat.reset();
        session.active_npc_talk = None;
        session.active_npc_shop = None;
        session.active_npc_sell_shop = None;
        session.active_warehouse = None;
        session.active_multisell = None;
        session.viewed_manufacture_crafter = None;
        session.active_merchant_trade = None;
        if let Some(actor) = session.actor.as_mut() {
            actor.head = head;
            actor.seated = false;
        }
    }
    let _ = super::vehicles::on_player_teleported(state, conn_id, outbound);
    super::trade::cancel_active_trade_for_char(state, char_id, outbound);

    let tp_pkt = encode_teleport_to_location(char_id as i32, loc_x, loc_y, loc_z, head);
    broadcast_to_player_and_viewers(state, conn_id, &tp_pkt, outbound);

    let moved_summon = begin_summon_travel(state, char_id, outbound);

    // Clear all origin visibility sets before relocating so both departing viewers and
    // short-range teleports (e.g. Cruma floors / Ziggurats / CH doors) reload cleanly at the destination.
    let (old_actors, old_bots, old_npcs, old_ground, old_doors, old_ch_doors): (
        Vec<i64>,
        Vec<i64>,
        Vec<u32>,
        Vec<u32>,
        Vec<u32>,
        Vec<u32>,
    ) = state
        .sessions
        .get_mut(&conn_id)
        .map(|s| {
            (
                s.known_actors.drain().collect(),
                s.known_bots.drain().collect(),
                s.known_npcs.drain().collect(),
                s.known_ground_items.drain().collect(),
                s.known_doors.drain().collect(),
                {
                    let mut ch: Vec<u32> = s.known_ch_doors.drain().collect();
                    ch.extend(s.known_goe_doors.drain());
                    ch
                },
            )
        })
        .unwrap_or_default();

    let del_self = encode_delete_ob(char_id as i32);
    for other_id in old_actors {
        let del_other = encode_delete_ob(other_id as i32);
        queue_send(&mut state.sessions, conn_id, &del_other, outbound);
        if let Some(&other_conn) = state.char_to_conn.get(&other_id) {
            let removed = state
                .sessions
                .get_mut(&other_conn)
                .is_some_and(|other| other.known_actors.remove(&char_id));
            if removed {
                queue_send(&mut state.sessions, other_conn, &del_self, outbound);
            }
        }
    }
    for bot_id in old_bots {
        let del_bot = encode_delete_ob(bot_id as i32);
        queue_send(&mut state.sessions, conn_id, &del_bot, outbound);
    }
    for npc_id in old_npcs {
        let del_npc = encode_delete_ob(npc_id as i32);
        queue_send(&mut state.sessions, conn_id, &del_npc, outbound);
    }
    for ground_id in old_ground {
        let del_ground = encode_delete_ob(ground_id as i32);
        queue_send(&mut state.sessions, conn_id, &del_ground, outbound);
    }
    for door_id in old_doors {
        let del_door = encode_delete_ob(door_id as i32);
        queue_send(&mut state.sessions, conn_id, &del_door, outbound);
    }
    for door_id in old_ch_doors {
        let del_door = encode_delete_ob(door_id as i32);
        queue_send(&mut state.sessions, conn_id, &del_door, outbound);
    }

    let _ = state
        .hot_world
        .set_position(entity_id, loc_x as f32, loc_y as f32, loc_z as f32);
    state
        .aoi_grid
        .upsert(entity_id, f64::from(loc_x), f64::from(loc_y));

    if let Ok(mut st) = store.lock() {
        let _ = st.record_location(char_id, loc_x, loc_y, loc_z, head, true);
    }
    state.last_committed_pos.insert(char_id, (loc_x, loc_y, loc_z));

    refresh_actor_equipment_and_stats(
        world_data,
        store,
        state,
        conn_id,
        true,
        false,
        false,
        outbound,
    );

    if let Some(moved) = moved_summon {
        let now_ms = state.wall_clock.now_ms();
        finish_summon_travel(
            state,
            conn_id,
            char_id,
            moved,
            loc_x,
            loc_y,
            loc_z,
            head,
            now_ms,
            outbound,
        );
    }

    refresh_all_aoi(state, aoi_radius, show_monster_level, outbound);
    let now_ms = state.wall_clock.now_ms();
    super::movement::sync_water_state(
        world_data,
        state,
        conn_id,
        loc_x,
        loc_y,
        loc_z,
        now_ms,
        outbound,
    );
    super::movement::sync_environmental_zones(
        world_data,
        store,
        state,
        conn_id,
        loc_x,
        loc_y,
        loc_z,
        now_ms,
        outbound,
    );

    true
}

/// Handles gatekeeper greetings (`NpcTalk.js` lines 53-81 & 112-119).
/// Returns `true` when `npc_self_id` is handled as a gatekeeper/teleporter.
pub(super) fn on_npc_talk_teleport(
    _store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    npc_object_id: u32,
    npc_self_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if let Some(html) = cruma_tower_html(npc_self_id) {
        send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
        return true;
    }
    if let Some(html) = seven_signs_dungeon_html(npc_self_id) {
        send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
        return true;
    }
    if gatekeeper_html(npc_self_id).is_some() {
        let has_quest = super::quests::handles_npc(npc_self_id);
        let is_noble = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref())
            .is_some_and(|a| super::olympiad::is_noblesse(state, a.char_id));
        if let Some(menu) = gatekeeper_menu(npc_self_id, has_quest, is_noble) {
            send_npc_html(&mut state.sessions, conn_id, npc_object_id, &menu, outbound);
            return true;
        }
    }
    false
}

/// Handles `bypass -h gatekeeper-teleport [destId]` (`GatekeeperTeleport.js`).
pub(super) fn handle_bypass_gatekeeper_teleport(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, actor_name, head, active_talk)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        Some((
            actor.char_id,
            actor.name.clone(),
            actor.head,
            s.active_npc_talk.clone(),
        ))
    }) else {
        return;
    };

    let Some(talk) = active_talk else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };

    let Some(raw_dest) = parts.get(1).copied().filter(|s| !s.is_empty()) else {
        if let Some(html) = gatekeeper_html(talk.self_id) {
            send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
        }
        return;
    };

    if raw_dest == "noblesse-list" {
        if !GATEKEEPER_LISTS.iter().any(|&(id, _)| id == talk.self_id)
            || has_nearby_talk_npc(state, conn_id) != Some((talk.object_id, talk.self_id))
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if !super::olympiad::is_noblesse(state, char_id) {
            send_npc_html(
                &mut state.sessions,
                conn_id,
                talk.object_id,
                "<html><body>Only Noblesse characters may use this teleport service.</body></html>",
                outbound,
            );
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let html = noblesse_teleport_html();
        send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
        return;
    }

    let noble_dest = raw_dest.strip_prefix("noble-").and_then(|s| {
        if !GATEKEEPER_LISTS.iter().any(|&(id, _)| id == talk.self_id) {
            return None;
        }
        let id = s.parse::<u32>().ok()?;
        NOBLESSE_DESTINATIONS.iter().copied().find(|&(did, _, _, _, _, _)| did == id)
    });
    if raw_dest.starts_with("noble-") && noble_dest.is_none() {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    let lair_entry = grand_boss_lair_entry(talk.self_id, raw_dest);
    let opt_dest = if lair_entry.is_some() || noble_dest.is_some() {
        None
    } else {
        let Some(dest) = raw_dest
            .parse::<u32>()
            .ok()
            .and_then(|id| gatekeeper_destination(talk.self_id, id))
        else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        Some(dest)
    };

    if has_nearby_talk_npc(state, conn_id) != Some((talk.object_id, talk.self_id)) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    if refuse_karma_teleport(state, conn_id, outbound) {
        return;
    }

    let is_alive = state
        .hot_world
        .get_entity(char_id as u32)
        .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0);
    if !is_alive || super::olympiad::is_olympiad_locked(state, char_id) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    if let Some((_, _label, nx, ny, nz, pass_cost)) = noble_dest {
        if !super::olympiad::is_noblesse(state, char_id) {
            send_npc_html(
                &mut state.sessions,
                conn_id,
                talk.object_id,
                "<html><body>Only Noblesse characters may use this teleport service.</body></html>",
                outbound,
            );
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if !coords_within_world_bounds(nx, ny, nz) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let charged = runtime
            .store
            .lock()
            .ok()
            .is_some_and(|mut st| st.consume_item_atomic(char_id, NOBLESSE_GATE_PASS_ID, pass_cost).is_ok());
        if !charged {
            send_npc_html(
                &mut state.sessions,
                conn_id,
                talk.object_id,
                "<html><body>You do not have enough Noblesse Gate Passes.</body></html>",
                outbound,
            );
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        refresh_actor_equipment_and_stats(
            &runtime.world_data,
            &runtime.store,
            state,
            conn_id,
            false,
            false,
            true,
            outbound,
        );
        if !teleport_to(runtime, state, conn_id, nx, ny, nz, head, false, outbound) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        }
        return;
    }

    if let Some(entry) = lair_entry {
        if !coords_within_world_bounds(entry.dest.0, entry.dest.1, entry.dest.2)
            || super::olympiad::is_spectating(state, char_id)
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let has_stone = runtime
            .store
            .lock()
            .ok()
            .and_then(|st| st.character_by_id(char_id))
            .is_some_and(|ch| ch.items.iter().any(|it| it.self_id == entry.stone_id && it.amount > 0));
        if !has_stone {
            let html = format!(
                "<html><body>{}:<br>You need a {} to enter {}.</body></html>",
                entry.npc_title, entry.stone_name, entry.lair_name
            );
            send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
            return;
        }
        if !is_grand_boss_alive(state, entry.boss_id) {
            let html = format!(
                "<html><body>{}:<br>{} is currently slumbering after defeat. You cannot enter {} right now.</body></html>",
                entry.npc_title, entry.boss_name, entry.lair_name
            );
            send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
            return;
        }
        let consumed = runtime
            .store
            .lock()
            .ok()
            .is_some_and(|mut st| st.consume_item_atomic(char_id, entry.stone_id, 1).is_ok());
        if !consumed {
            let html = format!(
                "<html><body>{}:<br>You need a {} to enter {}.</body></html>",
                entry.npc_title, entry.stone_name, entry.lair_name
            );
            send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
            return;
        }
        refresh_actor_equipment_and_stats(
            &runtime.world_data,
            &runtime.store,
            state,
            conn_id,
            false,
            false,
            true,
            outbound,
        );
        if !teleport_to(
            runtime,
            state,
            conn_id,
            entry.dest.0,
            entry.dest.1,
            entry.dest.2,
            head,
            false,
            outbound,
        ) {
            match runtime.store.lock() {
                Ok(mut st) => {
                    let refund = crate::persistence::AddItemSpec {
                        self_id: entry.stone_id,
                        name: entry.stone_name.to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    };
                    if let Err(err) = st.add_item(char_id, refund) {
                        eprintln!(
                            "grand boss lair teleport refund failed for char {char_id} ({}): {err}",
                            entry.stone_name
                        );
                    }
                }
                Err(err) => {
                    eprintln!(
                        "grand boss lair teleport refund lock poisoned for char {char_id} ({}): {err}",
                        entry.stone_name
                    );
                }
            }
            refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                false,
                false,
                true,
                outbound,
            );
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        }
        return;
    }

    let Some(dest) = opt_dest else {
        return;
    };

    if !coords_within_world_bounds(dest.loc_x, dest.loc_y, dest.loc_z) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    if dest.price > 0 {
        let charged = {
            let Ok(mut st) = runtime.store.lock() else {
                return;
            };
            let Some(ch) = st.character_by_id(char_id) else {
                return;
            };
            let adena_item = ch
                .items
                .iter()
                .find(|it| it.self_id == ADENA_ITEM_ID && !it.equipped && it.amount >= dest.price);
            let Some(adena) = adena_item else {
                drop(st);
                let speak = encode_speak(char_id as i32, 0, &actor_name, "You do not have enough Adena.");
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &speak, outbound);
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            st.consume_item(char_id, adena.id, dest.price, true).is_ok()
        };
        if !charged {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        refresh_actor_equipment_and_stats(
            &runtime.world_data,
            &runtime.store,
            state,
            conn_id,
            false,
            false,
            true,
            outbound,
        );
    }

    if !teleport_to(
        runtime,
        state,
        conn_id,
        dest.loc_x,
        dest.loc_y,
        dest.loc_z,
        head,
        false,
        outbound,
    ) {
        if dest.price > 0 {
            match runtime.store.lock() {
                Ok(mut st) => {
                    let refund = crate::persistence::AddItemSpec {
                        self_id: ADENA_ITEM_ID,
                        name: "Adena".to_string(),
                        amount: dest.price,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    };
                    if let Err(err) = st.add_item(char_id, refund) {
                        eprintln!("gatekeeper teleport refund failed for char {char_id} ({} adena): {err}", dest.price);
                    }
                }
                Err(err) => {
                    eprintln!("gatekeeper teleport refund lock poisoned for char {char_id} ({} adena): {err}", dest.price);
                }
            }
            refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                false,
                false,
                true,
                outbound,
            );
        }
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
    }
}

/// Handles `bypass -h gatekeeper-quest` (`GatekeeperQuest.js`).
pub(super) fn handle_bypass_gatekeeper_quest(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    _parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(talk) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld && s.actor.is_some())
        .and_then(|s| s.active_npc_talk.clone())
    else {
        return;
    };

    if super::quests::on_talk(
        &runtime.world_data,
        &runtime.store,
        state,
        conn_id,
        talk.self_id,
        talk.object_id,
        outbound,
    ) {
        return;
    }

    send_npc_html(
        &mut state.sessions,
        conn_id,
        talk.object_id,
        "<html><body>There are no quests available.</body></html>",
        outbound,
    );
}

fn diamond_exchange_html(
    world_data: &LoadedWorldData,
    notice: &str,
) -> String {
    let mut body = String::new();
    if !notice.is_empty() {
        body.push_str(&format!("{}<br><br>", super::npc_dialog::html_esc(notice)));
    }
    body.push_str("Dimensional Diamond Exchange:<br>");
    if world_data.diamond_exchanges.recipes.is_empty() {
        body.push_str("No exchanges are currently available.<br>");
    } else {
        for recipe in &world_data.diamond_exchanges.recipes {
            let fallback = format!("Item #{}", recipe.item_id);
            let name = world_data
                .item_wire
                .get(&recipe.item_id)
                .map(|w| w.name.as_str())
                .unwrap_or(&fallback);
            body.push_str(&format!(
                r#"<a action="bypass -h diamond-exchange {}">{} ({} Dimensional Diamonds)</a><br1>"#,
                recipe.item_id,
                super::npc_dialog::html_esc(name),
                recipe.cost
            ));
        }
    }
    format!("<html><body>{body}</body></html>")
}

/// Handles `bypass -h diamond-exchange [itemId]` (Gatekeeper Dimensional Diamond -> SoE exchange).
pub(super) fn handle_bypass_diamond_exchange(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    const DIMENSIONAL_DIAMOND_ID: u32 = 7562;

    let Some((char_id, expand_inv_level, max_load, busy, talk)) =
        state.sessions.get(&conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = s.actor.as_ref()?;
            let talk = s.active_npc_talk.clone()?;
            let busy = actor.private_store_type != 0
                || s.active_trade.is_some()
                || s.active_merchant_trade.is_some()
                || s.active_enchant_item.is_some();
            Some((
                actor.char_id,
                actor.expand_inventory_level,
                actor.max_load,
                busy,
                talk,
            ))
        })
    else {
        return;
    };

    if !DIAMOND_EXCHANGE_NPCS.contains(&talk.self_id)
        || !runtime
            .world_data
            .diamond_exchanges
            .npcs
            .contains(&talk.self_id)
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    let near_npc = has_nearby_talk_npc(state, conn_id).is_some();
    if !near_npc {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    if refuse_karma_teleport(state, conn_id, outbound) {
        return;
    }

    let Some(raw_item_id) = parts.get(1).copied().filter(|s| !s.is_empty()) else {
        let html = diamond_exchange_html(&runtime.world_data, "");
        send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
        return;
    };

    let Ok(reward_id) = raw_item_id.parse::<u32>() else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let recipe = runtime
        .world_data
        .diamond_exchanges
        .recipes
        .iter()
        .find(|r| r.item_id == reward_id)
        .copied();
    let (cost, recipe_exists) = match recipe {
        Some(r) => (r.cost, true),
        None => (0, false),
    };

    let wire = runtime.world_data.item_wire.get(&reward_id);
    let reward_stackable = wire.is_some_and(|w| w.stackable);
    let reward_mass = wire
        .map(|w| if w.mass.is_finite() && w.mass > 0.0 { w.mass } else { 0.0 })
        .unwrap_or(0.0);
    let reward_name = wire
        .map(|w| w.name.clone())
        .unwrap_or_else(|| format!("Item #{reward_id}"));

    let (diamonds_held, free_slot, stack_ok, current_load) = {
        let Ok(st) = runtime.store.lock() else {
            return;
        };
        let Some(ch) = st.character_by_id(char_id) else {
            return;
        };
        let diamonds_held = ch
            .items
            .iter()
            .filter(|it| it.self_id == DIMENSIONAL_DIAMOND_ID && !it.equipped && it.amount > 0)
            .map(|it| it.amount)
            .fold(0i64, i64::saturating_add);
        let slot_limit = inventory_limit(ch.race, expand_inv_level).max(0) as usize;
        let mut current_load = 0.0f64;
        let mut slot_rows = Vec::with_capacity(ch.items.len());
        let mut existing_reward_stack: Option<i64> = None;
        for it in &ch.items {
            if it.amount <= 0 {
                continue;
            }
            let w = runtime.world_data.item_wire.get(&it.self_id);
            let stackable = w.is_some_and(|m| m.stackable);
            if let Some(m) = w {
                if m.mass.is_finite() && m.mass > 0.0 {
                    current_load += (it.amount as f64) * m.mass;
                }
            }
            if reward_stackable && it.self_id == reward_id && it.enchant == 0 {
                existing_reward_stack = Some(
                    existing_reward_stack
                        .unwrap_or(0)
                        .saturating_add(it.amount),
                );
            }
            slot_rows.push(l2_items_core::shop_rules::InventorySlotItem {
                self_id: it.self_id,
                stackable,
                amount: it.amount,
                equipped: it.equipped,
            });
        }
        let summary = l2_items_core::shop_rules::account_inventory_slots(&slot_rows);
        let used_slots = summary
            .stack_kinds
            .saturating_add(summary.non_stack_slots);
        let free_slot = existing_reward_stack.is_some() || used_slots < slot_limit;
        let stack_ok = existing_reward_stack
            .is_none_or(|cur| cur.checked_add(1).is_some_and(|total| total <= i64::from(i32::MAX)));
        (
            diamonds_held,
            free_slot,
            stack_ok,
            current_load.ceil().max(0.0) as i64,
        )
    };

    let delta_mass = reward_mass.ceil().max(0.0) as i64;
    let max_load_i64 = if max_load.is_finite() && max_load > 0.0 {
        max_load.floor() as i64
    } else {
        i64::MAX
    };
    let in_catalog = runtime
        .world_data
        .diamond_exchanges
        .npcs
        .contains(&talk.self_id);
    let outcome = l2_siege_core::seven_signs::check_diamond_exchange(
        near_npc,
        in_catalog,
        busy,
        diamonds_held,
        cost,
        recipe_exists,
        reward_stackable && stack_ok,
        free_slot,
        current_load,
        delta_mass,
        max_load_i64,
    );
    if !outcome.ok || !stack_ok || !free_slot {
        let notice = if !recipe_exists {
            "Unknown exchange item."
        } else if diamonds_held < cost {
            "You do not have enough Dimensional Diamonds."
        } else if !free_slot {
            "Your inventory is full."
        } else {
            "You cannot complete that exchange right now."
        };
        let html = diamond_exchange_html(&runtime.world_data, notice);
        send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
        return;
    }

    let give_spec = crate::persistence::AddItemSpec {
        self_id: reward_id,
        name: reward_name.clone(),
        amount: outcome.scrolls_after,
        enchant: 0,
        slot: 0,
        stackable: reward_stackable,
    };
    let committed = runtime
        .store
        .lock()
        .ok()
        .and_then(|mut st| {
            st.exchange_items(
                char_id,
                &[(DIMENSIONAL_DIAMOND_ID, cost)],
                &[give_spec],
            )
            .ok()
        })
        .is_some();
    if !committed {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    refresh_actor_equipment_and_stats(
        &runtime.world_data,
        &runtime.store,
        state,
        conn_id,
        false,
        false,
        true,
        outbound,
    );
    let html = diamond_exchange_html(
        &runtime.world_data,
        &format!("Exchanged {cost} Dimensional Diamonds for 1 {reward_name}."),
    );
    send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
}

/// Handles `bypass -h cruma-tower-teleport [routeId]` (`CrumaTowerTeleport.js`).
pub(super) fn handle_bypass_cruma_tower_teleport(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((head, active_talk)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        Some((actor.head, s.active_npc_talk.clone()))
    }) else {
        return;
    };

    let Some(talk) = active_talk else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };

    let Some(raw_route) = parts.get(1).copied().filter(|s| !s.is_empty()) else {
        if let Some(html) = cruma_tower_html(talk.self_id) {
            send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
        }
        return;
    };

    let Some(dest) = raw_route
        .parse::<u32>()
        .ok()
        .and_then(|id| cruma_tower_destination(talk.self_id, id))
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };

    if state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .is_some_and(|a| {
            super::olympiad::is_in_active_olympiad_match(state, a.char_id)
                || super::olympiad::is_spectating(state, a.char_id)
        })
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    if refuse_karma_teleport(state, conn_id, outbound) {
        return;
    }

    if !teleport_to(
        runtime,
        state,
        conn_id,
        dest.loc_x,
        dest.loc_y,
        dest.loc_z,
        head,
        false,
        outbound,
    ) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
    }
}

/// Handles `bypass -h seven-signs-dungeon-teleport` (`SevenSignsDungeonTeleport.js`).
pub(super) fn handle_bypass_seven_signs_dungeon_teleport(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    _parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((head, busy, talk)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        let busy = actor.private_store_type != 0
            || s.active_merchant_trade.is_some()
            || s.active_enchant_item.is_some()
            || super::olympiad::is_olympiad_locked(state, actor.char_id);
        Some((actor.head, busy, s.active_npc_talk.clone()))
    }) else {
        return;
    };

    let Some(ep) = talk
        .as_ref()
        .and_then(|t| ZIGGURAT_ENDPOINTS.iter().find(|e| e.npc_id == t.self_id))
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let dest = GatekeeperDestination {
        loc_x: ep.loc_x,
        loc_y: ep.loc_y,
        loc_z: ep.loc_z,
        price: 0,
    };

    if busy || has_nearby_talk_npc(state, conn_id).is_none() {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    // Canonical C4 Seven Signs dungeon gating (`SevenSignsDungeonTeleport.js` +
    // `l2_siege_core::seven_signs::check_dungeon_access`): outside Ziggurat entries
    // require matching registration & seal ownership when `restrict_dungeons` is enabled.
    // Inside exit Ziggurats (`ep.outside == false`) always allow leaving.
    let ssq_cfg = state.sim.config.seven_signs.clone();
    if ep.outside && ssq_cfg.enabled && ssq_cfg.restrict_dungeons {
        let now = state.epoch_now_ms();
        state.sim.seven_signs.initialize(&ssq_cfg, now);
        state.sim.seven_signs.hydrate_from_store(&runtime.store);
        let actor_id = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref())
            .map_or(0, |a| a.char_id);
        let player_side = state
            .sim
            .seven_signs
            .players
            .get(&actor_id)
            .map_or(0, |p| p.side);
        let seal = if ep.npc_id < 8114 { 1 } else { 2 };
        let (accessible, _) = l2_siege_core::seven_signs::check_dungeon_access(
            state.sim.seven_signs.period,
            state.sim.seven_signs.winner,
            state.sim.seven_signs.owners,
            player_side,
            seal,
        );
        if !accessible {
            let talk_obj_id = talk.as_ref().map_or(0, |t| t.object_id);
            send_npc_html(
                &mut state.sessions,
                conn_id,
                talk_obj_id,
                "<html><body>Gatekeeper Ziggurat:<br>You cannot use this gate. Check your Seven Signs registration and seal ownership.</body></html>",
                outbound,
            );
            return;
        }
    }

    if state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .is_some_and(|a| {
            super::olympiad::is_in_active_olympiad_match(state, a.char_id)
                || super::olympiad::is_spectating(state, a.char_id)
        })
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    if refuse_karma_teleport(state, conn_id, outbound) {
        return;
    }

    if !teleport_to(
        runtime,
        state,
        conn_id,
        dest.loc_x,
        dest.loc_y,
        dest.loc_z,
        head,
        false,
        outbound,
    ) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use l2_c4_protocol::PacketReader;

    static TEST_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    #[test]
    fn tiramisa_elven_ruins_exit_teleport_is_free() {
        // Positive control: Siff (7427) outside Elven Ruins keeps his free inward route.
        let inward = gatekeeper_destination(7427, 30).expect("Siff inward teleport");
        assert_eq!(inward.price, 0);
        assert!(gatekeeper_html(7427).unwrap().contains("Teleport into the ruins"));

        // C4: Tiramisa (7429) inside Elven Ruins provides a free exit near Siff.
        let exit = gatekeeper_destination(7429, 1003).expect("Tiramisa exit teleport");
        assert_eq!((exit.loc_x, exit.loc_y, exit.loc_z), (-113329, 235327, -3653));
        assert_eq!(exit.price, 0);
        let html = gatekeeper_html(7429).expect("Tiramisa gatekeeper menu");
        assert!(html.contains("gatekeeper-teleport 1003"));
        assert!(html.contains("Exit the ruins"));
        assert!(!html.contains("Adena"), "free exit must not show a price");
        // Negative control: Tiramisa has no paid long-distance destination.
        assert!(gatekeeper_destination(7429, 30).is_none());
    }

    pub(in crate::game_server) struct LocalTempDir {
        path: PathBuf,
    }

    impl LocalTempDir {
        fn new(tag: &str) -> Self {
            let seq = TEST_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "l2_teleport_test_{tag}_{}_{}",
                std::process::id(),
                seq
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }
    }

    impl Drop for LocalTempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    pub(in crate::game_server) fn spawn_npc_in_world(
        world_data: &LoadedWorldData,
        state: &mut WorldState,
        self_id: u32,
        x: i32,
        y: i32,
        z: i32,
    ) -> u32 {
        let tmpl = Arc::clone(world_data.npc_templates.get(&self_id).expect("npc template"));
        let npc_id = state.npc_world.allocate_id();
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: npc_id,
            flags: l2_hot_world_core::FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: tmpl.max_hp as f32,
            max_hp: tmpl.max_hp as f32,
            mp: tmpl.max_mp as f32,
            max_mp: tmpl.max_mp as f32,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: x as f32,
            y: y as f32,
            z: z as f32,
            move_speed: tmpl.run_spd as f32,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.aoi_grid.upsert(npc_id, f64::from(x), f64::from(y));
        state.npc_world.npcs.insert(
            npc_id,
            NpcInstance {
                id: npc_id,
                template: tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
            show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );
        npc_id
    }

    fn add_player_in_world(
        runtime: &GameRuntime,
        state: &mut WorldState,
        conn_id: u64,
        account: &str,
        name: &str,
        x: i32,
        y: i32,
        z: i32,
        adena: i64,
    ) -> i64 {
        {
            let mut st = runtime.store.lock().unwrap();
            st.ensure_account(account, "test").unwrap();
        }
        let char_id = {
            let mut st = runtime.store.lock().unwrap();
            let ch = st
                .create_character(NewCharacterSpec {
                    username: account.to_string(),
                    name: name.to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 10,
                    hp: 200.0,
                    max_hp: 200.0,
                    mp: 100.0,
                    max_mp: 100.0,
                    cp: 60.0,
                    max_cp: 60.0,
                    loc_x: x,
                    loc_y: y,
                    loc_z: z,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap();
            if adena > 0 {
                st.add_item(
                    ch.id,
                    crate::persistence::AddItemSpec {
                        self_id: ADENA_ITEM_ID,
                        name: "Adena".to_string(),
                        amount: adena,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
            }
            ch.id
        };

        let (_, view) = {
            let st = runtime.store.lock().unwrap();
            let ch = st.character_by_id(char_id).unwrap();
            packets::build_user_info_and_view_with_stats(&ch, &runtime.world_data, 0, true)
        };
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: char_id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 200.0,
            max_hp: 200.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 60.0,
            max_cp: 60.0,
            hp_regen: 2.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: x as f32,
            y: y as f32,
            z: z as f32,
            move_speed: view.run_speed as f32,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state
            .aoi_grid
            .upsert(char_id as u32, f64::from(x), f64::from(y));
        state.char_to_conn.insert(char_id, conn_id);
        let mut sess = ConnSession::new([0u8; 8]);
        sess.phase = ConnPhase::InWorld;
        sess.username = Some(account.to_string());
        sess.selected_char_id = Some(char_id);
        sess.actor = Some(view);
        state.sessions.insert(conn_id, sess);
        char_id
    }

    pub(in crate::game_server) fn setup_runtime() -> (LocalTempDir, GameRuntime) {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let temp = LocalTempDir::new("tp");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let initial_world = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(start_ms),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let runtime = GameRuntime {
            opts: GameServerOptions::default(),
            world_data,
            store,
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(initial_world),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        (temp, runtime)
    }

    fn packets_for(outbound: &[OutboundCmd], target_conn: u64) -> Vec<Vec<u8>> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(cid, frame) if *cid == target_conn => {
                    unframe_body(frame).ok().map(|b| b.to_vec())
                }
                _ => None,
            })
            .collect()
    }

    fn decode_npc_html(body: &[u8]) -> (i32, String) {
        assert_eq!(body[0], 0x0f);
        let mut r = PacketReader::new(body);
        (r.read_d().unwrap(), r.read_s().unwrap())
    }

    #[test]
    fn gatekeeper_talk_html_paid_teleport_and_aoi_reset_match_js() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();

        // Spawn Roxxy (7006) in Talking Island and Lector (7001) at Gludin destination (-80826, 149775, -3043).
        let roxxy_id = spawn_npc_in_world(&runtime.world_data, &mut state, 7006, -84169, 244693, -3729);
        let dest_npc = spawn_npc_in_world(&runtime.world_data, &mut state, 7001, -80826, 149775, -3043);
        let p1 = add_player_in_world(&runtime, &mut state, 1, "headless_1", "TpHero1", -84150, 244693, -3729, 20_000);
        let p2 = add_player_in_world(&runtime, &mut state, 2, "headless_2", "TpWatch2", -84120, 244693, -3729, 0);
        let p3 = add_player_in_world(&runtime, &mut state, 3, "headless_3", "TpDest3", -80800, 149775, -3043, 0);

        let mut init_out = Vec::new();
        refresh_all_aoi(
            &mut state,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut init_out,
        );
        assert!(state.sessions[&1].known_actors.contains(&p2));
        assert!(state.sessions[&2].known_actors.contains(&p1));
        assert!(!state.sessions[&1].known_actors.contains(&p3));
        assert!(state.sessions[&1].known_npcs.contains(&roxxy_id));

        // 1. Talk to Roxxy -> gatekeeper menu HTML with Dimensional Diamonds link.
        let mut talk_out = Vec::new();
        super::super::npc_dialog::on_npc_talk(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            roxxy_id,
            &mut talk_out,
        );
        let pkts = packets_for(&talk_out, 1);
        assert_eq!(pkts.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x0f, 0x25]);
        let (_, menu_html) = decode_npc_html(&pkts[0]);
        assert!(menu_html.contains("bypass -h gatekeeper-teleport"));
        assert!(menu_html.contains("bypass -h diamond-exchange"));

        // 2. Open destination list.
        let mut list_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport", &mut list_out);
        let (_, list_html) = decode_npc_html(&packets_for(&list_out, 1)[0]);
        assert!(list_html.contains(r#"bypass -h gatekeeper-teleport 15" msg="811;The Village of Gludin">The Village of Gludin - 18000 Adena</a>"#));

        // 3. Forged destination ID belonging to another gatekeeper (e.g. 59 Giran) is rejected.
        let mut forged_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport 59", &mut forged_out);
        assert_eq!(packets_for(&forged_out, 1).iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x25]);

        // 4. Valid destination 15 (Gludin, 18000 Adena): deducts Adena, broadcasts 0x28, resets AOI, saves DB loc.
        state.sessions.get_mut(&1).unwrap().target_id = Some(roxxy_id as i32);
        let mut tp_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport 15", &mut tp_out);

        let p1_pkts = packets_for(&tp_out, 1);
        let p2_pkts = packets_for(&tp_out, 2);
        let p3_pkts = packets_for(&tp_out, 3);
        assert!(p1_pkts.iter().any(|p| p[0] == 0x28), "player receives TeleportToLocation 0x28");
        assert!(p1_pkts.iter().any(|p| p[0] == 0x04), "player receives UserInfo 0x04");
        assert!(p1_pkts.iter().any(|p| p[0] == 0x1b), "player receives ItemsList 0x1b after Adena spend");
        assert!(p1_pkts.iter().any(|p| p[0] == 0x12), "player receives DeleteObject 0x12 for origin actors/npcs");
        assert!(p2_pkts.iter().any(|p| p[0] == 0x28), "origin viewer receives TeleportToLocation 0x28");
        assert!(p2_pkts.iter().any(|p| p[0] == 0x12), "origin viewer receives DeleteObject 0x12");
        assert!(p3_pkts.iter().any(|p| p[0] == 0x03), "destination player receives CharInfo 0x03");

        assert!(state.sessions[&1].target_id.is_none());
        assert!(state.sessions[&1].known_actors.contains(&p3));
        assert!(!state.sessions[&1].known_actors.contains(&p2));
        assert!(!state.sessions[&2].known_actors.contains(&p1));
        assert!(state.sessions[&1].known_npcs.contains(&dest_npc));
        assert!(!state.sessions[&1].known_npcs.contains(&roxxy_id));

        let st = runtime.store.lock().unwrap();
        let ch = st.character_by_id(p1).unwrap();
        assert_eq!((ch.loc_x, ch.loc_y, ch.loc_z), (-80826, 149775, -3043));
        let adena = ch.items.iter().find(|i| i.self_id == ADENA_ITEM_ID).unwrap().amount;
        assert_eq!(adena, 2000);
    }

    #[test]
    fn gatekeeper_refuses_karma_and_insufficient_adena() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let roxxy_id = spawn_npc_in_world(&runtime.world_data, &mut state, 7006, -84169, 244693, -3729);
        let _p1 = add_player_in_world(&runtime, &mut state, 1, "headless_1", "TpPoor1", -84150, 244693, -3729, 100);

        let mut talk_out = Vec::new();
        super::super::npc_dialog::on_npc_talk(&runtime.world_data, &runtime.store, &mut state, 1, roxxy_id, &mut talk_out);

        // Poor player cannot afford 18000 Adena.
        let mut poor_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport 15", &mut poor_out);
        let pkts = packets_for(&poor_out, 1);
        assert_eq!(pkts.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x4a, 0x25]);

        // Karma player is refused even before Adena check.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 240;
        let mut karma_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport 15", &mut karma_out);
        let kpkts = packets_for(&karma_out, 1);
        assert_eq!(kpkts.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x4a, 0x25]);
    }

    #[test]
    fn cruma_ziggurat_and_late_town_gatekeepers_work_end_to_end() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();

        let mozella = spawn_npc_in_world(&runtime.world_data, &mut state, 7483, 17192, 114178, -3439);
        let ziggurat = spawn_npc_in_world(&runtime.world_data, &mut state, 8095, -41564, 209356, -5088);
        let tatiana = spawn_npc_in_world(&runtime.world_data, &mut state, 8275, 147966, -55228, -2728);
        let p1 = add_player_in_world(&runtime, &mut state, 1, "headless_1", "TpCruma", 17192, 114178, -3439, 50_000);

        // Cruma Tower talk -> teleport to 1st floor (21).
        let mut out = Vec::new();
        super::super::npc_dialog::on_npc_talk(&runtime.world_data, &runtime.store, &mut state, 1, mozella, &mut out);
        let (_, html) = decode_npc_html(&packets_for(&out, 1)[0]);
        assert!(html.contains("bypass -h cruma-tower-teleport 21"));

        let mut tp_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "cruma-tower-teleport 21", &mut tp_out);
        assert!(packets_for(&tp_out, 1).iter().any(|p| p[0] == 0x28));
        let snap = state.hot_world.get_entity(p1 as u32).unwrap();
        assert_eq!((snap.x as i32, snap.y as i32, snap.z as i32), (17724, 114004, -11672));

        // Move beside Ziggurat 8095 with Seven Signs dungeon restriction enabled ->
        // unregistered player is refused (negative control).
        state.sim.config.seven_signs.enabled = true;
        state.sim.config.seven_signs.restrict_dungeons = true;
        let _ = state.hot_world.set_position(p1 as u32, -41564.0, 209356.0, -5088.0);
        let mut z_talk = Vec::new();
        super::super::npc_dialog::on_npc_talk(&runtime.world_data, &runtime.store, &mut state, 1, ziggurat, &mut z_talk);
        let (_, z_html) = decode_npc_html(&packets_for(&z_talk, 1)[0]);
        assert!(z_html.contains("Necropolis of Sacrifice"));
        assert!(z_html.contains("bypass -h seven-signs-dungeon-teleport"));

        let mut z_tp_denied = Vec::new();
        runtime.on_html_link(&mut state, 1, "seven-signs-dungeon-teleport", &mut z_tp_denied);
        assert!(
            !packets_for(&z_tp_denied, 1).iter().any(|p| p[0] == 0x28),
            "unregistered player must not teleport past outside Ziggurat 8095"
        );
        let (_, denied_html) = decode_npc_html(&packets_for(&z_tp_denied, 1)[0]);
        assert!(denied_html.contains("Seven Signs registration"));

        // Positive control: registered player during competition enters Forbidden Sanctum.
        let now = state.epoch_now_ms();
        state.sim.seven_signs.period = l2_siege_core::seven_signs::SSQ_COMPETE;
        state.sim.seven_signs.players.insert(
            p1,
            super::super::seven_signs::SsqPlayer {
                side: l2_siege_core::seven_signs::SIDE_DAWN,
                seal: 1,
                ..Default::default()
            },
        );
        let _ = now;
        let mut z_tp = Vec::new();
        runtime.on_html_link(&mut state, 1, "seven-signs-dungeon-teleport", &mut z_tp);
        assert!(packets_for(&z_tp, 1).iter().any(|p| p[0] == 0x28));
        let snap2 = state.hot_world.get_entity(p1 as u32).unwrap();
        assert_eq!((snap2.x as i32, snap2.y as i32, snap2.z as i32), (-41570, 209785, -5089));

        // Talk to late-town Gatekeeper Tatiana (8275) and gatekeeper-quest fallback.
        let mut t_talk = Vec::new();
        super::super::npc_dialog::on_npc_talk(&runtime.world_data, &runtime.store, &mut state, 1, tatiana, &mut t_talk);
        let (_, t_html) = decode_npc_html(&packets_for(&t_talk, 1)[0]);
        assert!(t_html.contains("bypass -h gatekeeper-teleport"));
        let mut q_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-quest", &mut q_out);
        let (_, q_html) = decode_npc_html(&packets_for(&q_out, 1)[0]);
        assert!(q_html.contains("There are no quests available."));
    }

    #[test]
    fn live_gatekeeper_teleport_over_tcp() {
        use super::super::tests::{
            send_auth_login, send_char_selected, send_create_char, send_enter_world, send_logout,
            send_protocol_version, RawClient, TempDirGuard,
        };
        use l2_c4_protocol::wire::PacketWriter;

        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data =
            Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir"));
        let temp = TempDirGuard::new("gk_tcp");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        let store = Arc::new(Mutex::new(store));
        let admissions = SessionAdmissionBook::new();

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        };
        let mut server = GameServer::start(
            opts,
            Arc::clone(&world_data),
            Arc::clone(&store),
            admissions,
        )
        .unwrap();
        let port = server.local_port();

        let mut c1 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c1, 656);
        assert_eq!(c1.recv_packet()[0], 0x00);
        send_auth_login(&mut c1, "headless_1", 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_create_char(&mut c1, "WireGk1", 0, 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x19);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_logout(&mut c1);
        assert_eq!(c1.recv_until_opcode(0x7e)[0], 0x7e);

        // Position beside Gatekeeper Tatiana (8275) in Goddard with 30,000 Adena.
        let char_id = {
            let mut st = store.lock().unwrap();
            let ch = st.character_by_name("WireGk1").unwrap();
            st.record_location(ch.id, 147960, -55220, -2728, 0, true).unwrap();
            st.add_item(
                ch.id,
                crate::persistence::AddItemSpec {
                    self_id: ADENA_ITEM_ID,
                    name: "Adena".to_string(),
                    amount: 30_000,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            ch.id
        };

        let mut c2 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c2, 656);
        assert_eq!(c2.recv_packet()[0], 0x00);
        send_auth_login(&mut c2, "headless_1", 0, 0);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_char_selected(&mut c2, 0);
        assert_eq!(c2.recv_packet()[0], 0x15);
        send_enter_world(&mut c2);

        // Drain EnterWorld + AOI NpcInfo packets and locate Tatiana (disp_self_id = 1_008_275).
        let tatiana_obj_id = {
            let mut found = None;
            for _ in 0..128 {
                let pkt = c2.recv_packet();
                if pkt[0] == 0x16 {
                    let mut r = PacketReader::new(&pkt);
                    let obj_id = r.read_d().unwrap();
                    let disp_id = r.read_d().unwrap();
                    if disp_id == 1_008_275 {
                        found = Some(obj_id);
                        break;
                    }
                }
            }
            found.expect("Tatiana NpcInfo on EnterWorld")
        };

        let recv_until = |c: &mut RawClient, opcode: u8| -> Vec<u8> {
            for _ in 0..512 {
                let p = c.recv_packet();
                if p.first().copied() == Some(opcode) {
                    return p;
                }
            }
            panic!("did not receive opcode 0x{opcode:02x}");
        };

        // First & second Action (0x04) on Tatiana to select and open menu.
        for _ in 0..2 {
            let mut w = PacketWriter::with_capacity(0x04, 17);
            w.write_d(tatiana_obj_id)
                .write_d(147960)
                .write_d(-55220)
                .write_d(-2728)
                .write_c(0);
            c2.send_packet(w.finish(true));
        }
        let menu_pkt = recv_until(&mut c2, 0x0f);
        let (_, menu_html) = decode_npc_html(&menu_pkt);
        assert!(menu_html.contains("bypass -h gatekeeper-teleport"));
        assert_eq!(recv_until(&mut c2, 0x25)[0], 0x25);

        // Request destination list.
        let mut link1 = PacketWriter::with_capacity(0x21, 32);
        link1.write_s("gatekeeper-teleport");
        c2.send_packet(link1.finish(true));
        let list_pkt = recv_until(&mut c2, 0x0f);
        let (_, list_html) = decode_npc_html(&list_pkt);
        assert!(list_html.contains("Aden Castle Town - 16000 Adena"));
        assert_eq!(recv_until(&mut c2, 0x25)[0], 0x25);

        // Teleport to Aden (destId 132, 16000 Adena).
        let mut link2 = PacketWriter::with_capacity(0x21, 32);
        link2.write_s("gatekeeper-teleport 132");
        c2.send_packet(link2.finish(true));

        let tp_pkt = recv_until(&mut c2, 0x28);
        let mut tr = PacketReader::new(&tp_pkt);
        assert_eq!(tr.read_d().unwrap(), char_id as i32);
        assert_eq!(tr.read_d().unwrap(), 146783);
        assert_eq!(tr.read_d().unwrap(), 25808);
        assert_eq!(tr.read_d().unwrap(), -2008);

        let mut saw_user_info = false;
        let mut saw_delete_tatiana = false;
        let mut saw_aden_npc = false;
        for _ in 0..512 {
            let pkt = c2.recv_packet();
            if pkt[0] == 0x04 {
                let mut ur = PacketReader::new(&pkt);
                assert_eq!(ur.read_d().unwrap(), 146783);
                assert_eq!(ur.read_d().unwrap(), 25808);
                assert_eq!(ur.read_d().unwrap(), -2008);
                saw_user_info = true;
            } else if pkt[0] == 0x12 {
                let mut dr = PacketReader::new(&pkt);
                if dr.read_d().unwrap() == tatiana_obj_id {
                    saw_delete_tatiana = true;
                }
            } else if pkt[0] == 0x16 {
                saw_aden_npc = true;
            }
            if saw_user_info && saw_delete_tatiana && saw_aden_npc {
                break;
            }
        }
        assert!(saw_user_info, "expected UserInfo 0x04 at Aden");
        assert!(saw_delete_tatiana, "expected DeleteObject 0x12 for Tatiana");
        assert!(saw_aden_npc, "expected NpcInfo 0x16 at Aden");

        let st = store.lock().unwrap();
        let ch = st.character_by_id(char_id).unwrap();
        assert_eq!((ch.loc_x, ch.loc_y, ch.loc_z), (146783, 25808, -2008));
        let adena = ch.items.iter().find(|i| i.self_id == ADENA_ITEM_ID).unwrap().amount;
        assert_eq!(adena, 14_000);
        drop(st);

        send_logout(&mut c2);
        let _ = c2.recv_until_opcode(0x7e);
        server.close();
    }

    #[test]
    fn teleport_to_relocates_active_summon_for_gatekeeper_and_admin_teleports() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();

        let roxxy_id =
            spawn_npc_in_world(&runtime.world_data, &mut state, 7006, -84169, 244693, -3729);
        let p1 = add_player_in_world(
            &runtime,
            &mut state,
            1,
            "headless_1",
            "TpSum1",
            -84150,
            244693,
            -3729,
            50_000,
        );
        {
            let mut st = runtime.store.lock().unwrap();
            st.add_item(
                p1,
                crate::persistence::AddItemSpec {
                    self_id: 1458,
                    name: "Crystal: D-Grade".to_string(),
                    amount: 50,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        }
        let _p_origin = add_player_in_world(
            &runtime,
            &mut state,
            2,
            "headless_2",
            "TpOrig2",
            -84120,
            244693,
            -3729,
            0,
        );
        let _p_dest = add_player_in_world(
            &runtime,
            &mut state,
            3,
            "headless_3",
            "TpDest3",
            -80800,
            149775,
            -3043,
            0,
        );

        let now_ms = state.wall_clock.now_ms();
        let def = runtime.world_data.skill_def(1111).expect("Summon Kat the Cat");
        let level_def = def.resolve_level_def(1).expect("lv1");
        let mut sum_out = Vec::new();
        let summon_id = super::super::summon::place_summon(
            &runtime.world_data,
            &mut state,
            1,
            p1,
            def,
            level_def,
            level_def.npc_id as u32,
            now_ms,
            runtime.opts.aoi_radius,
            &mut sum_out,
        )
        .expect("place_summon");

        let mut init_out = Vec::new();
        refresh_all_aoi(
            &mut state,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut init_out,
        );
        assert!(state.sessions[&1].known_npcs.contains(&summon_id));
        assert!(state.sessions[&2].known_npcs.contains(&summon_id));
        assert!(!state.sessions[&3].known_npcs.contains(&summon_id));

        let orig_summon_pos = {
            let s = state.hot_world.get_entity(summon_id).unwrap();
            (s.x as i32, s.y as i32, s.z as i32)
        };
        let orig_life = state.npc_world.summons[&summon_id].time_remaining_ms;

        // Positive control: ticking without teleport keeps the summon at origin and ticks lifetime.
        let mut no_tp_out = Vec::new();
        super::super::summon::tick_summons(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            now_ms + 1100,
            &mut no_tp_out,
        );
        let after_tick_pos = {
            let s = state.hot_world.get_entity(summon_id).unwrap();
            (s.x as i32, s.y as i32, s.z as i32)
        };
        assert!((after_tick_pos.0 - orig_summon_pos.0).abs() <= 100);
        assert!(state.npc_world.summons[&summon_id].time_remaining_ms < orig_life);

        // 1. Gatekeeper teleport: Roxxy (7006) -> Gludin (-80826, 149775, -3043).
        let mut talk_out = Vec::new();
        super::super::npc_dialog::on_npc_talk(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            roxxy_id,
            &mut talk_out,
        );
        let mut gk_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport 15", &mut gk_out);

        let p1_gk = packets_for(&gk_out, 1);
        let p2_gk = packets_for(&gk_out, 2);
        let p3_gk = packets_for(&gk_out, 3);
        let has_delete = |pkts: &[Vec<u8>], id: u32| {
            pkts.iter().any(|p| {
                p[0] == 0x12 && PacketReader::new(p).read_d().ok() == Some(id as i32)
            })
        };
        let has_npc_info = |pkts: &[Vec<u8>], id: u32| {
            pkts.iter().any(|p| {
                p[0] == 0x16 && PacketReader::new(p).read_d().ok() == Some(id as i32)
            })
        };
        assert!(has_delete(&p1_gk, summon_id), "owner receives DeleteObject for summon");
        assert!(has_delete(&p2_gk, summon_id), "origin viewer receives DeleteObject for summon");
        assert!(has_npc_info(&p1_gk, summon_id), "owner receives NpcInfo for summon at dest");
        assert!(has_npc_info(&p3_gk, summon_id), "dest neighbor receives NpcInfo for summon");
        assert!(p1_gk.iter().any(|p| p[0] == 0xb5), "owner receives PetStatusUpdate at dest");

        assert!(state.sessions[&1].known_npcs.contains(&summon_id));
        assert!(!state.sessions[&2].known_npcs.contains(&summon_id));
        assert!(state.sessions[&3].known_npcs.contains(&summon_id));
        let dest_snap = state.hot_world.get_entity(summon_id).unwrap();
        assert!((f64::from(dest_snap.x) - (-80826.0)).abs() <= 100.0);
        assert!((f64::from(dest_snap.y) - 149775.0).abs() <= 100.0);
        assert_eq!(dest_snap.z as i32, -3043);
        assert!(state.npc_world.summons[&summon_id].follow_owner);

        // Summon lifetime & follow continue after gatekeeper teleport.
        let life_before = state.npc_world.summons[&summon_id].time_remaining_ms;
        let mut tick_after = Vec::new();
        super::super::summon::tick_summons(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            now_ms + 3000,
            &mut tick_after,
        );
        assert!(state.npc_world.summons[&summon_id].time_remaining_ms < life_before);

        // 2. Admin teleport: relocate owner + summon to Giran (83400, 147943, -3404).
        let mut adm_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-teleport 83400 147943 -3404", &mut adm_out);
        let p1_adm = packets_for(&adm_out, 1);
        let p3_adm = packets_for(&adm_out, 3);
        assert!(has_delete(&p1_adm, summon_id));
        assert!(has_delete(&p3_adm, summon_id));
        assert!(has_npc_info(&p1_adm, summon_id));
        let adm_snap = state.hot_world.get_entity(summon_id).unwrap();
        assert!((f64::from(adm_snap.x) - 83400.0).abs() <= 100.0);
        assert!((f64::from(adm_snap.y) - 147943.0).abs() <= 100.0);
        assert_eq!(adm_snap.z as i32, -3404);
        assert!(state.npc_world.summons[&summon_id].follow_owner);
    }

    #[test]
    fn diamond_exchange_menu_and_exchange_contract() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let char_id = add_player_in_world(&runtime, &mut state, 1, "headless_1", "DiaHero", 83400, 147943, -3404, 0);
        let gk_obj = spawn_npc_in_world(&runtime.world_data, &mut state, 7059, 83410, 147943, -3404);
        let non_gk_obj = spawn_npc_in_world(&runtime.world_data, &mut state, 7001, 83420, 147943, -3404);
        runtime.store.lock().unwrap().add_item(
            char_id,
            crate::persistence::AddItemSpec {
                self_id: 7562,
                name: "Dimensional Diamond".to_string(),
                amount: 6,
                enchant: 0,
                slot: 0,
                stackable: true,
            },
        ).unwrap();

        let html_of = |pkts: &[Vec<u8>]| -> String {
            pkts.iter().find_map(|p| {
                if p.first() == Some(&0x0f) {
                    let mut r = PacketReader::new(p);
                    let _ = r.read_d();
                    r.read_s().ok()
                } else {
                    None
                }
            }).unwrap_or_default()
        };
        let has_action_failed = |pkts: &[Vec<u8>]| pkts.iter().any(|p| p.first() == Some(&0x25));
        let item_amount = |cid: i64, self_id: u32| -> i64 {
            runtime.store.lock().unwrap().character_by_id(cid).unwrap().items
                .iter().filter(|it| it.self_id == self_id && it.amount > 0).map(|it| it.amount).sum()
        };

        // Positive: eligible Gatekeeper 7059 opens exchange menu listing recipe 7117.
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 7059,
            object_id: gk_obj,
            name: "Wilford".to_string(),
            title: String::new(),
        });
        let mut out = Vec::new();
        runtime.on_html_link(&mut state, 1, "diamond-exchange", &mut out);
        let pkts = packets_for(&out, 1);
        assert!(html_of(&pkts).contains("diamond-exchange 7117"), "expected NpcHtml menu with recipe 7117");

        // Positive: exchange 5 diamonds for Scroll of Escape: Talking Island (7117).
        out.clear();
        runtime.on_html_link(&mut state, 1, "diamond-exchange 7117", &mut out);
        let pkts = packets_for(&out, 1);
        assert!(html_of(&pkts).contains("Exchanged 5 Dimensional Diamonds"));
        assert_eq!(item_amount(char_id, 7562), 1);
        assert_eq!(item_amount(char_id, 7117), 1);

        // Negative: only 1 diamond left, cannot buy another 5-diamond scroll.
        out.clear();
        runtime.on_html_link(&mut state, 1, "diamond-exchange 7117", &mut out);
        let pkts = packets_for(&out, 1);
        assert!(html_of(&pkts).contains("do not have enough Dimensional Diamonds"));
        assert_eq!(item_amount(char_id, 7562), 1);
        assert_eq!(item_amount(char_id, 7117), 1);

        // Negative: unknown recipe rejected.
        out.clear();
        runtime.on_html_link(&mut state, 1, "diamond-exchange 99999", &mut out);
        assert!(html_of(&packets_for(&out, 1)).contains("Unknown exchange item"));

        // Negative: ineligible NPC 7001 rejected even with enough diamonds.
        runtime.store.lock().unwrap().add_item(
            char_id,
            crate::persistence::AddItemSpec {
                self_id: 7562,
                name: "Dimensional Diamond".to_string(),
                amount: 10,
                enchant: 0,
                slot: 0,
                stackable: true,
            },
        ).unwrap();
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 7001,
            object_id: non_gk_obj,
            name: "OtherNpc".to_string(),
            title: String::new(),
        });
        out.clear();
        runtime.on_html_link(&mut state, 1, "diamond-exchange 7117", &mut out);
        assert!(has_action_failed(&packets_for(&out, 1)));
        assert_eq!(item_amount(char_id, 7117), 1);

        // Negative: active private store (private_store_type != 0) is rejected even on eligible NPC.
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 7059,
            object_id: gk_obj,
            name: "Wilford".to_string(),
            title: String::new(),
        });
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().private_store_type = 1;
        out.clear();
        runtime.on_html_link(&mut state, 1, "diamond-exchange 7117", &mut out);
        assert!(html_of(&packets_for(&out, 1)).contains("cannot complete that exchange"));
        assert_eq!(item_amount(char_id, 7117), 1);
    }

    #[test]
    fn heart_of_warding_enforces_portal_stone_proximity_karma_and_alive_guards() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let (hx, hy, hz) = (154_662, 121_129, -3_812);
        let how_obj = state
            .npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == 12_250)
            .map(|n| n.id)
            .unwrap_or_else(|| spawn_npc_in_world(&runtime.world_data, &mut state, 12_250, hx, hy, hz));
        let (hx, hy, hz) = {
            let s = state.hot_world.get_entity(how_obj).expect("12250 entity");
            (s.x.round() as i32, s.y.round() as i32, s.z.round() as i32)
        };
        let char_id = add_player_in_world(&runtime, &mut state, 1, "headless_1", "AntharasHero", hx, hy, hz, 0);
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 12_250,
            object_id: how_obj,
            name: "Heart of Warding".to_string(),
            title: String::new(),
        });
        let html_of = |pkts: &[Vec<u8>]| -> String {
            pkts.iter().find_map(|p| {
                if p.first() == Some(&0x0f) {
                    let mut r = PacketReader::new(p);
                    let _ = r.read_d();
                    r.read_s().ok()
                } else {
                    None
                }
            }).unwrap_or_default()
        };
        let has_action_failed = |pkts: &[Vec<u8>]| pkts.iter().any(|p| p.first() == Some(&0x25));

        // 1. Negative: missing Portal Stone (3865).
        let mut out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport antharas", &mut out);
        let pkts = packets_for(&out, 1);
        assert!(html_of(&pkts).contains("Portal Stone"), "expected Portal Stone refusal");
        assert!(pkts.iter().all(|p| p[0] != 0x28));

        // Grant Portal Stone (3865) for subsequent checks.
        runtime
            .store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                crate::persistence::AddItemSpec {
                    self_id: 3865,
                    name: "Portal Stone".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();

        // 2. Negative: too far away (> 250 units).
        let _ = state.hot_world.set_position(char_id as u32, (hx + 1000) as f32, hy as f32, hz as f32);
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport antharas", &mut out);
        assert!(has_action_failed(&packets_for(&out, 1)));
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28));
        let _ = state.hot_world.set_position(char_id as u32, hx as f32, hy as f32, hz as f32);

        // 3. Negative: karma > 0.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 100;
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport antharas", &mut out);
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28), "karma must block Antharas teleport");
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 0;

        // 4. Negative: dead player.
        let prev_flags = state.hot_world.get_entity(char_id as u32).unwrap().flags;
        let _ = state.hot_world.set_flags(char_id as u32, prev_flags & !FLAG_ALIVE);
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport antharas", &mut out);
        assert!(has_action_failed(&packets_for(&out, 1)));
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28));
        let _ = state.hot_world.set_flags(char_id as u32, prev_flags | FLAG_ALIVE);

        let stone_count = |runtime: &GameRuntime, cid: i64, sid: u32| -> i64 {
            runtime
                .store
                .lock()
                .unwrap()
                .character_by_id(cid)
                .map(|ch| ch.items.iter().filter(|it| it.self_id == sid).map(|it| it.amount).sum())
                .unwrap_or(0)
        };

        // 5. Negative: Antharas absent / suppressed / corpse (dead == true) blocks lair entry and preserves Portal Stone.
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport antharas", &mut out);
        let locked_pkts = packets_for(&out, 1);
        assert!(html_of(&locked_pkts).contains("slumbering"), "expected slumbering refusal when Antharas absent/dead");
        assert!(locked_pkts.iter().all(|p| p[0] != 0x28), "absent Antharas must block teleport");
        assert_eq!(stone_count(&runtime, char_id, 3865), 1, "Portal Stone must remain when Antharas absent");

        let antharas_obj = spawn_npc_in_world(&runtime.world_data, &mut state, l2_world_data::spawn::ANTHARAS_SELF_ID, 185_708, 114_298, -8_221);
        state.npc_world.npcs.get_mut(&antharas_obj).unwrap().dead = true;
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport antharas", &mut out);
        let corpse_pkts = packets_for(&out, 1);
        assert!(html_of(&corpse_pkts).contains("slumbering"), "corpse-window Antharas must refuse lair entry");
        assert!(corpse_pkts.iter().all(|p| p[0] != 0x28), "corpse-window Antharas must block teleport");
        assert_eq!(stone_count(&runtime, char_id, 3865), 1, "Portal Stone must remain during corpse window");
        state.npc_world.npcs.get_mut(&antharas_obj).unwrap().dead = false;

        state.npc_world.suppressed_boss_spawns.insert(l2_world_data::spawn::ANTHARAS_SELF_ID);
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport antharas", &mut out);
        let supp_pkts = packets_for(&out, 1);
        assert!(html_of(&supp_pkts).contains("slumbering"), "suppressed Antharas must refuse lair entry");
        assert!(supp_pkts.iter().all(|p| p[0] != 0x28));
        assert_eq!(stone_count(&runtime, char_id, 3865), 1, "Portal Stone must remain when Antharas suppressed");
        state.npc_world.suppressed_boss_spawns.remove(&l2_world_data::spawn::ANTHARAS_SELF_ID);
        assert!(state.npc_world.npcs.contains_key(&antharas_obj));

        // 6. Positive control: alive Antharas, alive player, 0 karma, nearby 12250, holding Portal Stone -> consumes 1 stone & teleports.
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport antharas", &mut out);
        let pos_pkts = packets_for(&out, 1);
        assert!(pos_pkts.iter().any(|p| p[0] == 0x1b), "expected ItemsList (0x1b) refresh after Portal Stone consumption");
        let tp = pos_pkts
            .into_iter()
            .find(|p| p[0] == 0x28)
            .expect("expected TeleportToLocation (0x28) into Antharas' Lair");
        let mut r = PacketReader::new(&tp);
        let _oid = r.read_d().unwrap();
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()), (173_826, 115_333, -7_708));
        assert_eq!(stone_count(&runtime, char_id, 3865), 0, "Portal Stone must be consumed (1 -> 0) on entry");
    }

    #[test]
    fn klein_valakas_lair_entry_guards_stone_and_boss_state() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let (kx, ky, kz) = (183_664, -114_944, -3_336);
        let klein_obj = spawn_npc_in_world(&runtime.world_data, &mut state, 8_540, kx, ky, kz);
        let char_id = add_player_in_world(&runtime, &mut state, 1, "headless_1", "ValakasHero", kx, ky, kz, 0);
        let talk_html = seven_signs_dungeon_html(8_540).expect("Klein 8540 dialog");
        assert!(talk_html.contains("gatekeeper-teleport valakas"));
        assert!(talk_html.contains("html 8540-quest"));
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 8_540,
            object_id: klein_obj,
            name: "Klein".to_string(),
            title: String::new(),
        });
        let html_of = |pkts: &[Vec<u8>]| -> String {
            pkts.iter().find_map(|p| {
                if p.first() == Some(&0x0f) {
                    let mut r = PacketReader::new(p);
                    let _ = r.read_d();
                    r.read_s().ok()
                } else {
                    None
                }
            }).unwrap_or_default()
        };

        // 1. Negative: missing Floating Stone (7267).
        let mut out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport valakas", &mut out);
        let pkts = packets_for(&out, 1);
        assert!(html_of(&pkts).contains("Floating Stone"), "expected Floating Stone refusal");
        assert!(pkts.iter().all(|p| p[0] != 0x28));

        // Grant Floating Stone (7267).
        runtime
            .store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                crate::persistence::AddItemSpec {
                    self_id: 7267,
                    name: "Floating Stone".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();

        let stone_count = |runtime: &GameRuntime, cid: i64, sid: u32| -> i64 {
            runtime
                .store
                .lock()
                .unwrap()
                .character_by_id(cid)
                .map(|ch| ch.items.iter().filter(|it| it.self_id == sid).map(|it| it.amount).sum())
                .unwrap_or(0)
        };

        // 2. Negative: Valakas absent / corpse (dead == true) / suppressed blocks entry and preserves Floating Stone.
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport valakas", &mut out);
        let locked_pkts = packets_for(&out, 1);
        assert!(html_of(&locked_pkts).contains("slumbering"));
        assert!(locked_pkts.iter().all(|p| p[0] != 0x28));
        assert_eq!(stone_count(&runtime, char_id, 7267), 1, "Floating Stone must remain when Valakas absent");

        let val_obj = spawn_npc_in_world(&runtime.world_data, &mut state, l2_world_data::spawn::VALAKAS_SELF_ID, 212_852, -114_842, -1_632);
        state.npc_world.npcs.get_mut(&val_obj).unwrap().dead = true;
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport valakas", &mut out);
        let corpse_pkts = packets_for(&out, 1);
        assert!(html_of(&corpse_pkts).contains("slumbering"), "corpse-window Valakas must refuse lair entry");
        assert!(corpse_pkts.iter().all(|p| p[0] != 0x28), "corpse-window Valakas must block teleport");
        assert_eq!(stone_count(&runtime, char_id, 7267), 1, "Floating Stone must remain during corpse window");
        state.npc_world.npcs.get_mut(&val_obj).unwrap().dead = false;

        state.npc_world.suppressed_boss_spawns.insert(l2_world_data::spawn::VALAKAS_SELF_ID);
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport valakas", &mut out);
        let supp_pkts = packets_for(&out, 1);
        assert!(html_of(&supp_pkts).contains("slumbering"));
        assert!(supp_pkts.iter().all(|p| p[0] != 0x28));
        assert_eq!(stone_count(&runtime, char_id, 7267), 1, "Floating Stone must remain when Valakas suppressed");
        state.npc_world.suppressed_boss_spawns.remove(&l2_world_data::spawn::VALAKAS_SELF_ID);
        assert!(state.npc_world.npcs.contains_key(&val_obj));

        // 3. Negative: karma > 0 preserves Floating Stone.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 50;
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport valakas", &mut out);
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28));
        assert_eq!(stone_count(&runtime, char_id, 7267), 1, "Floating Stone must remain when karma blocks entry");
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 0;

        // 4. Positive control: alive Valakas + Floating Stone + 0 karma + nearby Klein -> consumes 1 stone & teleports.
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport valakas", &mut out);
        let pos_pkts = packets_for(&out, 1);
        assert!(pos_pkts.iter().any(|p| p[0] == 0x1b), "expected ItemsList (0x1b) refresh after Floating Stone consumption");
        let tp = pos_pkts
            .into_iter()
            .find(|p| p[0] == 0x28)
            .expect("expected TeleportToLocation (0x28) into Valakas' Lair");
        let mut r = PacketReader::new(&tp);
        let _oid = r.read_d().unwrap();
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()), (212_552, -114_842, -1_632));
        assert_eq!(stone_count(&runtime, char_id, 7267), 0, "Floating Stone must be consumed (1 -> 0) on entry");
    }

    #[test]
    fn teleport_drains_known_ch_doors_and_cancels_active_trade() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = add_player_in_world(&runtime, &mut state, 1, "headless_1", "DoorTp1", 83_500, 145_400, -3_360, 0);
        let p2 = add_player_in_world(&runtime, &mut state, 2, "headless_2", "DoorTp2", 83_520, 145_400, -3_360, 0);
        let door_oid = 600_044u32;
        state.npc_world.clan_hall_doors.insert(
            door_oid,
            super::super::clan_hall::ClanHallDoorState {
                object_id: door_oid,
                door_id: 22_220_012,
                hall_id: Some(44),
                x: 83_618.0,
                y: 145_382.0,
                z: -3_360.0,
                max_hp: 126_600,
                open: false,
            },
        );
        let mut init_out = Vec::new();
        refresh_all_aoi(&mut state, runtime.opts.aoi_radius, runtime.opts.show_monster_level, &mut init_out);
        assert!(state.sessions[&1].known_ch_doors.contains(&door_oid));
        state.sessions.get_mut(&1).unwrap().active_trade = Some(super::super::trade::ActiveTrade {
            partner_char_id: p2,
            items: Vec::new(),
            confirmed: false,
        });
        state.sessions.get_mut(&2).unwrap().active_trade = Some(super::super::trade::ActiveTrade {
            partner_char_id: p1,
            items: Vec::new(),
            confirmed: false,
        });

        // Short-range teleport staying well within AOI of Giran CH door 22220012.
        let mut out = Vec::new();
        let ok = teleport_to_with_deps(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            83_600,
            145_400,
            -3_360,
            0,
            false,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut out,
        );
        assert!(ok);
        assert!(state.sessions[&1].active_trade.is_none(), "teleported player trade must clear");
        assert!(state.sessions[&2].active_trade.is_none(), "partner trade must clear on teleport");
        assert!(state.sessions[&1].known_ch_doors.contains(&door_oid), "CH door must be re-added after AOI refresh");
        let p1_pkts = packets_for(&out, 1);
        let p2_pkts = packets_for(&out, 2);
        assert!(
            p1_pkts.iter().any(|b| b.len() >= 5 && b[0] == 0x12 && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == door_oid as i32),
            "short-range teleport must emit DeleteObject (0x12) for previously known CH door"
        );
        assert!(
            p1_pkts.iter().any(|b| b.len() >= 9 && b[0] == 0x4c && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == door_oid as i32),
            "short-range teleport must re-emit DoorInfo (0x4c) for CH door at destination"
        );
        assert!(
            p2_pkts.iter().any(|b| b.len() >= 5 && b[0] == 0x22 && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == 0),
            "trade partner must receive TradeDone(false) (0x22)"
        );
    }
}
