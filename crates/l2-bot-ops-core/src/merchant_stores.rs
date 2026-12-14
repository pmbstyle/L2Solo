//! Pure-safe static merchant store configurations and town reserve tables.
//!
//! Zero external dependencies, zero `napi` dependencies, `#![forbid(unsafe_code)]`
//! inherited from `l2-bot-ops-core`.

pub const BUY_CAP: i32 = 999_999;
pub const RESOURCE_SELL_RATE: f64 = 1.20;
pub const DEFAULT_COST_RATE: f64 = 0.6;
pub const SCROLL_RATE: f64 = 3.4;
pub const SCROLL_MARKUP: f64 = 1.2;

pub static DEFAULT_SUPPLIER_CLASSES: &[i32] = &[54, 55, 56, 57];
pub static DEFAULT_SPOILER_CLASSES: &[i32] = &[54, 55];

pub static SHOT_IDS_BY_GRADE: [[i32; 3]; 6] = [
    [1835, 2509, 3947], // No Grade: Soulshot, Spiritshot, Blessed Spiritshot
    [1463, 2510, 3948], // D
    [1464, 2511, 3949], // C
    [1465, 2512, 3950], // B
    [1466, 2513, 3951], // A
    [1467, 2514, 3952], // S
];

pub static RESERVE_GEAR_C: &[i32] = &[
    60, 62, 64, 71, 72, 73, 74, 75, 76, 77, 84, 89, 94, 95,
    96, 103, 107, 119, 131, 133, 134, 135, 145, 160, 161, 162, 173, 174,
    191, 192, 193, 194, 195, 196, 197, 199, 200, 201, 202, 203, 204, 205,
    206, 226, 227, 228, 231, 232, 233, 242, 263, 265, 266, 281, 282, 283,
    285, 286, 298, 299, 301, 302, 303, 325, 326, 354, 355, 356, 381, 382,
    397, 398, 399, 400, 401, 418, 419, 420, 439, 440, 441, 442, 471, 472,
    473, 500, 517, 608, 631, 632, 852, 853, 854, 855, 883, 884, 885, 886,
    915, 916, 917, 1126, 1149, 2387, 2413, 2414, 2429, 2430, 2431, 2432, 2433, 2434,
    2435, 2436, 2437, 2438, 2452, 2453, 2454, 2455, 2456, 2457, 2458, 2459, 2460, 2461,
    2462, 2463, 2495, 2496, 2497, 2502, 2503, 2523, 2524, 2531, 2532, 2538, 2539, 2544,
    2545, 2549, 2550, 2551, 2552, 2553, 2554, 2555, 2556, 2557, 2558, 2559, 2560, 2561,
    2562, 2563, 2564, 2565, 2572, 2573, 2574, 2575, 2582, 2583, 2584, 2591, 2592, 2599,
    4233, 5286,
];

pub static RESERVE_GEAR_B: &[i32] = &[
    78, 79, 91, 92, 97, 110, 142, 148, 171, 175, 210, 229, 234, 243,
    267, 268, 284, 287, 300, 357, 358, 383, 503, 554, 600, 601, 612, 633,
    673, 856, 864, 887, 895, 918, 926, 2376, 2379, 2380, 2381, 2384, 2388, 2390,
    2391, 2392, 2397, 2398, 2399, 2402, 2403, 2404, 2406, 2415, 2416, 2417, 2439, 2464,
    2475, 2487, 2566, 2568, 2569, 2570, 2571, 2576, 2578, 2579, 2580, 2581, 2585, 2587,
    2588, 2589, 2590, 2593, 2595, 2596, 2597, 2598, 2600, 2602, 2603, 2604, 2605, 2606,
    2608, 2609, 2610, 2611, 2617, 2618, 2619, 2620, 2621, 2622, 2623, 2624, 2625, 2626,
    5710, 5711, 5712, 5714, 5715, 5716, 5718, 5719, 5720, 5722, 5723, 5724, 5726, 5727,
    5728, 5730, 5731, 5732, 5734, 5735, 5736, 5738, 5739, 5740,
];

