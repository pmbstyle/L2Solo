//! C4 regional restart destination rules (`RestartPoint(0)` town and chaotic
//! PK respawn).
//!
//! Pure-safe port of the pre-cutover `src/GameServer/World/TownRespawn.js` at
//! commit `b7df731ac2c00d773611f4e354ed4615398aa414`. The tables are the C4 L2J
//! `mapRegions` / `restartPoints` / `zone_respawn` data transcribed by that
//! module: 16 towns, 121 map-region cells, three respawn-zone polygons, one
//! Z-aware dungeon override and 235 `isChaotic="true"` points across 16
//! groups.
//!
//! Selection flow (`Network/Request/RestartPoint.js` -> `TownRespawn.restartCoords`):
//! * any karma (`Karma.closesTowns(karma)` = `karma > 0`) selects a chaotic point
//!   outside town, falling back to the town gatekeeper when the region group has
//!   no chaotic points;
//! * otherwise the C4 regional town gatekeeper is selected: map cell
//!   `(x >> 15) + 20`, `(y >> 15) + 18` -> dungeon override -> respawn-zone
//!   polygon -> region group -> nearest town by squared XY distance -> Floran
//!   override to Dion -> gatekeeper offset `(50, 0)`.
//!
//! The table mapping and selection invariants are modelled in Lean
//! (`C4Spec.Restart`); f64 polygon/nearest-distance and RNG selection remain
//! oracle-tested (`oracle-vectors/restart-destination.json`).
//!
//! The `REGION_GROUPS` / `regionGroups` table here (and in the audit vector) is
//! the resolved 121-cell `CELL_TO_GROUP` map restructured as group -> cells, not
//! a literal copy of the JS `REGION_GROUPS` source object: that source lists
//! cell `19_16` under both `orc_village` and `rune_town`, and JavaScript
//! `Object.fromEntries` keeps the last write (`rune_town`). `crossCheck`
//! therefore compares the resolved `TownRespawn.regionIndex.cells` map (the raw
//! `REGION_GROUPS` object is not exported), not the raw source lists.
//!
//! Native hot-world snapshots store coordinates as `f32`; `restart_lookup_coord`
//! rounds them to the integer lookup coordinate (half away from zero, matching
//! the native `f64_to_i32` helper) before the map-cell lookup. JS actor positions
//! are already integer movement positions, so a native snapshot within half a
//! unit of a map-cell boundary can round into the adjacent cell (documented
//! caveat, unit-tested at the 32767/32768 boundary).

/// Gatekeeper respawn offset (`GATEKEEPER_RESPAWN_OFFSET`): the destination is
/// deliberately fixed near the town gatekeeper rather than randomized.
pub const GATEKEEPER_RESPAWN_OFFSET_X: i32 = 50;
pub const GATEKEEPER_RESPAWN_OFFSET_Y: i32 = 0;

/// `Revive` delay-0 stand-up SocialAction id sent by `RestartPoint`
/// (`Revive.js` -> `socialAction(id, 9)`).
pub const REVIVE_SOCIAL_ACTION_ID: i32 = 9;

/// `TownRespawn` town coordinates and optional respawn-town override.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestartTown {
    pub key: &'static str,
    pub name: &'static str,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub respawn_town: Option<&'static str>,
}

/// A restart region group and its `"<mapX>_<mapY>"` cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionGroupDef {
    pub group: &'static str,
    pub cells: &'static [&'static str],
}

/// A C4 respawn-zone polygon (`RESPAWN_ZONES`) overriding the cell table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RespawnZoneDef {
    pub group: &'static str,
    pub points: &'static [(i32, i32)],
}

/// A Z-aware dungeon override (`DUNGEON_REGION_OVERRIDES`) for map cells that
/// hold both an overworld region and a dungeon far below it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DungeonRegionOverride {
    pub cell: &'static str,
    pub below_z: i32,
    pub group: &'static str,
}

/// A chaotic PK restart point table for one region group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChaoticRespawnDef {
    pub group: &'static str,
    pub points: &'static [(i32, i32, i32)],
}

/// A resolved restart destination (`TownRespawn` `{ locX, locY, locZ }`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestartDestination {
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
}

/// The 16 C4 restart towns in `TownRespawn.js` `TOWNS` insertion order. The
/// order is significant: `closest_town` keeps the earlier entry on an XY
/// distance tie, matching the JS `reduce`. `respawn_town` encodes the Floran
/// Village -> Dion restart override (`zone_respawn.txt`).
pub const TOWNS: &[RestartTown] = &[
    RestartTown {
        key: "aden_town",
        name: "Aden",
        loc_x: 146737,
        loc_y: 25807,
        loc_z: -2008,
        respawn_town: None,
    },
    RestartTown {
        key: "de_village",
        name: "Dark Elven Village",
        loc_x: 9670,
        loc_y: 15537,
        loc_z: -4576,
        respawn_town: None,
    },
    RestartTown {
        key: "dion_town",
        name: "Dion",
        loc_x: 15631,
        loc_y: 142885,
        loc_z: -2704,
        respawn_town: None,
    },
    RestartTown {
        key: "dwarven_village",
        name: "Dwarven Village",
        loc_x: 115072,
        loc_y: -178176,
        loc_z: -880,
        respawn_town: None,
    },
    RestartTown {
        key: "elven_village",
        name: "Elven Village",
        loc_x: 46926,
        loc_y: 51511,
        loc_z: -2976,
        respawn_town: None,
    },
    RestartTown {
        key: "floran_village",
        name: "Floran Village",
        loc_x: 17144,
        loc_y: 170156,
        loc_z: -3504,
        respawn_town: Some("dion_town"),
    },
    RestartTown {
        key: "giran_town",
        name: "Giran",
        loc_x: 83396,
        loc_y: 147904,
        loc_z: -3400,
        respawn_town: None,
    },
    RestartTown {
        key: "gludin_village",
        name: "Gludin",
        loc_x: -80752,
        loc_y: 149776,
        loc_z: -3040,
        respawn_town: None,
    },
    RestartTown {
        key: "gludio_town",
        name: "Gludio",
        loc_x: -12736,
        loc_y: 122816,
        loc_z: -3112,
        respawn_town: None,
    },
    RestartTown {
        key: "goddard_town",
        name: "Goddard",
        loc_x: 147966,
        loc_y: -55228,
        loc_z: -2728,
        respawn_town: None,
    },
    RestartTown {
        key: "hunters_village",
        name: "Hunter's Village",
        loc_x: 117129,
        loc_y: 76917,
        loc_z: -2688,
        respawn_town: None,
    },
    RestartTown {
        key: "innadril_town",
        name: "Heine",
        loc_x: 111386,
        loc_y: 219413,
        loc_z: -3544,
        respawn_town: None,
    },
    RestartTown {
        key: "orc_village",
        name: "Orc Village",
        loc_x: -45264,
        loc_y: -112512,
        loc_z: -256,
        respawn_town: None,
    },
    RestartTown {
        key: "oren_town",
        name: "Oren",
        loc_x: 82992,
        loc_y: 53171,
        loc_z: -1496,
        respawn_town: None,
    },
    RestartTown {
        key: "rune_town",
        name: "Rune",
        loc_x: 43824,
        loc_y: -47664,
        loc_z: -792,
        respawn_town: None,
    },
    RestartTown {
        key: "ti_village",
        name: "Talking Island",
        loc_x: -84108,
        loc_y: 244604,
        loc_z: -3728,
        respawn_town: None,
    },
];

