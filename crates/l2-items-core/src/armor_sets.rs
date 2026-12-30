//! Typed C4 armor set catalog, skill bonuses, and active-set matcher.

use crate::equipment_skills_data::StatKv;

#[derive(Clone, Copy, Debug)]
pub struct ArmorSetCondEntry {
    pub weapon_kinds: &'static [&'static str],
    pub stats: &'static [StatKv],
}

#[derive(Clone, Copy, Debug)]
pub struct ArmorSetDef {
    pub name: &'static str,
    pub chest: i32,
    pub legs: i32,
    pub head: i32,
    pub gloves: i32,
    pub feet: i32,
    pub skill_id: i32,
    pub shield: i32,
    pub shield_skill_id: i32,
}

#[derive(Clone, Copy, Debug)]
pub struct ArmorSetSkillDef {
    pub skill_id: i32,
    pub name: &'static str,
    pub stats: &'static [StatKv],
    pub conditional_stats: &'static [ArmorSetCondEntry],
}

pub const ARMOR_SETS: &[ArmorSetDef] = &[
    ArmorSetDef { name: "Wooden Breastplate Set", chest: 23, legs: 2386, head: 43, gloves: 0, feet: 0, skill_id: 3500, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Devotion Robe Set", chest: 1101, legs: 1104, head: 44, gloves: 0, feet: 0, skill_id: 3501, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Mithril Breastplate Set", chest: 58, legs: 59, head: 47, gloves: 0, feet: 0, skill_id: 3502, shield: 628, shield_skill_id: 3543 },
    ArmorSetDef { name: "Brigandine Set", chest: 352, legs: 2378, head: 2411, gloves: 0, feet: 0, skill_id: 3506, shield: 2493, shield_skill_id: 3544 },
    ArmorSetDef { name: "Reinforced Leather Set", chest: 394, legs: 416, head: 0, gloves: 0, feet: 2422, skill_id: 3503, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Manticore Skin Set", chest: 395, legs: 417, head: 0, gloves: 0, feet: 2424, skill_id: 3505, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Knowledge Set", chest: 436, legs: 469, head: 0, gloves: 2447, feet: 0, skill_id: 3504, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Mithril Robe Set", chest: 437, legs: 470, head: 0, gloves: 2450, feet: 0, skill_id: 3507, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Chain Mail Set", chest: 354, legs: 381, head: 2413, gloves: 0, feet: 0, skill_id: 3509, shield: 2495, shield_skill_id: 3545 },
    ArmorSetDef { name: "Composite Set", chest: 60, legs: 0, head: 517, gloves: 0, feet: 0, skill_id: 3512, shield: 107, shield_skill_id: 3546 },
    ArmorSetDef { name: "Full Plate Set", chest: 356, legs: 0, head: 2414, gloves: 0, feet: 0, skill_id: 3516, shield: 2497, shield_skill_id: 3547 },
    ArmorSetDef { name: "Mithril Light Set", chest: 397, legs: 2387, head: 0, gloves: 0, feet: 62, skill_id: 3508, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Plated Leather Set", chest: 398, legs: 418, head: 0, gloves: 0, feet: 2431, skill_id: 3511, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Theca Leather Set", chest: 400, legs: 420, head: 0, gloves: 0, feet: 2436, skill_id: 3514, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Drake Leather Set", chest: 401, legs: 0, head: 0, gloves: 0, feet: 2437, skill_id: 3515, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Karmian Robe Set", chest: 439, legs: 471, head: 0, gloves: 2454, feet: 0, skill_id: 3510, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Demon Robe Set", chest: 441, legs: 472, head: 0, gloves: 2459, feet: 0, skill_id: 3513, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Divine Robe Set", chest: 442, legs: 473, head: 0, gloves: 2463, feet: 0, skill_id: 3517, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Zubei Breastplate Set", chest: 357, legs: 383, head: 503, gloves: 5710, feet: 5726, skill_id: 3518, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Zubei Light Set", chest: 2384, legs: 2388, head: 503, gloves: 5711, feet: 5727, skill_id: 3520, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Zubei Robe Set", chest: 2397, legs: 2402, head: 503, gloves: 5712, feet: 5728, skill_id: 3522, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Avadon Heavy Set", chest: 2376, legs: 2379, head: 2415, gloves: 5714, feet: 5730, skill_id: 3519, shield: 673, shield_skill_id: 3548 },
    ArmorSetDef { name: "Avadon Light Set", chest: 2390, legs: 0, head: 2415, gloves: 5715, feet: 5731, skill_id: 3521, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Avadon Robe Set", chest: 2406, legs: 0, head: 2415, gloves: 5716, feet: 5732, skill_id: 3523, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Blue Wolf Heavy Set", chest: 358, legs: 2380, head: 2416, gloves: 5718, feet: 5734, skill_id: 3524, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Blue Wolf Light Set", chest: 2391, legs: 0, head: 2416, gloves: 5719, feet: 5735, skill_id: 3526, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Blue Wolf Robe Set", chest: 2398, legs: 2403, head: 2416, gloves: 5720, feet: 5736, skill_id: 3528, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Doom Heavy Set", chest: 2381, legs: 0, head: 2417, gloves: 5722, feet: 5738, skill_id: 3525, shield: 110, shield_skill_id: 3549 },
    ArmorSetDef { name: "Doom Light Set", chest: 2392, legs: 0, head: 2417, gloves: 5723, feet: 5739, skill_id: 3527, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Doom Robe Set", chest: 2399, legs: 2404, head: 2417, gloves: 5724, feet: 5740, skill_id: 3529, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Dark Crystal Heavy Set", chest: 365, legs: 388, head: 512, gloves: 5765, feet: 5777, skill_id: 3530, shield: 641, shield_skill_id: 3550 },
    ArmorSetDef { name: "Dark Crystal Light Set", chest: 2385, legs: 2389, head: 512, gloves: 5766, feet: 5778, skill_id: 3532, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Dark Crystal Robe Set", chest: 2407, legs: 0, head: 512, gloves: 5767, feet: 5779, skill_id: 3535, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Tallum Heavy Set", chest: 2382, legs: 0, head: 547, gloves: 5768, feet: 5780, skill_id: 3531, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Tallum Light Set", chest: 2393, legs: 0, head: 547, gloves: 5769, feet: 5781, skill_id: 3533, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Tallum Robe Set", chest: 2400, legs: 2405, head: 547, gloves: 5770, feet: 5782, skill_id: 3534, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Nightmare Heavy Set", chest: 374, legs: 0, head: 2418, gloves: 5771, feet: 5783, skill_id: 3536, shield: 2498, shield_skill_id: 3551 },
    ArmorSetDef { name: "Nightmare Light Set", chest: 2394, legs: 0, head: 2418, gloves: 5772, feet: 5784, skill_id: 3538, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Nightmare Robe Set", chest: 2408, legs: 0, head: 2418, gloves: 5773, feet: 5785, skill_id: 3540, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Majestic Heavy Set", chest: 2383, legs: 0, head: 2419, gloves: 5774, feet: 5786, skill_id: 3537, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Majestic Leather Set", chest: 2395, legs: 0, head: 2419, gloves: 5775, feet: 5787, skill_id: 3539, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Majestic Robe Set", chest: 2409, legs: 0, head: 2419, gloves: 5776, feet: 5788, skill_id: 3541, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Imperial Crusader Set", chest: 6373, legs: 6374, head: 6378, gloves: 6375, feet: 6376, skill_id: 3553, shield: 6377, shield_skill_id: 3554 },
    ArmorSetDef { name: "Draconic Leather Set", chest: 6379, legs: 0, head: 6382, gloves: 6380, feet: 6381, skill_id: 3555, shield: 0, shield_skill_id: 0 },
    ArmorSetDef { name: "Major Arcana Set", chest: 6383, legs: 0, head: 6386, gloves: 6384, feet: 6385, skill_id: 3556, shield: 0, shield_skill_id: 0 },
];

pub const SET_SKILLS: &[ArmorSetSkillDef] = &[
    ArmorSetSkillDef { skill_id: 3500, name: "Wooden Set", stats: &[StatKv { key: "pDefMul", val: 1.02 }, StatKv { key: "maxHpAdd", val: 41.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3501, name: "Devotion Set", stats: &[StatKv { key: "castSpdMul", val: 1.15 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3502, name: "Mithril Heavy Armor Set", stats: &[StatKv { key: "poisonVuln", val: 0.8 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3503, name: "Reinforced Leather Set", stats: &[StatKv { key: "maxMpAdd", val: 80.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3504, name: "Knowledge Set", stats: &[StatKv { key: "mAtkMul", val: 1.1 }, StatKv { key: "regMp", val: 0.95 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3505, name: "Manticore Set", stats: &[StatKv { key: "maxMpAdd", val: 92.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3506, name: "Brigandine Set", stats: &[StatKv { key: "pDefMul", val: 1.05 }, StatKv { key: "maxHpAdd", val: 153.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3507, name: "Elven Mithril Set", stats: &[StatKv { key: "runSpdAdd", val: 7.0 }, StatKv { key: "WIT", val: 1.0 }, StatKv { key: "INT", val: -1.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3508, name: "Mithril Light Armor Set", stats: &[StatKv { key: "pEvasionRateAdd", val: 4.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3509, name: "Chain Mail Set", stats: &[StatKv { key: "daggerWpnVuln", val: 0.9476 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3510, name: "Karmian Set", stats: &[StatKv { key: "pDefMul", val: 1.0524 }, StatKv { key: "castSpdMul", val: 1.15 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3511, name: "Plated Leather Set", stats: &[StatKv { key: "STR", val: 4.0 }, StatKv { key: "CON", val: -1.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3512, name: "Composite Heavy Armor Set", stats: &[StatKv { key: "weightPenaltyBonus", val: 5795.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3513, name: "Demon's Set", stats: &[StatKv { key: "maxHpAdd", val: -270.0 }, StatKv { key: "INT", val: 4.0 }, StatKv { key: "WIT", val: -1.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3514, name: "Theca Leather Light Armor Set", stats: &[StatKv { key: "pDefMul", val: 1.0524 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3515, name: "Drake Leather Set", stats: &[StatKv { key: "mDefMul", val: 1.0524 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3516, name: "Full Plate Set", stats: &[StatKv { key: "maxHpAdd", val: 270.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3517, name: "Divine Set", stats: &[StatKv { key: "pDefMul", val: 1.0524 }, StatKv { key: "maxMpAdd", val: 171.0 }, StatKv { key: "INT", val: -1.0 }, StatKv { key: "WIT", val: 1.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3518, name: "Zubei's Heavy Armor Set", stats: &[StatKv { key: "pDefMul", val: 1.0524 }, StatKv { key: "maxHpAdd", val: 294.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3519, name: "Avadon Breastplate Heavy Armor Set", stats: &[StatKv { key: "maxHpAdd", val: 294.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3520, name: "Zubei's Leather Shirt Light Armor Set", stats: &[StatKv { key: "pEvasionRateAdd", val: 4.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3521, name: "Avadon Light Armor Set", stats: &[StatKv { key: "mDefMul", val: 1.0525 }, StatKv { key: "weightPenaltyBonus", val: 5795.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3522, name: "Tunic of Zubei Robe Set", stats: &[StatKv { key: "mAtkMul", val: 1.1 }, StatKv { key: "regMp", val: 0.95 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3523, name: "Avadon Robe Set", stats: &[StatKv { key: "pDefMul", val: 1.0547 }, StatKv { key: "castSpdMul", val: 1.15 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3524, name: "Blue Wolf Heavy Armor Set", stats: &[StatKv { key: "runSpdAdd", val: 7.0 }, StatKv { key: "regHp", val: 1.0524 }, StatKv { key: "STR", val: 3.0 }, StatKv { key: "CON", val: -1.0 }, StatKv { key: "DEX", val: -2.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3525, name: "Doom Heavy Armor Set", stats: &[StatKv { key: "maxHpAdd", val: 320.0 }, StatKv { key: "breathAdd", val: 200_000.0 }, StatKv { key: "STR", val: -3.0 }, StatKv { key: "CON", val: 3.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3526, name: "Blue Wolf Light Armor Set", stats: &[StatKv { key: "pDefMul", val: 1.0524 }, StatKv { key: "castSpdMul", val: 1.15 }, StatKv { key: "INT", val: -2.0 }, StatKv { key: "MEN", val: 3.0 }, StatKv { key: "WIT", val: -1.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3527, name: "Doom Light Armor Set", stats: &[StatKv { key: "breathAdd", val: 200_000.0 }, StatKv { key: "pAtkMul", val: 1.027 }, StatKv { key: "regMp", val: 1.025 }, StatKv { key: "STR", val: -1.0 }, StatKv { key: "CON", val: -2.0 }, StatKv { key: "DEX", val: 3.0 }, StatKv { key: "poisonVuln", val: 0.8 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3528, name: "Blue Wolf Robe Set", stats: &[StatKv { key: "maxMpAdd", val: 206.0 }, StatKv { key: "regMp", val: 1.0524 }, StatKv { key: "INT", val: -2.0 }, StatKv { key: "MEN", val: -1.0 }, StatKv { key: "WIT", val: 3.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3529, name: "Doom Robe Set", stats: &[StatKv { key: "runSpdAdd", val: 7.0 }, StatKv { key: "breathAdd", val: 200_000.0 }, StatKv { key: "regMp", val: 1.0524 }, StatKv { key: "INT", val: 2.0 }, StatKv { key: "MEN", val: 1.0 }, StatKv { key: "WIT", val: -3.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3530, name: "Dark Crystal Breastplate Heavy Armor Set", stats: &[StatKv { key: "gainHpMul", val: 1.04 }, StatKv { key: "paralyzeVuln", val: 0.5 }, StatKv { key: "STR", val: -2.0 }, StatKv { key: "CON", val: 2.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3531, name: "Tallum Heavy Armor Set", stats: &[StatKv { key: "pAtkSpdMul", val: 1.08 }, StatKv { key: "weightPenaltyBonus", val: 5759.0 }, StatKv { key: "poisonVuln", val: 0.2 }, StatKv { key: "bleedVuln", val: 0.2 }, StatKv { key: "STR", val: 2.0 }, StatKv { key: "CON", val: -2.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3532, name: "Dark Crystal Light Armor Set", stats: &[StatKv { key: "pAtkSpdMul", val: 1.04 }, StatKv { key: "pAtkMul", val: 1.04 }, StatKv { key: "paralyzeVuln", val: 0.5 }, StatKv { key: "STR", val: 1.0 }, StatKv { key: "CON", val: -1.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3533, name: "Tallum Light Armor Set", stats: &[StatKv { key: "regMp", val: 1.08 }, StatKv { key: "maxMpAdd", val: 222.0 }, StatKv { key: "poisonVuln", val: 0.2 }, StatKv { key: "bleedVuln", val: 0.2 }, StatKv { key: "MEN", val: 2.0 }, StatKv { key: "WIT", val: -2.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3534, name: "Tallum Robe Set", stats: &[StatKv { key: "castSpdMul", val: 1.15 }, StatKv { key: "mDefMul", val: 1.08 }, StatKv { key: "poisonVuln", val: 0.2 }, StatKv { key: "bleedVuln", val: 0.2 }, StatKv { key: "INT", val: -2.0 }, StatKv { key: "WIT", val: 2.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3535, name: "Dark Crystal Robe Set", stats: &[StatKv { key: "pDefMul", val: 1.08 }, StatKv { key: "castSpdMul", val: 1.15 }, StatKv { key: "runSpdAdd", val: 7.0 }, StatKv { key: "cancelAdd", val: -50.0 }, StatKv { key: "paralyzeVuln", val: 0.5 }, StatKv { key: "WIT", val: 2.0 }, StatKv { key: "MEN", val: -2.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3536, name: "Nightmare Heavy Armor Set", stats: &[StatKv { key: "pAtkMul", val: 1.04 }, StatKv { key: "sleepVuln", val: 0.3 }, StatKv { key: "rootVuln", val: 0.3 }, StatKv { key: "CON", val: 2.0 }, StatKv { key: "DEX", val: -2.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3537, name: "Majestic Heavy Armor Set", stats: &[StatKv { key: "pAtkMul", val: 1.04 }, StatKv { key: "pAccuracyCombatAdd", val: 3.0 }, StatKv { key: "stunVuln", val: 0.5 }, StatKv { key: "STR", val: 2.0 }, StatKv { key: "CON", val: -2.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3538, name: "Nightmarish Leather Light Armor Set", stats: &[StatKv { key: "mDefMul", val: 1.04 }, StatKv { key: "sleepVuln", val: 0.3 }, StatKv { key: "rootVuln", val: 0.3 }, StatKv { key: "absorbDam", val: 3.0 }, StatKv { key: "DEX", val: 1.0 }, StatKv { key: "CON", val: -1.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3539, name: "Majestic Light Armor Set", stats: &[StatKv { key: "maxMpAdd", val: 240.0 }, StatKv { key: "weightPenaltyBonus", val: 5759.0 }, StatKv { key: "stunVuln", val: 0.5 }, StatKv { key: "DEX", val: 1.0 }, StatKv { key: "CON", val: -1.0 }], conditional_stats: &[ArmorSetCondEntry { weapon_kinds: &["Weapon.Bow", "Weapon.Crossbow"], stats: &[StatKv { key: "pAtkMul", val: 1.08 }] }] },
    ArmorSetSkillDef { skill_id: 3540, name: "Nightmare Robe Set", stats: &[StatKv { key: "regMp", val: 1.04 }, StatKv { key: "mAtkMul", val: 1.08 }, StatKv { key: "sleepVuln", val: 0.3 }, StatKv { key: "rootVuln", val: 0.3 }, StatKv { key: "INT", val: 2.0 }, StatKv { key: "WIT", val: -2.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3541, name: "Majestic Robe Set", stats: &[StatKv { key: "maxMpAdd", val: 240.0 }, StatKv { key: "castSpdMul", val: 1.15 }, StatKv { key: "regMp", val: 1.08 }, StatKv { key: "stunVuln", val: 0.5 }, StatKv { key: "MEN", val: 1.0 }, StatKv { key: "INT", val: -1.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3543, name: "Equipped with Shield", stats: &[StatKv { key: "maxHpAdd", val: 126.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3544, name: "Equipped with Shield", stats: &[StatKv { key: "maxHpAdd", val: 20.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3545, name: "Equipped with Shield", stats: &[StatKv { key: "maxHpAdd", val: 198.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3546, name: "Equipped with Shield", stats: &[StatKv { key: "mDefMul", val: 1.0526 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3547, name: "Equipped with Shield", stats: &[StatKv { key: "rShldMul", val: 1.0525 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3548, name: "Equipped with Shield", stats: &[StatKv { key: "rShldMul", val: 1.24 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3549, name: "Equipped with Shield", stats: &[StatKv { key: "rShldMul", val: 1.24 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3550, name: "Equipped with Shield", stats: &[StatKv { key: "rShldMul", val: 1.18 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3551, name: "Equipped with Shield", stats: &[StatKv { key: "reflectDam", val: 5.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3553, name: "Imperial Crusader Heavy Armor Set", stats: &[StatKv { key: "pDefMul", val: 1.08 }, StatKv { key: "maxHpAdd", val: 445.0 }, StatKv { key: "sleepVuln", val: 0.3 }, StatKv { key: "rootVuln", val: 0.3 }, StatKv { key: "DEX", val: -2.0 }, StatKv { key: "STR", val: 2.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3554, name: "Equipped with Shield", stats: &[StatKv { key: "poisonVuln", val: 0.2 }, StatKv { key: "bleedVuln", val: 0.2 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3555, name: "Draconic Light Armor Set", stats: &[StatKv { key: "pAtkSpdMul", val: 1.04 }, StatKv { key: "pAtkMul", val: 1.04 }, StatKv { key: "maxMpAdd", val: 289.0 }, StatKv { key: "weightPenaltyBonus", val: 5759.0 }, StatKv { key: "DEX", val: 1.0 }, StatKv { key: "STR", val: 1.0 }, StatKv { key: "CON", val: -2.0 }], conditional_stats: &[] },
    ArmorSetSkillDef { skill_id: 3556, name: "Major Arcana Robe Set", stats: &[StatKv { key: "mAtkMul", val: 1.17 }, StatKv { key: "runSpdAdd", val: 7.0 }, StatKv { key: "cancelAdd", val: -50.0 }, StatKv { key: "weightPenaltyBonus", val: 5759.0 }, StatKv { key: "WIT", val: 1.0 }, StatKv { key: "INT", val: 1.0 }, StatKv { key: "MEN", val: -2.0 }, StatKv { key: "stunVuln", val: 0.5 }], conditional_stats: &[] },
];

pub fn resolve_skill(skill_id: i32) -> Option<&'static ArmorSetSkillDef> {
    SET_SKILLS
        .binary_search_by_key(&skill_id, |s| s.skill_id)
        .ok()
        .map(|idx| &SET_SKILLS[idx])
}

pub fn active_set_indices(equipped_ids: &[i32]) -> Vec<u32> {
    let mut active = Vec::new();
    for &chest_id in equipped_ids {
        if chest_id <= 0 { continue; }
        for (idx, set) in ARMOR_SETS.iter().enumerate() {
            if set.chest != chest_id { continue; }
            let parts = [set.chest, set.legs, set.head, set.gloves, set.feet];
            if parts.iter().all(|&p| p == 0 || equipped_ids.contains(&p)) {
                active.push(idx as u32);
            }
        }
    }
    active
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wooden_set_matches_when_all_parts_equipped() {
        assert_eq!(active_set_indices(&[23, 2386, 43]), vec![0]);
        assert!(active_set_indices(&[23, 2386]).is_empty());
        assert!(resolve_skill(3500).is_some());
    }
}