pub static RESERVE_GEAR_A: &[i32] = &[
    80, 81, 98, 150, 151, 164, 212, 213, 235, 236, 269, 270, 288, 289,
    305, 365, 374, 388, 512, 547, 641, 862, 871, 893, 902, 924, 933, 2382,
    2383, 2385, 2389, 2393, 2394, 2395, 2400, 2405, 2407, 2408, 2409, 2418, 2419, 2498,
    2500, 2504, 5233, 5287, 5288, 5289, 5290, 5291, 5292, 5293, 5294, 5295, 5296, 5297,
    5298, 5301, 5304, 5305, 5308, 5311, 5312, 5313, 5314, 5315, 5316, 5317, 5318, 5319,
    5320, 5323, 5326, 5329, 5705, 5706, 5765, 5766, 5767, 5768, 5769, 5770, 5771, 5772,
    5773, 5774, 5775, 5776, 5777, 5778, 5779, 5780, 5781, 5782, 5783, 5784, 5785, 5786,
    5787, 5788, 6323, 6324, 6325, 6326, 6327, 6328,
];

pub static RESERVE_KIT_C: &[i32] = &[499, 1120];
pub static RESERVE_KIT_B: &[i32] = &[104, 106, 117, 209, 404, 421, 610, 860, 891, 922];
pub static RESERVE_KIT_A: &[i32] = &[304, 868, 899, 930];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReserveGrade {
    C,
    B,
    A,
}

impl ReserveGrade {
    pub fn from_str_grade(s: &str) -> Option<Self> {
        match s {
            "C" | "c" => Some(Self::C),
            "B" | "b" => Some(Self::B),
            "A" | "a" => Some(Self::A),
            _ => None,
        }
    }
}

pub fn default_trader_grades(town: &str) -> &'static [ReserveGrade] {
    match town {
        "Giran" => &[ReserveGrade::B, ReserveGrade::A],
        "Dion" | "Gludin" | "Gludio" => &[ReserveGrade::C],
        "Oren" | "Hunter's Village" | "Heine" => &[ReserveGrade::B],
        "Aden" | "Goddard" | "Rune" => &[ReserveGrade::A],
        _ => &[],
    }
}

pub fn reserve_ids_for_grade(grade: ReserveGrade) -> (&'static [i32], &'static [i32]) {
    match grade {
        ReserveGrade::C => (RESERVE_GEAR_C, RESERVE_KIT_C),
        ReserveGrade::B => (RESERVE_GEAR_B, RESERVE_KIT_B),
        ReserveGrade::A => (RESERVE_GEAR_A, RESERVE_KIT_A),
    }
}

#[derive(Debug, Clone, Copy)]
pub enum StaticItemSpec {
    Sell { self_id: i32, price_rate: f64, count: i32 },
    ResourceSell { self_id: i32, count: i32 },
    Buy { self_id: i32, count: i32 },
    ShotsGrade(usize),
    ReserveGearAll,
    TraderReserve,
    EnchantReserve { self_id: i32, hourly_stock: i32 },
}

const fn s(self_id: i32, price_rate: f64, count: i32) -> StaticItemSpec {
    StaticItemSpec::Sell { self_id, price_rate, count }
}

const fn rs(self_id: i32, count: i32) -> StaticItemSpec {
    StaticItemSpec::ResourceSell { self_id, count }
}

const fn b(self_id: i32) -> StaticItemSpec {
    StaticItemSpec::Buy { self_id, count: BUY_CAP }
}

pub struct StaticStoreSpec {
    pub name: &'static str,
    pub title: &'static str,
    pub town: &'static str,
    pub store_type: i32,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub items: &'static [StaticItemSpec],
}