/// Resolved C4 map-region cells grouped per restart town: the 121-cell
/// `CELL_TO_GROUP` map restructured as group -> cells. This is **not** the
/// literal JS `REGION_GROUPS` source object (which lists `19_16` under both
/// `orc_village` and `rune_town`); the resolved map keeps `rune_town` (JS
/// `Object.fromEntries` last write) and is what `TownRespawn.regionIndex.cells`
/// exports. A cell is `"<mapX>_<mapY>"` where `mapX = (x >> 15) + 20` and
/// `mapY = (y >> 15) + 18`.
pub const REGION_GROUPS: &[RegionGroupDef] = &[
    RegionGroupDef {
        group: "aden_town",
        cells: &[
            "23_18", "24_17", "24_18", "25_17", "25_18", "25_19", "24_19",
        ],
    },
    RegionGroupDef {
        group: "de_village",
        cells: &[
            "20_18", "19_18", "19_19", "18_19", "18_18", "18_20", "17_19",
        ],
    },
    RegionGroupDef {
        group: "dion_town",
        cells: &["18_10", "20_21", "20_22", "21_21", "21_22"],
    },
    RegionGroupDef {
        group: "dwarven_village",
        cells: &[
            "23_10", "23_11", "23_12", "24_10", "24_11", "24_12", "25_10", "25_11", "25_12",
        ],
    },
    RegionGroupDef {
        group: "elven_village",
        cells: &["21_19", "21_20", "20_19", "20_20"],
    },
    RegionGroupDef {
        group: "floran_village",
        cells: &["20_23"],
    },
    RegionGroupDef {
        group: "giran_town",
        cells: &[
            "21_23", "22_21", "22_22", "23_21", "23_22", "24_21", "25_21", "20_24", "21_24",
            "21_25",
        ],
    },
    RegionGroupDef {
        group: "gludin_village",
        cells: &[
            "16_20", "16_21", "16_22", "17_20", "17_21", "17_22", "17_23", "18_22", "18_23",
            "18_24", "19_24",
        ],
    },
    RegionGroupDef {
        group: "gludio_town",
        cells: &[
            "19_20", "18_21", "19_21", "19_22", "19_23", "19_26", "20_26",
        ],
    },
    RegionGroupDef {
        group: "goddard_town",
        cells: &[
            "23_16", "24_14", "24_15", "24_16", "25_14", "25_15", "25_16", "26_14",
        ],
    },
    RegionGroupDef {
        group: "hunters_village",
        cells: &["20_10", "23_20", "23_19", "24_20", "25_20"],
    },
    RegionGroupDef {
        group: "innadril_town",
        cells: &[
            "22_23", "22_24", "22_25", "23_23", "23_24", "23_25", "24_23",
        ],
    },
    RegionGroupDef {
        group: "orc_village",
        cells: &[
            "18_14", "19_13", "19_14", "19_15", "20_13", "20_14", "20_15", "16_10",
        ],
    },
    RegionGroupDef {
        group: "rune_town",
        cells: &[
            "19_16", "21_15", "21_16", "21_17", "22_15", "22_16", "23_15", "16_11", "17_10",
            "17_11", "19_17", "20_16", "20_17", "15_10", "15_11", "15_12",
        ],
    },
    RegionGroupDef {
        group: "oren_town",
        cells: &[
            "19_10", "21_18", "22_20", "22_19", "22_18", "22_17", "23_17",
        ],
    },
    RegionGroupDef {
        group: "ti_village",
        cells: &[
            "15_23", "15_24", "15_25", "16_23", "16_24", "16_25", "17_24", "17_25", "18_25",
        ],
    },
];

/// `RESPAWN_ZONES` XY polygons checked before the map-cell table.
pub const RESPAWN_ZONES: &[RespawnZoneDef] = &[
    RespawnZoneDef {
        group: "oren_town",
        points: &[
            (117258, -17696),
            (111573, -6727),
            (104357, -204),
            (98363, -186),
            (98372, -24720),
        ],
    },
    RespawnZoneDef {
        group: "goddard_town",
        points: &[
            (97820, -33007),
            (130600, -33101),
            (131029, -19205),
            (114478, -17118),
            (113183, -18971),
            (97723, -24594),
        ],
    },
    RespawnZoneDef {
        group: "aden_town",
        points: &[
            (130704, -21362),
            (130886, -209),
            (112747, -173),
            (108637, -3399),
            (115372, -13695),
        ],
    },
];

/// Z-aware dungeon overrides applied before the overworld cell lookup.
pub const DUNGEON_REGION_OVERRIDES: &[DungeonRegionOverride] = &[DungeonRegionOverride {
    cell: "21_25",
    below_z: -3790,
    group: "ti_village",
}];

