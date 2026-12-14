//! Typed C4 dual-sword blacksmith exchange stations and combinations.

pub const RECIPE_ID_OFFSET: i32 = 900_000;

#[derive(Clone, Copy, Debug)]
pub struct DualSwordStation {
    pub key: &'static str,
    pub id: &'static str,
    pub npc_id: i32,
    pub npc_name: &'static str,
    pub town_name: &'static str,
    pub region_name: &'static str,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
}

#[derive(Clone, Copy, Debug)]
pub struct DualSwordCombo {
    pub product_id: i32,
    pub left_id: i32,
    pub right_id: i32,
    pub station_key: &'static str,
}

pub const STATIONS: &[DualSwordStation] = &[
    DualSwordStation { key: "pushkin", id: "blacksmith_pushkin", npc_id: 7300, npc_name: "Pushkin", town_name: "Giran", region_name: "Giran", loc_x: 77458, loc_y: 148169, loc_z: -3592 },
    DualSwordStation { key: "wilbert", id: "blacksmith_wilbert", npc_id: 7846, npc_name: "Wilbert", town_name: "Aden", region_name: "Aden", loc_x: 150608, loc_y: 28510, loc_z: -2247 },
    DualSwordStation { key: "helton", id: "blacksmith_helton", npc_id: 7678, npc_name: "Helton", town_name: "Oren", region_name: "Oren", loc_x: 83684, loc_y: 55631, loc_z: -1509 },
];