pub static STATIC_STORES: &[StaticStoreSpec] = &[
    // Talking Island
    StaticStoreSpec {
        name: "IslandMats",
        title: "Local mats",
        town: "Talking Island",
        store_type: 1,
        loc_x: -84168,
        loc_y: 244729,
        loc_z: -3730,
        items: &[
            rs(1864, 5000), rs(1865, 4000), rs(1866, 3500),
            rs(1867, 4500), rs(1868, 5000), rs(1869, 3500),
            s(1060, 0.78, 250), s(736, 0.75, 150), s(1835, 0.70, 30000),
        ],
    },
    StaticStoreSpec {
        name: "TomRiddle",
        title: "Starter gear",
        town: "Talking Island",
        store_type: 1,
        loc_x: -84230,
        loc_y: 244835,
        loc_z: -3730,
        items: &[
            s(14, 0.66, 6), s(9, 0.65, 4), s(22, 0.72, 12),
            s(29, 0.72, 12), s(37, 0.70, 10), s(49, 0.70, 10),
            s(2006, 0.62, 60), s(2007, 0.62, 60), s(1796, 0.60, 25),
        ],
    },
    StaticStoreSpec {
        name: "4manda",
        title: "Buy starter mats",
        town: "Talking Island",
        store_type: 3,
        loc_x: -84120,
        loc_y: 244760,
        loc_z: -3730,
        items: &[
            b(1864), b(1865), b(1866), b(1867),
            b(1868), b(1869), b(1870), b(1871),
            b(1872), b(17),
        ],
    },
    StaticStoreSpec {
        name: "Addicted",
        title: "Buy island drops",
        town: "Talking Island",
        store_type: 3,
        loc_x: -84062,
        loc_y: 244688,
        loc_z: -3730,
        items: &[
            b(1121), b(1119), b(1122), b(1129),
            b(112), b(116), b(118), b(19),
            b(42), b(2006), b(2007), b(1788),
        ],
    },
    // Gludio
    StaticStoreSpec {
        name: "MeryJane",
        title: "D mats and gear",
        town: "Gludio",
        store_type: 1,
        loc_x: -14590,
        loc_y: 123650,
        loc_z: -3117,
        items: &[
            rs(1867, 5000), rs(1869, 5000), rs(1870, 4000),
            rs(1871, 4000), rs(1872, 5000), rs(1873, 2500),
            rs(1880, 1200), s(15, 0.64, 5), s(216, 0.66, 7),
        ],
    },
    StaticStoreSpec {
        name: "RustyAnvil",
        title: "Gludio stock",
        town: "Gludio",
        store_type: 1,
        loc_x: -14370,
        loc_y: 123650,
        loc_z: -3117,
        items: &[
            s(22, 0.68, 20), s(24, 0.68, 10), s(31, 0.68, 10),
            s(38, 0.72, 12), s(50, 0.72, 12), s(43, 0.70, 10),
            s(1921, 0.62, 150), s(1922, 0.62, 120), s(1923, 0.62, 120),
        ],
    },
    StaticStoreSpec {
        name: "SoulLess",
        title: "Buy D mats",
        town: "Gludio",
        store_type: 3,
        loc_x: -14590,
        loc_y: 123360,
        loc_z: -3117,
        items: &[
            b(1867), b(1868), b(1869), b(1870),
            b(1871), b(1872), b(1873), b(1341),
        ],
    },
    StaticStoreSpec {
        name: "FriendShip",
        title: "Buy plains drops",
        town: "Gludio",
        store_type: 3,
        loc_x: -14370,
        loc_y: 123360,
        loc_z: -3117,
        items: &[
            b(1921), b(1922), b(1923), b(1924),
            b(1925), b(2011), b(2012), b(2013),
            b(1792), b(1793), b(1794), b(1798),
        ],
    },
    // Dion
    StaticStoreSpec {
        name: "CraftStash",
        title: "C craft stock",
        town: "Dion",
        store_type: 1,
        loc_x: 15814,
        loc_y: 143129,
        loc_z: -2707,
        items: &[
            rs(1873, 3500), rs(1879, 2500), rs(1880, 2500),
            rs(1881, 2200), rs(1882, 3000), rs(1883, 800),
            rs(1884, 3000), s(272, 0.62, 4), s(219, 0.63, 5),
        ],
    },
    StaticStoreSpec {
        name: "Mayan",
        title: "Dion gear parts",
        town: "Dion",
        store_type: 1,
        loc_x: 15910,
        loc_y: 143025,
        loc_z: -2707,
        items: &[
            s(58, 0.65, 6), s(59, 0.65, 6), s(61, 0.68, 10),
            s(63, 0.68, 10), s(103, 0.68, 6), rs(1882, 3000),
            s(2143, 0.64, 100), s(2144, 0.64, 100), s(2139, 0.64, 80),
        ],
    },
    StaticStoreSpec {
        name: "GeAnA",
        title: "Buy silver nuggets",
        town: "Dion",
        store_type: 3,
        loc_x: 15860,
        loc_y: 143100,
        loc_z: -2707,
        items: &[b(1873)],
    },
    StaticStoreSpec {
        name: "Sunday",
        title: "Buy Dion drops",
        town: "Dion",
        store_type: 3,
        loc_x: 15725,
        loc_y: 143055,
        loc_z: -2707,
        items: &[
            b(2015), b(2009), b(2150), b(2252),
            b(2253), b(2254), b(956), b(955),
            b(37), b(49), b(44), b(102),
        ],
    },
    // Giran
    StaticStoreSpec {
        name: "RareSupplier",
        title: "C/B materials",
        town: "Giran",
        store_type: 1,
        loc_x: 83550,
        loc_y: 148093,
        loc_z: -3406,
        items: &[
            rs(1881, 2500), rs(1882, 3500), rs(1883, 1200),
            rs(1885, 1500), rs(1887, 800), rs(1888, 800),
            rs(1889, 1400), s(78, 0.61, 2), s(91, 0.62, 3),
        ],
    },
    StaticStoreSpec {
        name: "Haldise",
        title: "Giran gear",
        town: "Giran",
        store_type: 1,
        loc_x: 83445,
        loc_y: 148170,
        loc_z: -3406,
        items: &[
            s(60, 0.62, 4), s(62, 0.66, 8), s(64, 0.66, 8),
            s(119, 0.66, 6), s(117, 0.66, 8), s(845, 0.68, 8),
            s(877, 0.68, 10), s(908, 0.68, 6), s(1539, 0.76, 500),
        ],
    },
    StaticStoreSpec {
        name: "Veteranas",
        title: "Buy Giran drops",
        town: "Giran",
        store_type: 3,
        loc_x: 83385,
        loc_y: 148035,
        loc_z: -3406,
        items: &[
            b(2140), b(2142), b(2143), b(2144),
            b(2173), b(2174), b(2175), b(956),
            b(955), b(219), b(272), b(309),
        ],
    },
    // Oren
    StaticStoreSpec {
        name: "StayTun3d",
        title: "B/A materials",
        town: "Oren",
        store_type: 1,
        loc_x: 82600,
        loc_y: 53400,
        loc_z: -1488,
        items: &[
            rs(1885, 2500), rs(1886, 600), rs(1887, 1200),
            rs(1888, 1200), rs(1889, 2200), rs(1890, 700),
            rs(1893, 450), rs(1894, 1400), s(80, 0.60, 2),
        ],
    },
    StaticStoreSpec {
        name: "BarterKing",
        title: "Oren gear",
        town: "Oren",
        store_type: 1,
        loc_x: 82700,
        loc_y: 53400,
        loc_z: -1488,
        items: &[
            s(79, 0.60, 3), s(97, 0.60, 3), s(98, 0.60, 2),
            s(442, 0.61, 3), s(473, 0.61, 3), s(603, 0.62, 5),
            s(2463, 0.62, 5), s(856, 0.64, 6), s(887, 0.64, 8),
        ],
    },
    StaticStoreSpec {
        name: "Puffy",
        title: "Buy ore and stones",
        town: "Oren",
        store_type: 3,
        loc_x: 82800,
        loc_y: 53400,
        loc_z: -1488,
        items: &[b(1874), b(1875)],
    },
    StaticStoreSpec {
        name: "NastyDream",
        title: "Buy Oren drops",
        town: "Oren",
        store_type: 3,
        loc_x: 82900,
        loc_y: 53400,
        loc_z: -1488,
        items: &[
            b(1830), b(1343), b(1539), b(91),
            b(212), b(284), b(79), b(97),
            b(856), b(887), b(918),
        ],
    },
    // Heine
    StaticStoreSpec {
        name: "HarborTrader",
        title: "B/A materials",
        town: "Heine",
        store_type: 1,
        loc_x: 111240,
        loc_y: 219034,
        loc_z: -3536,
        items: &[
            rs(1885, 2500), rs(1886, 600), rs(1887, 1200),
            rs(1888, 1200), rs(1889, 2200), rs(1890, 700),
            rs(1893, 450), rs(1894, 1400), s(80, 0.60, 2),
        ],
    },
    StaticStoreSpec {
        name: "RadSkin",
        title: "Heine gear",
        town: "Heine",
        store_type: 1,
        loc_x: 111380,
        loc_y: 218894,
        loc_z: -3536,
        items: &[
            s(79, 0.60, 3), s(97, 0.60, 3), s(98, 0.60, 2),
            s(442, 0.61, 3), s(473, 0.61, 3), s(603, 0.62, 5),
            s(2463, 0.62, 5), s(856, 0.64, 6), s(887, 0.64, 8),
        ],
    },
    StaticStoreSpec {
        name: "MissaSic",
        title: "Buy mats and drops",
        town: "Heine",
        store_type: 3,
        loc_x: 111520,
        loc_y: 219034,
        loc_z: -3536,
        items: &[
            b(1874), b(1875),
            b(1830), b(1343), b(1539),
            b(91), b(212), b(284),
            b(79), b(97), b(856), b(887), b(918),
        ],
    },
    // Starter villages
    StaticStoreSpec {
        name: "Seduza",
        title: "Elven field gear",
        town: "Elven Village",
        store_type: 1,
        loc_x: 46480,
        loc_y: 49720,
        loc_z: -3060,
        items: &[
            s(8, 0.68, 8), s(14, 0.68, 8), s(22, 0.72, 16),
            s(29, 0.72, 16), s(37, 0.70, 12), s(49, 0.70, 12),
            rs(1864, 1800), rs(1865, 1800), rs(1867, 1400),
        ],
    },
    StaticStoreSpec {
        name: "CursedMan",
        title: "Buy forest drops",
        town: "Elven Village",
        store_type: 3,
        loc_x: 46720,
        loc_y: 49720,
        loc_z: -3060,
        items: &[
            b(1864), b(1865), b(1866), b(1867),
            b(1868), b(1869), b(1870), b(1871),
            b(1119), b(1121), b(1122), b(1129),
        ],
    },
    StaticStoreSpec {
        name: "Kayser",
        title: "Dark forest gear",
        town: "Dark Elven Village",
        store_type: 1,
        loc_x: 12520,
        loc_y: 16580,
        loc_z: -4585,
        items: &[
            s(12, 0.68, 8), s(3, 0.68, 6), s(22, 0.72, 16),
            s(29, 0.72, 16), s(37, 0.70, 12), s(49, 0.70, 12),
            rs(1864, 1800), rs(1866, 1600), rs(1868, 1600),
        ],
    },
    StaticStoreSpec {
        name: "ShillienLoot",
        title: "Buy swamp drops",
        town: "Dark Elven Village",
        store_type: 3,
        loc_x: 12820,
        loc_y: 16580,
        loc_z: -4585,
        items: &[
            b(1864), b(1865), b(1866), b(1867),
            b(1868), b(1869), b(1870), b(1872),
            b(945), b(946), b(907), b(989),
        ],
    },
    StaticStoreSpec {
        name: "PedingBear",
        title: "Plateau gear",
        town: "Orc Village",
        store_type: 1,
        loc_x: -44840,
        loc_y: -112390,
        loc_z: -240,
        items: &[
            s(5, 0.68, 8), s(254, 0.68, 8), s(20, 0.70, 14),
            s(22, 0.72, 16), s(29, 0.72, 16), s(37, 0.70, 12),
            rs(1864, 1800), rs(1868, 1600), rs(1869, 1600),
        ],
    },
    StaticStoreSpec {
        name: "TuskCollector",
        title: "Buy plateau drops",
        town: "Orc Village",
        store_type: 3,
        loc_x: -44480,
        loc_y: -112390,
        loc_z: -240,
        items: &[
            b(1864), b(1865), b(1866), b(1867),
            b(1868), b(1869), b(1870), b(1872),
            b(1510), b(2371), b(67), b(154),
        ],
    },
    StaticStoreSpec {
        name: "MineSupplies",
        title: "Mining supplies",
        town: "Dwarven Village",
        store_type: 1,
        loc_x: 115330,
        loc_y: -178520,
        loc_z: -920,
        items: &[
            s(152, 0.68, 8), s(154, 0.66, 6), s(20, 0.70, 14),
            s(22, 0.72, 16), s(29, 0.72, 16), s(49, 0.70, 12),
            rs(1864, 1800), rs(1866, 1600), rs(1869, 1600),
        ],
    },
    StaticStoreSpec {
        name: "Angel",
        title: "Buy mine drops",
        town: "Dwarven Village",
        store_type: 3,
        loc_x: 115620,
        loc_y: -178520,
        loc_z: -920,
        items: &[
            b(1864), b(1865), b(1866), b(1867),
            b(1868), b(1869), b(1870), b(1872),
            b(1511), b(152), b(154), b(2006),
        ],
    },
    // Dedicated shot stores
    StaticStoreSpec {
        name: "Pingu",
        title: "Shots: No Grade",
        town: "Talking Island",
        store_type: 1,
        loc_x: -84250,
        loc_y: 244680,
        loc_z: -3730,
        items: &[StaticItemSpec::ShotsGrade(0)],
    },
    StaticStoreSpec {
        name: "Kent8",
        title: "Shots: No Grade",
        town: "Elven Village",
        store_type: 1,
        loc_x: 47166,
        loc_y: 51511,
        loc_z: -2992,
        items: &[StaticItemSpec::ShotsGrade(0)],
    },
    StaticStoreSpec {
        name: "FakinMachine",
        title: "Shots: No Grade",
        town: "Dark Elven Village",
        store_type: 1,
        loc_x: 9550,
        loc_y: 15717,
        loc_z: -4568,
        items: &[StaticItemSpec::ShotsGrade(0)],
    },
    StaticStoreSpec {
        name: "Mochito",
        title: "Shots: No Grade",
        town: "Orc Village",
        store_type: 1,
        loc_x: -45264,
        loc_y: -112292,
        loc_z: -240,
        items: &[StaticItemSpec::ShotsGrade(0)],
    },
    StaticStoreSpec {
        name: "DubDub",
        title: "Shots: No Grade",
        town: "Dwarven Village",
        store_type: 1,
        loc_x: 115072,
        loc_y: -177956,
        loc_z: -880,
        items: &[StaticItemSpec::ShotsGrade(0)],
    },
    StaticStoreSpec {
        name: "J3dSanta",
        title: "Shots: D Grade",
        town: "Gludin",
        store_type: 1,
        loc_x: -80620,
        loc_y: 150020,
        loc_z: -3040,
        items: &[StaticItemSpec::ShotsGrade(1), StaticItemSpec::TraderReserve],
    },
    StaticStoreSpec {
        name: "Musa",
        title: "Shots: D Grade",
        town: "Gludio",
        store_type: 1,
        loc_x: -14480,
        loc_y: 123730,
        loc_z: -3117,
        items: &[StaticItemSpec::ShotsGrade(1), StaticItemSpec::TraderReserve],
    },
    StaticStoreSpec {
        name: "Reanimator",
        title: "Shots: D Grade",
        town: "Dion",
        store_type: 1,
        loc_x: 15910,
        loc_y: 143200,
        loc_z: -2707,
        items: &[StaticItemSpec::ShotsGrade(1), StaticItemSpec::TraderReserve],
    },
    StaticStoreSpec {
        name: "Squeesh",
        title: "Shots: C Grade",
        town: "Giran",
        store_type: 1,
        loc_x: 83600,
        loc_y: 148300,
        loc_z: -3406,
        items: &[
            StaticItemSpec::ShotsGrade(2),
            StaticItemSpec::ReserveGearAll,
            StaticItemSpec::TraderReserve,
            StaticItemSpec::EnchantReserve { self_id: 951, hourly_stock: 20 },
        ],
    },
    StaticStoreSpec {
        name: "M3tLa",
        title: "Shots: B Grade",
        town: "Oren",
        store_type: 1,
        loc_x: 83000,
        loc_y: 53400,
        loc_z: -1488,
        items: &[
            StaticItemSpec::ShotsGrade(3),
            StaticItemSpec::ReserveGearAll,
            StaticItemSpec::TraderReserve,
            StaticItemSpec::EnchantReserve { self_id: 947, hourly_stock: 10 },
        ],
    },
    StaticStoreSpec {
        name: "Petec",
        title: "Shots: B Grade",
        town: "Hunter's Village",
        store_type: 1,
        loc_x: 117129,
        loc_y: 77137,
        loc_z: -2696,
        items: &[StaticItemSpec::ShotsGrade(3), StaticItemSpec::TraderReserve],
    },
    StaticStoreSpec {
        name: "Original91",
        title: "Shots: B Grade",
        town: "Heine",
        store_type: 1,
        loc_x: 111380,
        loc_y: 219174,
        loc_z: -3536,
        items: &[StaticItemSpec::ShotsGrade(3), StaticItemSpec::TraderReserve],
    },
    StaticStoreSpec {
        name: "Lowfiles",
        title: "Shots: A Grade",
        town: "Aden",
        store_type: 1,
        loc_x: 146497,
        loc_y: 25807,
        loc_z: -2008,
        items: &[
            StaticItemSpec::ShotsGrade(4),
            StaticItemSpec::ReserveGearAll,
            StaticItemSpec::TraderReserve,
            StaticItemSpec::EnchantReserve { self_id: 729, hourly_stock: 5 },
        ],
    },
    StaticStoreSpec {
        name: "TinWh1skey",
        title: "Shots: S Grade",
        town: "Goddard",
        store_type: 1,
        loc_x: 148050,
        loc_y: -55340,
        loc_z: -2728,
        items: &[StaticItemSpec::ShotsGrade(5), StaticItemSpec::TraderReserve],
    },
    StaticStoreSpec {
        name: "Ora",
        title: "Shots: S Grade",
        town: "Rune",
        store_type: 1,
        loc_x: 43950,
        loc_y: -47720,
        loc_z: -792,
        items: &[StaticItemSpec::ShotsGrade(5), StaticItemSpec::TraderReserve],
    },
];