/// `CHAOTIC_RESPAWNS`: per-group PK restart points from C4 `restartPoints.xml`
/// `isChaotic="true"` (fixed XYZ; selection uses the array order).
pub const CHAOTIC_RESPAWNS: &[ChaoticRespawnDef] = &[
    ChaoticRespawnDef {
        group: "giran_town",
        points: &[
            (74450, 144238, -3730),
            (74209, 142395, -3730),
            (77279, 145045, -3630),
            (74809, 146119, -3600),
            (75006, 143520, -3700),
            (81347, 140579, -3520),
            (79543, 142050, -3500),
            (86223, 140993, -3400),
            (78692, 154573, -3450),
            (77870, 156209, -3430),
            (79832, 154009, -3500),
            (75501, 147178, -3530),
        ],
    },
    ChaoticRespawnDef {
        group: "de_village",
        points: &[
            (3040, 24240, -3700),
            (1184, 21856, -3240),
            (3760, 25136, -3700),
            (672, 20096, -3350),
            (1248, 14512, -3180),
            (-8176, 23120, -3450),
            (-10208, 25408, -3560),
            (-11456, 23936, -3700),
            (-9632, 22624, -3650),
            (-5776, 22080, -3510),
            (2224, 11936, -3050),
            (1744, 8640, -3250),
            (2784, 7872, -3110),
            (3216, 10128, -2980),
            (3584, 6976, -3020),
            (-10768, 21952, -3600),
            (-11360, 22688, -3600),
            (-12784, 23232, -3630),
            (-13632, 21872, -3620),
            (-11984, 21232, -3600),
        ],
    },
    ChaoticRespawnDef {
        group: "ti_village",
        points: &[
            (-79411, 240677, -3450),
            (-80480, 242640, -3690),
            (-80336, 244656, -3680),
            (-82464, 247248, -3570),
            (-89522, 241696, -3530),
            (-87056, 237952, -3580),
            (-89536, 240336, -3560),
            (-88208, 241360, -3560),
            (-85328, 238080, -3660),
            (-89760, 237408, -3660),
            (-92976, 240560, -3380),
            (-94448, 240944, -3300),
            (-93552, 245296, -3530),
            (-91584, 238480, -3650),
            (-88720, 238976, -3650),
            (-91760, 243664, -3440),
            (-81680, 249696, -3630),
            (-83808, 251264, -3630),
            (-83328, 238304, -3700),
            (-91296, 236272, -3690),
        ],
    },
    ChaoticRespawnDef {
        group: "elven_village",
        points: &[
            (40720, 56064, -3580),
            (39760, 55040, -3410),
            (43152, 55920, -3620),
            (44192, 56960, -3580),
            (39328, 56256, -3580),
            (40448, 57744, -3600),
            (38080, 52048, -3500),
            (38784, 51824, -3470),
            (37088, 51248, -3400),
            (37952, 49680, -3480),
            (38848, 47072, -3580),
            (36688, 49856, -3440),
            (36096, 46544, -3680),
            (37200, 45232, -3600),
            (50128, 55472, -3410),
            (51856, 54432, -3320),
            (53136, 54592, -3420),
            (51824, 58624, -3400),
            (51232, 59216, -3320),
            (49808, 56240, -3430),
        ],
    },
    ChaoticRespawnDef {
        group: "orc_village",
        points: &[
            (-43552, -121488, -233),
            (-42560, -121344, -188),
            (-41536, -122960, -308),
            (-40464, -122752, -364),
            (-45568, -107296, -516),
            (-46512, -106032, -700),
            (-44304, -105888, -1156),
            (-43728, -106688, -1304),
            (-40000, -109200, -1736),
            (-39792, -110832, -1860),
            (-39136, -112688, -1844),
            (-37888, -112608, -1772),
        ],
    },
    ChaoticRespawnDef {
        group: "gludin_village",
        points: &[
            (-81616, 157104, -3150),
            (-80688, 157216, -3150),
            (-79568, 156960, -3150),
            (-78800, 157744, -3150),
            (-80448, 157968, -3130),
            (-81712, 159536, -3230),
            (-79744, 160592, -3330),
            (-79584, 159408, -3180),
            (-74016, 150656, -2800),
            (-72720, 149632, -2780),
            (-75904, 162000, -3300),
            (-75488, 161472, -3250),
            (-74688, 160736, -3200),
            (-74352, 161488, -3250),
            (-76656, 160768, -3280),
            (-77472, 160960, -3470),
            (-77776, 158752, -3270),
            (-80448, 161488, -3420),
            (-75440, 162672, -3350),
            (-81760, 161248, -3200),
        ],
    },
    ChaoticRespawnDef {
        group: "dwarven_village",
        points: &[
            (118160, -179328, -1578),
            (119024, -180208, -2180),
            (119728, -180912, -2649),
            (119776, -181968, -2948),
            (119392, -183968, -3125),
            (119520, -184928, -3196),
            (119568, -186016, -3220),
            (119984, -187312, -3260),
            (119632, -188352, -3260),
            (119264, -188736, -3203),
            (118656, -187760, -2828),
        ],
    },
    ChaoticRespawnDef {
        group: "gludio_town",
        points: &[
            (-17280, 125392, -3120),
            (-16128, 126944, -3120),
            (-14464, 128288, -3250),
            (-13040, 128768, -3350),
            (-15600, 127904, -3150),
            (-16128, 128592, -3230),
            (-15632, 129456, -3400),
            (-16960, 127696, -3200),
            (-17632, 126320, -3150),
            (-18704, 124960, -3100),
            (-17760, 121888, -3140),
            (-17472, 122752, -3100),
            (-18720, 124080, -3130),
            (-19008, 122432, -3200),
            (-20048, 122432, -3280),
            (-19008, 126160, -3250),
            (-18480, 127184, -3300),
            (-19664, 125440, -3180),
            (-20176, 124512, -3350),
            (-19040, 121632, -3200),
        ],
    },
    ChaoticRespawnDef {
        group: "dion_town",
        points: &[
            (17555, 170393, -3400),
            (17699, 170153, -3400),
            (17315, 170041, -3400),
            (17283, 170329, -3400),
            (17536, 170505, -3400),
            (17299, 170341, -3400),
            (17085, 170170, -3400),
            (17421, 169993, -3400),
            (17820, 170054, -3400),
            (18054, 170263, -3400),
            (17931, 170381, -3400),
        ],
    },
    ChaoticRespawnDef {
        group: "floran_village",
        points: &[
            (17555, 170393, -3451),
            (17699, 170153, -3451),
            (17315, 170041, -3451),
            (17283, 170329, -3451),
            (17536, 170505, -3451),
            (17299, 170341, -3451),
            (17085, 170170, -3451),
            (17421, 169993, -3451),
            (17820, 170054, -3451),
            (18054, 170263, -3451),
            (17931, 170381, -3451),
        ],
    },
    ChaoticRespawnDef {
        group: "oren_town",
        points: &[
            (76576, 50151, -3200),
            (77310, 50317, -3160),
            (77250, 51285, -3160),
            (78811, 51106, -3160),
            (75755, 51372, -3250),
            (75613, 52504, -3200),
            (74459, 52441, -3260),
            (74467, 53354, -3200),
            (73600, 53918, -3170),
            (71102, 57875, -3330),
            (70052, 59300, -3580),
            (70420, 57480, -3480),
            (75474, 60125, -2730),
            (74880, 60818, -2820),
            (88011, 56589, -3560),
            (91239, 53120, -3430),
            (81785, 46306, -3160),
            (80708, 44609, -3120),
            (70139, 55885, -3550),
            (80236, 45675, -3150),
        ],
    },
    ChaoticRespawnDef {
        group: "hunters_village",
        points: &[
            (122098, 70373, -2864),
            (118674, 71218, -2743),
            (118040, 67175, -2905),
            (119300, 70660, -2850),
            (118851, 70566, -2800),
            (112655, 70976, -3122),
            (119712, 66376, -2960),
            (107511, 82890, -2515),
            (105702, 82773, -2803),
            (104257, 82194, -2581),
            (104474, 81109, -2651),
        ],
    },
    ChaoticRespawnDef {
        group: "aden_town",
        points: &[
            (136398, 28901, -3582),
            (137292, 28485, -3290),
            (155925, 28554, -3164),
            (157608, 23866, -3760),
            (157463, 28770, -3371),
            (159348, 28561, -3400),
            (160236, 14119, -3892),
            (156764, 13774, -3960),
            (161426, 23055, -3670),
            (136380, 21899, -3647),
            (137708, 15640, -3800),
            (136629, 28127, -3258),
        ],
    },
    ChaoticRespawnDef {
        group: "goddard_town",
        points: &[
            (142656, -55008, -3024),
            (142832, -55680, -3462),
            (143152, -56368, -3456),
            (145344, -59472, -3344),
            (145872, -59744, -3328),
            (150304, -59800, -3504),
            (152080, -56576, -3415),
            (142880, -56992, -3418),
            (144544, -58976, -3440),
            (146688, -60048, -3447),
            (146000, -60704, -3450),
            (145248, -60064, -3440),
            (144368, -59616, -3512),
            (143536, -57456, -3424),
            (150576, -59024, -3488),
            (149680, -59600, -3440),
            (149360, -60576, -3520),
        ],
    },
    ChaoticRespawnDef {
        group: "rune_town",
        points: &[
            (42640, -54496, -2310),
            (38304, -55440, -1136),
            (40192, -57600, -2343),
            (38400, -56832, -992),
            (35632, -54800, -1744),
            (37152, -56272, -272),
            (43936, -56480, -3627),
            (39440, -60080, -2870),
            (41376, -55376, -1488),
            (41920, -57760, -2392),
            (42496, -58192, -3264),
            (40784, -59888, -2600),
        ],
    },
    ChaoticRespawnDef {
        group: "innadril_town",
        points: &[
            (117872, 225536, -3200),
            (118064, 225648, -3200),
            (101696, 221808, -3520),
            (101552, 221568, -3520),
            (100784, 218272, -3420),
            (100928, 218560, -3420),
        ],
    },
];