pub const COMBINATIONS: &[DualSwordCombo] = &[
    DualSwordCombo { product_id: 2516, left_id: 123, right_id: 123, station_key: "pushkin" },
    DualSwordCombo { product_id: 2517, left_id: 123, right_id: 69, station_key: "pushkin" },
    DualSwordCombo { product_id: 2518, left_id: 123, right_id: 125, station_key: "pushkin" },
    DualSwordCombo { product_id: 2519, left_id: 123, right_id: 126, station_key: "pushkin" },
    DualSwordCombo { product_id: 2520, left_id: 123, right_id: 128, station_key: "pushkin" },
    DualSwordCombo { product_id: 2521, left_id: 123, right_id: 127, station_key: "pushkin" },
    DualSwordCombo { product_id: 2522, left_id: 123, right_id: 130, station_key: "pushkin" },
    DualSwordCombo { product_id: 2523, left_id: 123, right_id: 129, station_key: "pushkin" },
    DualSwordCombo { product_id: 2524, left_id: 123, right_id: 2499, station_key: "pushkin" },
    DualSwordCombo { product_id: 2525, left_id: 69, right_id: 69, station_key: "pushkin" },
    DualSwordCombo { product_id: 2526, left_id: 69, right_id: 125, station_key: "pushkin" },
    DualSwordCombo { product_id: 2527, left_id: 69, right_id: 126, station_key: "pushkin" },
    DualSwordCombo { product_id: 2528, left_id: 69, right_id: 128, station_key: "pushkin" },
    DualSwordCombo { product_id: 2529, left_id: 69, right_id: 127, station_key: "pushkin" },
    DualSwordCombo { product_id: 2530, left_id: 69, right_id: 130, station_key: "pushkin" },
    DualSwordCombo { product_id: 2531, left_id: 69, right_id: 129, station_key: "pushkin" },
    DualSwordCombo { product_id: 2532, left_id: 69, right_id: 2499, station_key: "pushkin" },
    DualSwordCombo { product_id: 2533, left_id: 125, right_id: 125, station_key: "pushkin" },
    DualSwordCombo { product_id: 2534, left_id: 125, right_id: 126, station_key: "pushkin" },
    DualSwordCombo { product_id: 2535, left_id: 125, right_id: 128, station_key: "pushkin" },
    DualSwordCombo { product_id: 2536, left_id: 125, right_id: 127, station_key: "pushkin" },
    DualSwordCombo { product_id: 2537, left_id: 125, right_id: 130, station_key: "pushkin" },
    DualSwordCombo { product_id: 2538, left_id: 125, right_id: 129, station_key: "pushkin" },
    DualSwordCombo { product_id: 2539, left_id: 125, right_id: 2499, station_key: "pushkin" },
    DualSwordCombo { product_id: 2540, left_id: 126, right_id: 126, station_key: "pushkin" },
    DualSwordCombo { product_id: 2541, left_id: 126, right_id: 128, station_key: "pushkin" },
    DualSwordCombo { product_id: 2542, left_id: 126, right_id: 127, station_key: "pushkin" },
    DualSwordCombo { product_id: 2543, left_id: 126, right_id: 130, station_key: "pushkin" },
    DualSwordCombo { product_id: 2544, left_id: 126, right_id: 129, station_key: "pushkin" },
    DualSwordCombo { product_id: 2545, left_id: 126, right_id: 2499, station_key: "pushkin" },
    DualSwordCombo { product_id: 2546, left_id: 128, right_id: 128, station_key: "pushkin" },
    DualSwordCombo { product_id: 2547, left_id: 128, right_id: 127, station_key: "pushkin" },
    DualSwordCombo { product_id: 2548, left_id: 128, right_id: 130, station_key: "pushkin" },
    DualSwordCombo { product_id: 2549, left_id: 128, right_id: 129, station_key: "pushkin" },
    DualSwordCombo { product_id: 2550, left_id: 128, right_id: 2499, station_key: "pushkin" },
    DualSwordCombo { product_id: 2551, left_id: 127, right_id: 127, station_key: "pushkin" },
    DualSwordCombo { product_id: 2552, left_id: 127, right_id: 130, station_key: "pushkin" },
    DualSwordCombo { product_id: 2553, left_id: 127, right_id: 129, station_key: "pushkin" },
    DualSwordCombo { product_id: 2554, left_id: 127, right_id: 2499, station_key: "pushkin" },
    DualSwordCombo { product_id: 2555, left_id: 130, right_id: 130, station_key: "pushkin" },
    DualSwordCombo { product_id: 2556, left_id: 130, right_id: 129, station_key: "pushkin" },
    DualSwordCombo { product_id: 2557, left_id: 130, right_id: 2499, station_key: "pushkin" },
    DualSwordCombo { product_id: 2558, left_id: 129, right_id: 129, station_key: "pushkin" },
    DualSwordCombo { product_id: 2559, left_id: 129, right_id: 2499, station_key: "pushkin" },
    DualSwordCombo { product_id: 2560, left_id: 2499, right_id: 2499, station_key: "pushkin" },
    DualSwordCombo { product_id: 2561, left_id: 72, right_id: 72, station_key: "pushkin" },
    DualSwordCombo { product_id: 2562, left_id: 72, right_id: 73, station_key: "pushkin" },
    DualSwordCombo { product_id: 2563, left_id: 72, right_id: 74, station_key: "pushkin" },
    DualSwordCombo { product_id: 2564, left_id: 72, right_id: 131, station_key: "pushkin" },
    DualSwordCombo { product_id: 2565, left_id: 72, right_id: 133, station_key: "pushkin" },
    DualSwordCombo { product_id: 2572, left_id: 73, right_id: 73, station_key: "pushkin" },
    DualSwordCombo { product_id: 2573, left_id: 73, right_id: 74, station_key: "pushkin" },
    DualSwordCombo { product_id: 2574, left_id: 73, right_id: 131, station_key: "pushkin" },
    DualSwordCombo { product_id: 2575, left_id: 73, right_id: 133, station_key: "pushkin" },
    DualSwordCombo { product_id: 2582, left_id: 74, right_id: 74, station_key: "pushkin" },
    DualSwordCombo { product_id: 2583, left_id: 74, right_id: 131, station_key: "pushkin" },
    DualSwordCombo { product_id: 2584, left_id: 74, right_id: 133, station_key: "pushkin" },
    DualSwordCombo { product_id: 2591, left_id: 131, right_id: 131, station_key: "pushkin" },
    DualSwordCombo { product_id: 2592, left_id: 131, right_id: 133, station_key: "pushkin" },
    DualSwordCombo { product_id: 2599, left_id: 133, right_id: 133, station_key: "pushkin" },
    DualSwordCombo { product_id: 2576, left_id: 73, right_id: 75, station_key: "wilbert" },
    DualSwordCombo { product_id: 2579, left_id: 73, right_id: 134, station_key: "wilbert" },
    DualSwordCombo { product_id: 2580, left_id: 73, right_id: 77, station_key: "wilbert" },
    DualSwordCombo { product_id: 2585, left_id: 74, right_id: 75, station_key: "wilbert" },
    DualSwordCombo { product_id: 2588, left_id: 74, right_id: 134, station_key: "wilbert" },
    DualSwordCombo { product_id: 2589, left_id: 74, right_id: 77, station_key: "wilbert" },
    DualSwordCombo { product_id: 2593, left_id: 131, right_id: 75, station_key: "wilbert" },
    DualSwordCombo { product_id: 2596, left_id: 131, right_id: 134, station_key: "wilbert" },
    DualSwordCombo { product_id: 2597, left_id: 131, right_id: 77, station_key: "wilbert" },
    DualSwordCombo { product_id: 2600, left_id: 133, right_id: 75, station_key: "wilbert" },
    DualSwordCombo { product_id: 2603, left_id: 133, right_id: 134, station_key: "wilbert" },
    DualSwordCombo { product_id: 2604, left_id: 133, right_id: 77, station_key: "wilbert" },
    DualSwordCombo { product_id: 2606, left_id: 75, right_id: 75, station_key: "wilbert" },
    DualSwordCombo { product_id: 2609, left_id: 75, right_id: 134, station_key: "wilbert" },
    DualSwordCombo { product_id: 2610, left_id: 75, right_id: 77, station_key: "wilbert" },
    DualSwordCombo { product_id: 2621, left_id: 134, right_id: 134, station_key: "wilbert" },
    DualSwordCombo { product_id: 2622, left_id: 134, right_id: 77, station_key: "wilbert" },
    DualSwordCombo { product_id: 2624, left_id: 77, right_id: 77, station_key: "wilbert" },
    DualSwordCombo { product_id: 2581, left_id: 73, right_id: 135, station_key: "wilbert" },
    DualSwordCombo { product_id: 2590, left_id: 74, right_id: 135, station_key: "wilbert" },
    DualSwordCombo { product_id: 2598, left_id: 131, right_id: 135, station_key: "wilbert" },
    DualSwordCombo { product_id: 2605, left_id: 133, right_id: 135, station_key: "wilbert" },
    DualSwordCombo { product_id: 2611, left_id: 75, right_id: 135, station_key: "wilbert" },
    DualSwordCombo { product_id: 2623, left_id: 134, right_id: 135, station_key: "wilbert" },
    DualSwordCombo { product_id: 2625, left_id: 77, right_id: 135, station_key: "wilbert" },
    DualSwordCombo { product_id: 2626, left_id: 135, right_id: 135, station_key: "wilbert" },
    DualSwordCombo { product_id: 2566, left_id: 72, right_id: 75, station_key: "helton" },
    DualSwordCombo { product_id: 2567, left_id: 72, right_id: 132, station_key: "helton" },
    DualSwordCombo { product_id: 2568, left_id: 72, right_id: 76, station_key: "helton" },
    DualSwordCombo { product_id: 2569, left_id: 72, right_id: 134, station_key: "helton" },
    DualSwordCombo { product_id: 2570, left_id: 72, right_id: 77, station_key: "helton" },
    DualSwordCombo { product_id: 2577, left_id: 73, right_id: 132, station_key: "helton" },
    DualSwordCombo { product_id: 2578, left_id: 73, right_id: 76, station_key: "helton" },
    DualSwordCombo { product_id: 2586, left_id: 74, right_id: 132, station_key: "helton" },
    DualSwordCombo { product_id: 2587, left_id: 74, right_id: 76, station_key: "helton" },
    DualSwordCombo { product_id: 2594, left_id: 131, right_id: 132, station_key: "helton" },
    DualSwordCombo { product_id: 2595, left_id: 131, right_id: 76, station_key: "helton" },
    DualSwordCombo { product_id: 2601, left_id: 133, right_id: 132, station_key: "helton" },
    DualSwordCombo { product_id: 2602, left_id: 133, right_id: 76, station_key: "helton" },
    DualSwordCombo { product_id: 2571, left_id: 72, right_id: 135, station_key: "helton" },
    DualSwordCombo { product_id: 2607, left_id: 75, right_id: 132, station_key: "helton" },
    DualSwordCombo { product_id: 2608, left_id: 75, right_id: 76, station_key: "helton" },
    DualSwordCombo { product_id: 2612, left_id: 132, right_id: 132, station_key: "helton" },
    DualSwordCombo { product_id: 2613, left_id: 132, right_id: 76, station_key: "helton" },
    DualSwordCombo { product_id: 2614, left_id: 132, right_id: 134, station_key: "helton" },
    DualSwordCombo { product_id: 2615, left_id: 132, right_id: 77, station_key: "helton" },
    DualSwordCombo { product_id: 2617, left_id: 76, right_id: 76, station_key: "helton" },
    DualSwordCombo { product_id: 2618, left_id: 76, right_id: 134, station_key: "helton" },
    DualSwordCombo { product_id: 2619, left_id: 76, right_id: 77, station_key: "helton" },
    DualSwordCombo { product_id: 2616, left_id: 132, right_id: 135, station_key: "helton" },
    DualSwordCombo { product_id: 2620, left_id: 76, right_id: 135, station_key: "helton" },
    DualSwordCombo { product_id: 5233, left_id: 142, right_id: 142, station_key: "pushkin" },
    DualSwordCombo { product_id: 5705, left_id: 142, right_id: 79, station_key: "pushkin" },
    DualSwordCombo { product_id: 5706, left_id: 79, right_id: 79, station_key: "pushkin" },
    DualSwordCombo { product_id: 6580, left_id: 80, right_id: 2500, station_key: "pushkin" },
];

pub fn find_by_product(product_id: i32) -> Option<DualSwordCombo> {
    COMBINATIONS.iter().copied().find(|c| c.product_id == product_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_dual_sword_combo() {
        let c = find_by_product(2516).unwrap();
        assert_eq!(c.left_id, 123);
        assert_eq!(c.right_id, 123);
        assert_eq!(c.station_key, "pushkin");
    }
}