#[derive(Debug, Clone, PartialEq)]
pub struct MerchantItem {
    pub self_id: i32,
    pub count: i32,
    pub price_rate: Option<f64>,
    pub npc_rate: Option<f64>,
    pub reserve: Option<bool>,
    pub consignment: Option<bool>,
    pub buyer_classes: Option<Vec<i32>>,
    pub buyer_role: Option<&'static str>,
    pub hourly_stock: Option<i32>,
    pub board_markup: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MerchantStore {
    pub name: &'static str,
    pub title: &'static str,
    pub town: &'static str,
    pub store_type: i32,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub items: Vec<MerchantItem>,
}

fn push_reserve_grade(
    out: &mut Vec<MerchantItem>,
    grade: ReserveGrade,
    npc_rate: f64,
    buyer_classes: Option<&[i32]>,
    buyer_role: Option<&'static str>,
) {
    let (gear, kit) = reserve_ids_for_grade(grade);
    for &self_id in gear.iter().chain(kit.iter()) {
        out.push(MerchantItem {
            self_id,
            count: BUY_CAP,
            price_rate: None,
            npc_rate: Some(npc_rate),
            reserve: Some(true),
            consignment: Some(true),
            buyer_classes: buyer_classes.map(|c| c.to_vec()),
            buyer_role,
            hourly_stock: None,
            board_markup: None,
        });
    }
}

pub fn build_all_stores<F>(
    cost_rate: f64,
    supplier_classes: &[i32],
    spoiler_classes: &[i32],
    mut trader_grades_for_town: F,
) -> Vec<MerchantStore>
where
    F: FnMut(&'static str) -> Vec<ReserveGrade>,
{
    let mut stores = Vec::with_capacity(STATIC_STORES.len());
    for spec in STATIC_STORES {
        let mut items = Vec::new();
        for item_spec in spec.items {
            match *item_spec {
                StaticItemSpec::Sell { self_id, price_rate, count } => {
                    items.push(MerchantItem {
                        self_id,
                        count,
                        price_rate: Some(price_rate),
                        npc_rate: None,
                        reserve: None,
                        consignment: None,
                        buyer_classes: None,
                        buyer_role: None,
                        hourly_stock: None,
                        board_markup: None,
                    });
                }
                StaticItemSpec::ResourceSell { self_id, count } => {
                    items.push(MerchantItem {
                        self_id,
                        count,
                        price_rate: Some(RESOURCE_SELL_RATE),
                        npc_rate: None,
                        reserve: None,
                        consignment: None,
                        buyer_classes: None,
                        buyer_role: None,
                        hourly_stock: None,
                        board_markup: None,
                    });
                }
                StaticItemSpec::Buy { self_id, count } => {
                    items.push(MerchantItem {
                        self_id,
                        count,
                        price_rate: None,
                        npc_rate: None,
                        reserve: None,
                        consignment: None,
                        buyer_classes: None,
                        buyer_role: None,
                        hourly_stock: None,
                        board_markup: None,
                    });
                }
                StaticItemSpec::ShotsGrade(grade) => {
                    let shot_ids = SHOT_IDS_BY_GRADE.get(grade).unwrap_or(&SHOT_IDS_BY_GRADE[0]);
                    for &self_id in shot_ids {
                        items.push(MerchantItem {
                            self_id,
                            count: BUY_CAP,
                            price_rate: Some(1.0),
                            npc_rate: None,
                            reserve: None,
                            consignment: None,
                            buyer_classes: None,
                            buyer_role: None,
                            hourly_stock: None,
                            board_markup: None,
                        });
                    }
                }
                StaticItemSpec::ReserveGearAll => {
                    for grade in [ReserveGrade::C, ReserveGrade::B, ReserveGrade::A] {
                        push_reserve_grade(&mut items, grade, cost_rate, Some(supplier_classes), None);
                    }
                }
                StaticItemSpec::TraderReserve => {
                    for grade in trader_grades_for_town(spec.town) {
                        push_reserve_grade(&mut items, grade, cost_rate, None, Some("trader"));
                    }
                }
                StaticItemSpec::EnchantReserve { self_id, hourly_stock } => {
                    items.push(MerchantItem {
                        self_id,
                        count: BUY_CAP,
                        price_rate: None,
                        npc_rate: Some(SCROLL_RATE),
                        reserve: Some(true),
                        consignment: None,
                        buyer_classes: Some(spoiler_classes.to_vec()),
                        buyer_role: None,
                        hourly_stock: Some(hourly_stock),
                        board_markup: Some(SCROLL_MARKUP),
                    });
                }
            }
        }
        stores.push(MerchantStore {
            name: spec.name,
            title: spec.title,
            town: spec.town,
            store_type: spec.store_type,
            loc_x: spec.loc_x,
            loc_y: spec.loc_y,
            loc_z: spec.loc_z,
            items,
        });
    }
    stores
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_all_45_stores_in_exact_order() {
        let stores = build_all_stores(
            DEFAULT_COST_RATE,
            DEFAULT_SUPPLIER_CLASSES,
            DEFAULT_SPOILER_CLASSES,
            |town| default_trader_grades(town).to_vec(),
        );
        assert_eq!(stores.len(), 45);
        assert_eq!(stores[0].name, "IslandMats");
        assert_eq!(stores[44].name, "Ora");
    }

    #[test]
    fn reserve_gear_counts_match_414_unique_items() {
        assert_eq!(RESERVE_GEAR_C.len() + RESERVE_KIT_C.len(), 172);
        assert_eq!(RESERVE_GEAR_B.len() + RESERVE_KIT_B.len(), 132);
        assert_eq!(RESERVE_GEAR_A.len() + RESERVE_KIT_A.len(), 110);
        let total = 172 + 132 + 110;
        assert_eq!(total, 414);
    }

    #[test]
    fn squeesh_has_shots_crafter_reserve_trader_ba_and_scroll() {
        let stores = build_all_stores(
            DEFAULT_COST_RATE,
            DEFAULT_SUPPLIER_CLASSES,
            DEFAULT_SPOILER_CLASSES,
            |town| default_trader_grades(town).to_vec(),
        );
        let squeesh = stores.iter().find(|st| st.name == "Squeesh").unwrap();
        // 3 C-shots + 414 crafter reserve + (134 + 108) Giran trader reserve (B, A) + 1 scroll
        assert_eq!(squeesh.items.len(), 3 + 414 + 134 + 108 + 1);
        assert_eq!(squeesh.items[0].self_id, 1464);
        assert_eq!(squeesh.items[0].price_rate, Some(1.0));
        let scroll = squeesh.items.last().unwrap();
        assert_eq!(scroll.self_id, 951);
        assert_eq!(scroll.npc_rate, Some(3.4));
        assert_eq!(scroll.board_markup, Some(1.2));
        assert_eq!(scroll.hourly_stock, Some(20));
        assert_eq!(scroll.buyer_classes.as_deref(), Some(&[54, 55][..]));
    }

    #[test]
    fn buy_line_omits_price_rate_and_reserve_fields() {
        let stores = build_all_stores(
            DEFAULT_COST_RATE,
            DEFAULT_SUPPLIER_CLASSES,
            DEFAULT_SPOILER_CLASSES,
            |town| default_trader_grades(town).to_vec(),
        );
        let amanda = stores.iter().find(|st| st.name == "4manda").unwrap();
        assert_eq!(amanda.store_type, 3);
        assert_eq!(amanda.items.len(), 10);
        let first = &amanda.items[0];
        assert_eq!(first.self_id, 1864);
        assert_eq!(first.count, BUY_CAP);
        assert_eq!(first.price_rate, None);
        assert_eq!(first.reserve, None);
    }
}