/// The 16 C4 restart towns and their coordinates.
pub fn towns() -> &'static [RestartTown] {
    TOWNS
}

/// Looks up a town by its `TownRespawn.js` key (`giran_town`, `ti_village`...).
pub fn town(key: &str) -> Option<&'static RestartTown> {
    TOWNS.iter().find(|town| town.key == key)
}

/// The region-group cell table (`REGION_GROUPS`).
pub fn region_groups() -> &'static [RegionGroupDef] {
    REGION_GROUPS
}

/// The respawn-zone polygons (`RESPAWN_ZONES`) in lookup order.
pub fn respawn_zones() -> &'static [RespawnZoneDef] {
    RESPAWN_ZONES
}

/// The Z-aware dungeon overrides (`DUNGEON_REGION_OVERRIDES`) in lookup order.
pub fn dungeon_overrides() -> &'static [DungeonRegionOverride] {
    DUNGEON_REGION_OVERRIDES
}

/// Chaotic PK points for one region group, or `None` when the group is unknown.
pub fn chaotic_respawn_points(group: &str) -> Option<&'static [(i32, i32, i32)]> {
    CHAOTIC_RESPAWNS
        .iter()
        .find(|entry| entry.group == group)
        .map(|entry| entry.points)
}

/// `CELL_TO_GROUP[cell]`: the region group mapped to a `"<mapX>_<mapY>"` cell.
pub fn cell_group(cell: &str) -> Option<&'static str> {
    REGION_GROUPS
        .iter()
        .find_map(|entry| entry.cells.contains(&cell).then_some(entry.group))
}

/// The C4 map cell key `<mapX>_<mapY>` for a world coordinate:
/// `mapX = (x >> 15) + 20`, `mapY = (y >> 15) + 18`.
pub fn region_cell(loc_x: i32, loc_y: i32) -> String {
    format!("{}_{}", (loc_x >> 15) + 20, (loc_y >> 15) + 18)
}

/// Rounds a native hot-world snapshot coordinate to the integer coordinate used
/// for the `TownRespawn` region lookup (`f64::round`, half away from zero,
/// saturating; non-finite -> 0), matching the native `f64_to_i32` helper. JS
/// actor positions are integer movement positions, so this has no fractional
/// JS counterpart: a native snapshot within half a unit of a map-cell boundary
/// can round into the adjacent cell (documented caveat).
pub fn restart_lookup_coord(value: f64) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    value
        .round()
        .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

/// `Karma.closesTowns`: any positive karma keeps the character out of towns.
pub fn closes_towns(karma: i32) -> bool {
    karma > 0
}

/// Point-in-polygon test matching `TownRespawn.isInsidePolygon` ray casting.
fn is_inside_polygon(loc_x: i32, loc_y: i32, points: &[(i32, i32)]) -> bool {
    let x = f64::from(loc_x);
    let y = f64::from(loc_y);
    let mut inside = false;
    let mut previous = points.len().wrapping_sub(1);
    for (index, &(px, py)) in points.iter().enumerate() {
        let (previous_x, previous_y) = points[previous];
        let crosses = (f64::from(py) > y) != (f64::from(previous_y) > y);
        if crosses
            && x < (f64::from(previous_x) - f64::from(px)) * (y - f64::from(py))
                / (f64::from(previous_y) - f64::from(py))
                + f64::from(px)
        {
            inside = !inside;
        }
        previous = index;
    }
    inside
}

/// `TownRespawn.getRegionGroup`: dungeon override, then respawn-zone polygon,
/// then the map-cell table. `loc_z = None` means a non-finite/missing Z, which
/// cannot trigger the Z-aware dungeon override.
pub fn region_group(loc_x: i32, loc_y: i32, loc_z: Option<i32>) -> Option<&'static str> {
    let cell = region_cell(loc_x, loc_y);
    if let Some(z) = loc_z {
        if let Some(over) = DUNGEON_REGION_OVERRIDES
            .iter()
            .find(|over| over.cell == cell && z < over.below_z)
        {
            return Some(over.group);
        }
    }
    if let Some(zone) = RESPAWN_ZONES
        .iter()
        .find(|zone| is_inside_polygon(loc_x, loc_y, zone.points))
    {
        return Some(zone.group);
    }
    cell_group(&cell)
}

fn squared_distance(town: &RestartTown, loc_x: i32, loc_y: i32) -> f64 {
    let dx = f64::from(town.loc_x) - f64::from(loc_x);
    let dy = f64::from(town.loc_y) - f64::from(loc_y);
    dx * dx + dy * dy
}

/// `TownRespawn.getClosestTown`: the mapped regional town, else the nearest
/// town by squared XY distance. Ties keep the earlier `TOWNS` entry (JS
/// strict `<` in the `reduce`).
pub fn closest_town(loc_x: i32, loc_y: i32, loc_z: Option<i32>) -> &'static RestartTown {
    if let Some(group) = region_group(loc_x, loc_y, loc_z) {
        if let Some(town) = town(group) {
            return town;
        }
    }
    let mut closest = &TOWNS[0];
    let mut closest_distance = squared_distance(closest, loc_x, loc_y);
    for town in &TOWNS[1..] {
        let distance = squared_distance(town, loc_x, loc_y);
        if distance < closest_distance {
            closest = town;
            closest_distance = distance;
        }
    }
    closest
}

/// `TownRespawn.getRespawnCoords`: the regional (or nearest) town plus the
/// fixed gatekeeper offset. Floran Village resolves to Dion through
/// `respawn_town`.
pub fn respawn_coords(loc_x: i32, loc_y: i32, loc_z: Option<i32>) -> RestartDestination {
    let closest = closest_town(loc_x, loc_y, loc_z);
    let town = closest.respawn_town.and_then(town).unwrap_or(closest);
    RestartDestination {
        loc_x: town.loc_x + GATEKEEPER_RESPAWN_OFFSET_X,
        loc_y: town.loc_y + GATEKEEPER_RESPAWN_OFFSET_Y,
        loc_z: town.loc_z,
    }
}

/// Chaotic point index: `min(count - 1, floor(roll * count))` for an RNG roll
/// in `[0, 1)`. Out-of-range or non-finite rolls are clamped for safety; the
/// reference only ever passes `Math.random()`. `count == 0` returns `0` (the
/// caller falls back to the town respawn before indexing).
pub fn chaotic_index(point_count: usize, rng_roll: f64) -> usize {
    if point_count == 0 {
        return 0;
    }
    let raw = (rng_roll * point_count as f64).floor();
    if !raw.is_finite() {
        return 0;
    }
    raw.clamp(0.0, (point_count - 1) as f64) as usize
}

/// `TownRespawn.getChaoticRespawnCoords`: the region group's chaotic PK point
/// selected by `rng_roll`, or the ordinary town respawn when the group (or its
/// chaotic table) is absent.
pub fn chaotic_respawn_coords(
    loc_x: i32,
    loc_y: i32,
    loc_z: Option<i32>,
    rng_roll: f64,
) -> RestartDestination {
    let Some(points) = region_group(loc_x, loc_y, loc_z).and_then(chaotic_respawn_points) else {
        return respawn_coords(loc_x, loc_y, loc_z);
    };
    if points.is_empty() {
        return respawn_coords(loc_x, loc_y, loc_z);
    }
    let (x, y, z) = points[chaotic_index(points.len(), rng_roll)];
    RestartDestination {
        loc_x: x,
        loc_y: y,
        loc_z: z,
    }
}

/// `TownRespawn.restartCoords`: chaotic PK point for any positive karma, else
/// the regional town gatekeeper.
pub fn restart_coords(
    loc_x: i32,
    loc_y: i32,
    loc_z: Option<i32>,
    karma: i32,
    rng_roll: f64,
) -> RestartDestination {
    if closes_towns(karma) {
        chaotic_respawn_coords(loc_x, loc_y, loc_z, rng_roll)
    } else {
        respawn_coords(loc_x, loc_y, loc_z)
    }
}

/// Whether `restart_coords` consumes one RNG draw for this position/karma.
/// Mirrors JS: the chaotic branch calls `Math.random()` only when the region
/// group has a non-empty chaotic table; otherwise it falls back to town.
pub fn restart_needs_roll(loc_x: i32, loc_y: i32, loc_z: Option<i32>, karma: i32) -> bool {
    closes_towns(karma)
        && region_group(loc_x, loc_y, loc_z)
            .and_then(chaotic_respawn_points)
            .is_some_and(|points| !points.is_empty())
}

/// `Formulas.respawnHp`: `max(1, round(maxHp * 0.7))` (`Number(maxHp) || 0`
/// for non-finite/zero input, then JS `Math.round`).
pub fn respawn_hp(max_hp: f64) -> i32 {
    let raw = if max_hp.is_finite() { max_hp } else { 0.0 };
    (raw * 0.7).round().max(1.0) as i32
}

/// Outcome of evaluating a C4 `RestartPoint` location request (`restart.location_flags`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestartLocationOutcome {
    pub accepted: bool,
    pub action: Option<&'static str>,
    pub destination: Option<&'static str>,
    pub reason: Option<&'static str>,
    pub follow_companions: Option<bool>,
    pub die_clan_hall: bool,
    pub die_castle: bool,
    pub die_headquarters: bool,
    pub release_arena: bool,
}

/// Evaluates a C4 `RestartPoint` location selection and `Die` flag resolution.
/// Follows `C4Spec/WorldRules.lean`: `die_clan_hall = !siege && hall`, and
/// `location` availability is validated before applying an arena override.
#[allow(clippy::too_many_arguments)]
pub fn resolve_restart_location(
    location: i32,
    siege: bool,
    hall: bool,
    castle: bool,
    hq: bool,
    arena_death: bool,
    duel: bool,
    siege_town: bool,
) -> RestartLocationOutcome {
    let die_clan_hall = !siege && hall;
    let reject = RestartLocationOutcome {
        accepted: false,
        action: Some("ActionFailed"),
        destination: None,
        reason: None,
        follow_companions: None,
        die_clan_hall,
        die_castle: castle,
        die_headquarters: hq,
        release_arena: false,
    };
    let accept = |destination: &'static str,
                  reason: &'static str,
                  follow_companions: bool,
                  release_arena: bool| RestartLocationOutcome {
        accepted: true,
        action: None,
        destination: Some(destination),
        reason: Some(reason),
        follow_companions: Some(follow_companions),
        die_clan_hall,
        die_castle: castle,
        die_headquarters: hq,
        release_arena,
    };
    let available = match location {
        0 => true,
        1 => !siege && hall,
        2 => castle,
        3 => hq,
        _ => false,
    };
    if !available {
        return reject;
    }
    if arena_death && duel {
        return accept("giran_arena_restart", "restart_to_town", true, true);
    }
    match location {
        0 => {
            let dest = if siege_town {
                "siege_town_restart"
            } else {
                "town_chaotic_restart"
            };
            accept(dest, "restart_to_town", true, false)
        }
        1 => accept("clan_hall_restart", "restart_to_clan_hall", true, false),
        2 => accept("castle_restart", "restart_to_town", false, false),
        3 => accept("siege_hq_restart", "restart_to_town", false, false),
        _ => reject,
    }
}

/// Actor state evaluated by recall/escape skills (`C4Spec/SkillTargets.lean:148-164`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RecallEscapeState {
    pub has_session: bool,
    pub alive: bool,
    pub private_store: bool,
    pub olympiad: bool,
    pub has_clan_hall: bool,
    pub has_castle: bool,
    pub karma: i64,
}

/// Outcome of a recall/escape skill evaluation (`skill.recall_escape`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecallEscapeOutcome {
    pub allowed: bool,
    pub destination: Option<&'static str>,
    pub reason: Option<&'static str>,
}

/// Evaluates recall/escape gating and destination (`C4Spec/SkillTargets.lean:148-164`).
#[inline]
pub fn evaluate_recall_escape(where_type: &str, s: RecallEscapeState) -> RecallEscapeOutcome {
    if !s.has_session {
        return RecallEscapeOutcome { allowed: false, destination: None, reason: Some("no_session") };
    }
    if !s.alive {
        return RecallEscapeOutcome { allowed: false, destination: None, reason: Some("dead") };
    }
    if s.private_store {
        return RecallEscapeOutcome { allowed: false, destination: None, reason: Some("private_store") };
    }
    if s.olympiad {
        return RecallEscapeOutcome { allowed: false, destination: None, reason: Some("olympiad") };
    }
    match where_type {
        "ClanHall" => {
            if s.has_clan_hall {
                RecallEscapeOutcome { allowed: true, destination: Some("clan_hall"), reason: None }
            } else {
                RecallEscapeOutcome { allowed: true, destination: Some("town"), reason: Some("no_clan_hall_fallback") }
            }
        }
        "Castle" => {
            if s.has_castle {
                RecallEscapeOutcome { allowed: true, destination: Some("castle"), reason: None }
            } else {
                RecallEscapeOutcome { allowed: true, destination: Some("town"), reason: Some("no_castle_fallback") }
            }
        }
        "Town" => RecallEscapeOutcome {
            allowed: true,
            destination: Some(if s.karma > 0 { "pk_point" } else { "town" }),
            reason: None,
        },
        _ => RecallEscapeOutcome { allowed: false, destination: None, reason: Some("teleport_where") },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn town_table_and_gatekeeper_offsets() {
        assert_eq!(towns().len(), 16);
        assert_eq!(town("ti_village").unwrap().loc_x, -84108);
        assert_eq!(
            respawn_coords(-84108, 244604, Some(-3728)),
            RestartDestination {
                loc_x: -84058,
                loc_y: 244604,
                loc_z: -3728
            }
        );
        // Floran restarts at Dion (`respawn_town`), not at the Floran village.
        assert_eq!(
            respawn_coords(17144, 170156, Some(-3504)),
            RestartDestination {
                loc_x: 15681,
                loc_y: 142885,
                loc_z: -2704
            }
        );
    }

    #[test]
    fn regional_cell_resolution_matches_known_cities() {
        // Giran town cell 22_22 -> Giran gatekeeper.
        assert_eq!(region_group(83396, 147904, Some(-3400)), Some("giran_town"));
        assert_eq!(
            respawn_coords(83396, 147904, Some(-3400)),
            RestartDestination {
                loc_x: 83446,
                loc_y: 147904,
                loc_z: -3400
            }
        );
        // Elven village cell 21_19 -> Elven Village, not the closest town of a
        // straight-line distance check elsewhere on the map.
        assert_eq!(
            region_group(46926, 51511, Some(-2976)),
            Some("elven_village")
        );
        assert_eq!(
            respawn_coords(46926, 51511, Some(-2976)),
            RestartDestination {
                loc_x: 46976,
                loc_y: 51511,
                loc_z: -2976
            }
        );
    }

    #[test]
    fn dungeon_override_cell_21_25_applies_only_below_minus_3790() {
        let x = (21 - 20) * 32768 + 1000;
        let y = (25 - 18) * 32768 + 1000;
        assert_eq!(region_cell(x, y), "21_25");
        assert_eq!(region_group(x, y, Some(-3791)), Some("ti_village"));
        assert_eq!(region_group(x, y, Some(-3790)), Some("giran_town"));
        assert_eq!(region_group(x, y, Some(0)), Some("giran_town"));
        assert_eq!(region_group(x, y, None), Some("giran_town"));
        // Elven Ruins below the overworld cell restarts at the TI gatekeeper.
        assert_eq!(
            respawn_coords(x, y, Some(-3791)),
            RestartDestination {
                loc_x: -84058,
                loc_y: 244604,
                loc_z: -3728
            }
        );
    }

    #[test]
    fn respawn_zone_polygon_overrides_map_cell() {
        // (119669, -7768) is in cell 23_17 (oren_town) but inside the Aden town
        // respawn polygon, so the zone group wins over the cell table.
        assert_eq!(cell_group("23_17"), Some("oren_town"));
        assert_eq!(region_group(119669, -7768, Some(0)), Some("aden_town"));
        assert_eq!(
            respawn_coords(119669, -7768, Some(0)),
            RestartDestination {
                loc_x: 146787,
                loc_y: 25807,
                loc_z: -2008
            }
        );
        // A point in the same cell outside every respawn zone follows the cell.
        assert_eq!(region_group(120304, -17768, Some(0)), Some("oren_town"));
    }

    #[test]
    fn nearest_town_fallback_and_tie_order() {
        assert_eq!(region_group(400000, 400000, Some(0)), None);
        let dest = respawn_coords(400000, 400000, Some(0));
        let nearest = closest_town(400000, 400000, Some(0));
        assert_eq!(dest.loc_x, nearest.loc_x + 50);
        assert_eq!(dest.loc_y, nearest.loc_y);
        assert_eq!(dest.loc_z, nearest.loc_z);
        // Exact XY tie between Dwarven Village and Orc Village in an unmapped
        // cell: the earlier TOWNS entry (Dwarven) wins, matching JS `reduce`.
        assert_eq!(region_group(34904, -145344, Some(0)), None);
        assert_eq!(closest_town(34904, -145344, Some(0)).key, "dwarven_village");
        // Tie between Dwarven Village and Rune Township: Dwarven is earlier.
        assert_eq!(closest_town(79448, -112920, Some(0)).key, "dwarven_village");
    }

    #[test]
    fn chaotic_points_select_by_roll_and_karma_gates() {
        let giran_points = chaotic_respawn_points("giran_town").unwrap();
        let (gx, gy, gz) = (83396, 147904, Some(-3400));
        assert_eq!(
            chaotic_respawn_coords(gx, gy, gz, 0.0),
            RestartDestination {
                loc_x: giran_points[0].0,
                loc_y: giran_points[0].1,
                loc_z: giran_points[0].2
            }
        );
        assert_eq!(
            chaotic_respawn_coords(gx, gy, gz, 0.5),
            RestartDestination {
                loc_x: giran_points[6].0,
                loc_y: giran_points[6].1,
                loc_z: giran_points[6].2,
            }
        );
        let last = giran_points.len() - 1;
        assert_eq!(
            chaotic_respawn_coords(gx, gy, gz, 0.999999),
            RestartDestination {
                loc_x: giran_points[last].0,
                loc_y: giran_points[last].1,
                loc_z: giran_points[last].2
            }
        );
        // karma 0 stays in town; any positive karma (1, 240) restarts chaotic.
        assert_eq!(
            restart_coords(gx, gy, gz, 0, 0.0),
            respawn_coords(gx, gy, gz)
        );
        assert_eq!(
            restart_coords(gx, gy, gz, 1, 0.0),
            chaotic_respawn_coords(gx, gy, gz, 0.0)
        );
        assert_eq!(
            restart_coords(gx, gy, gz, 240, 0.5),
            chaotic_respawn_coords(gx, gy, gz, 0.5)
        );
        assert_eq!(
            restart_coords(gx, gy, gz, -5, 0.5),
            respawn_coords(gx, gy, gz)
        );
        // An unmapped cell with karma falls back to the nearest town (no RNG draw).
        assert!(!restart_needs_roll(400000, 400000, Some(0), 240));
        assert_eq!(
            restart_coords(400000, 400000, Some(0), 240, 0.5),
            respawn_coords(400000, 400000, Some(0))
        );
        assert!(restart_needs_roll(gx, gy, gz, 1));
        assert!(!restart_needs_roll(gx, gy, gz, 0));
    }

    #[test]
    fn restart_tables_cover_all_reference_entries() {
        let cell_count: usize = region_groups().iter().map(|g| g.cells.len()).sum();
        assert_eq!(cell_count, 121);
        assert_eq!(region_groups().len(), 16);
        // The reference REGION_GROUPS lists 19_16 under both orc_village and
        // rune_town; the resolved CELL_TO_GROUP map keeps rune_town (last write).
        assert_eq!(cell_group("19_16"), Some("rune_town"));
        assert_eq!(
            region_group(
                19 * 32768 - 20 * 32768 + 1000,
                16 * 32768 - 18 * 32768 + 1000,
                Some(0)
            ),
            Some("rune_town")
        );
        assert_eq!(respawn_zones().len(), 3);
        assert_eq!(dungeon_overrides().len(), 1);
        let chaotic_points: usize = CHAOTIC_RESPAWNS.iter().map(|g| g.points.len()).sum();
        assert_eq!(CHAOTIC_RESPAWNS.len(), 16);
        assert_eq!(chaotic_points, 235);
        assert_eq!(
            CHAOTIC_RESPAWNS
                .iter()
                .find(|g| g.group == "innadril_town")
                .unwrap()
                .points
                .len(),
            6
        );
    }

    #[test]
    fn restart_lookup_coord_rounds_snapshot_coordinates() {
        assert_eq!(restart_lookup_coord(32_767.4), 32_767);
        // Half away from zero (native f64_to_i32 / f64::round, not JS Math.round).
        assert_eq!(restart_lookup_coord(32_767.5), 32_768);
        assert_eq!(restart_lookup_coord(-1.4), -1);
        assert_eq!(restart_lookup_coord(-1.5), -2);
        assert_eq!(restart_lookup_coord(f64::NAN), 0);
        assert_eq!(restart_lookup_coord(f64::INFINITY), 0);
        assert_eq!(restart_lookup_coord(f64::NEG_INFINITY), 0);
        // Fractional boundary caveat: 32767.4 stays in cell 20_18 while 32767.5
        // rounds to 32768 and resolves through cell 21_18.
        assert_eq!(region_cell(restart_lookup_coord(32_767.4), 0), "20_18");
        assert_eq!(region_cell(restart_lookup_coord(32_767.5), 0), "21_18");
    }

    #[test]
    fn respawn_hp_matches_js_round() {
        assert_eq!(respawn_hp(1.0), 1);
        assert_eq!(respawn_hp(10.0), 7);
        assert_eq!(respawn_hp(100.0), 70);
        assert_eq!(respawn_hp(101.0), 71);
        assert_eq!(respawn_hp(1000.0), 700);
        assert_eq!(respawn_hp(0.0), 1);
        assert_eq!(respawn_hp(f64::NAN), 1);
        assert_eq!(REVIVE_SOCIAL_ACTION_ID, 9);
    }

    #[test]
    fn resolve_restart_location_matches_c4_flags() {
        let ok0 = resolve_restart_location(0, false, true, true, true, false, false, false);
        assert!(ok0.accepted);
        assert_eq!(ok0.destination, Some("town_chaotic_restart"));
        assert!(!resolve_restart_location(1, true, true, false, false, false, false, false).accepted);
        let arena = resolve_restart_location(1, false, true, false, false, true, true, false);
        assert!(arena.accepted && arena.release_arena);
        assert_eq!(arena.destination, Some("giran_arena_restart"));
        let castle = resolve_restart_location(2, false, false, true, false, false, false, false);
        assert!(castle.accepted);
        assert_eq!(castle.follow_companions, Some(false));
        assert!(!resolve_restart_location(0, true, true, false, false, false, false, false).die_clan_hall);
        assert!(!resolve_restart_location(1, true, true, false, false, true, true, false).accepted);
        assert!(!resolve_restart_location(2, false, false, false, false, true, true, false).accepted);
        let ok_town = evaluate_recall_escape(
            "Town",
            RecallEscapeState { has_session: true, alive: true, ..Default::default() },
        );
        assert_eq!(ok_town, RecallEscapeOutcome { allowed: true, destination: Some("town"), reason: None });
        let ok_pk = evaluate_recall_escape(
            "Town",
            RecallEscapeState { has_session: true, alive: true, karma: 100, ..Default::default() },
        );
        assert_eq!(ok_pk.destination, Some("pk_point"));
        let ch_fb = evaluate_recall_escape(
            "ClanHall",
            RecallEscapeState { has_session: true, alive: true, has_clan_hall: false, ..Default::default() },
        );
        assert_eq!(ch_fb.reason, Some("no_clan_hall_fallback"));
        assert_eq!(
            evaluate_recall_escape("Dungeon", RecallEscapeState { has_session: true, alive: true, ..Default::default() }).reason,
            Some("teleport_where")
        );
        assert_eq!(
            evaluate_recall_escape("Town", RecallEscapeState { has_session: false, ..Default::default() }).reason,
            Some("no_session")
        );
        let arena_death = evaluate_arena_death_restart(true, false);
        assert_eq!(arena_death.destination, Some(GIRAN_ARENA_RESTART));
        assert!(arena_death.death_context_arena && arena_death.pk_drop_skipped);
        assert_eq!(arena_death.exp_loss, Some(0));
        assert_eq!(arena_death.exp_restore_percent, None);
        assert_eq!(arena_death.death_penalty_context, "arena");
        assert_eq!(arena_death.reason, "restart_to_town");
        assert_eq!(arena_death.release, "player_death");
        assert!(arena_death.pvp_flag_and_tally_suppressed);
        let non_arena = evaluate_arena_death_restart(false, true);
        assert!(!non_arena.death_context_arena && non_arena.pk_drop_skipped);
        assert_eq!(non_arena.destination, None);
        assert_eq!(non_arena.exp_loss, None);
        assert_eq!(non_arena.death_penalty_context, "siege");
        assert_eq!(
            evaluate_recall_escape("Town", RecallEscapeState { has_session: true, alive: false, ..Default::default() }).reason,
            Some("dead")
        );
        assert_eq!(
            evaluate_recall_escape("Town", RecallEscapeState { has_session: true, alive: true, private_store: true, ..Default::default() }).reason,
            Some("private_store")
        );
        assert_eq!(
            evaluate_recall_escape("Town", RecallEscapeState { has_session: true, alive: true, olympiad: true, ..Default::default() }).reason,
            Some("olympiad")
        );
        assert_eq!(
            evaluate_recall_escape("ClanHall", RecallEscapeState { has_session: true, alive: true, has_clan_hall: true, ..Default::default() }).destination,
            Some("clan_hall")
        );
        assert_eq!(
            evaluate_recall_escape("Castle", RecallEscapeState { has_session: true, alive: true, has_castle: true, ..Default::default() }).destination,
            Some("castle")
        );
        assert_eq!(
            evaluate_recall_escape("Castle", RecallEscapeState { has_session: true, alive: true, has_castle: false, ..Default::default() }).reason,
            Some("no_castle_fallback")
        );
    }
}

/// Giran Arena restart coordinates (`GiranArena.RESTART`).
pub const GIRAN_ARENA_RESTART: (i32, i32, i32) = (73890, 142656, -3778);

/// Outcome of evaluating arena-duel death and restart suppression (`restart.arena_death`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArenaDeathRestartOutcome {
    /// Arena restart coordinates (`Some(GIRAN_ARENA_RESTART)`) only when `arena_duel` is true.
    pub destination: Option<(i32, i32, i32)>,
    pub death_context_arena: bool,
    pub pk_drop_skipped: bool,
    pub exp_restore_percent: Option<f64>,
    /// Suppressed EXP loss (`Some(0)`) only when `arena_duel` is true; normal/siege deaths delegate to the caller.
    pub exp_loss: Option<i64>,
    pub death_penalty_context: &'static str,
    pub reason: &'static str,
    pub release: &'static str,
    pub pvp_flag_and_tally_suppressed: bool,
}

/// Evaluates arena-duel death restart destination and penalty suppression.
#[inline]
pub fn evaluate_arena_death_restart(arena_duel: bool, active_siege: bool) -> ArenaDeathRestartOutcome {
    if arena_duel {
        return ArenaDeathRestartOutcome {
            destination: Some(GIRAN_ARENA_RESTART),
            death_context_arena: true,
            pk_drop_skipped: true,
            exp_restore_percent: None,
            exp_loss: Some(0),
            death_penalty_context: "arena",
            reason: "restart_to_town",
            release: "player_death",
            pvp_flag_and_tally_suppressed: true,
        };
    }
    ArenaDeathRestartOutcome {
        destination: None,
        death_context_arena: false,
        pk_drop_skipped: active_siege,
        exp_restore_percent: None,
        exp_loss: None,
        death_penalty_context: if active_siege { "siege" } else { "normal" },
        reason: "restart_to_town",
        release: "player_death",
        pvp_flag_and_tally_suppressed: false,
    }
}
