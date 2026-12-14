//! Thin, typed, worker-safe Node-API bridge exposing `crates/l2-items-core` to Node.js.
//! Zero global mutable state, `#![forbid(unsafe_code)]`, zero JSON serialization.

use l2_items_core::{
    armor_sets, dual_swords, enchant_rules,
    equipment_skills::{
        condition_key_for_items, conditional_stats_for, resolve_item, situational_stats_for_items,
        stats_for, EvalContext,
    },
    equipment_skills_data::{CondEntryData, CondLevelData, CONDITIONAL_SKILL_STATS, ITEM_SKILLS, SKILLS},
    extractable_items, item_skills, npc_shop_buy_lists, recipe_items, utility_items,
};
use napi_derive::napi;

#[napi(object)]
pub struct StatKvJs {
    pub key: String,
    pub val: f64,
}

#[napi(object)]
pub struct CondEntryJs {
    pub actor_hp_percent_at_most: Option<f64>,
    pub behind_target: Option<bool>,
    pub stats: Vec<StatKvJs>,
}

fn map_cond_entry(entry: &CondEntryData) -> CondEntryJs {
    CondEntryJs {
        actor_hp_percent_at_most: entry.hp_at_most,
        behind_target: entry.behind_target,
        stats: entry
            .stats
            .iter()
            .map(|kv| StatKvJs {
                key: kv.key.to_string(),
                val: kv.val,
            })
            .collect(),
    }
}

#[napi(object)]
pub struct CondLevelJs {
    pub level: i32,
    pub entries: Vec<CondEntryJs>,
}

fn map_cond_levels(levels: &[CondLevelData]) -> Vec<CondLevelJs> {
    levels
        .iter()
        .map(|l| CondLevelJs {
            level: l.level,
            entries: l.entries.iter().map(map_cond_entry).collect(),
        })
        .collect()
}

#[napi(object)]
pub struct CondSkillJs {
    pub skill_id: i32,
    pub levels: Vec<CondLevelJs>,
}

#[napi(object)]
pub struct EquipItemSkillEntryJs {
    pub self_id: i32,
    pub skill_id: i32,
    pub level: i32,
    pub name: String,
    pub kind: String,
}

#[napi(object)]
pub struct SkillLevelJs {
    pub level: i32,
    pub stats: Vec<StatKvJs>,
}

#[napi(object)]
pub struct EquipSkillEntryJs {
    pub skill_id: i32,
    pub name: String,
    pub source: String,
    pub conditional: Vec<String>,
    pub levels: Vec<SkillLevelJs>,
}

#[napi(object)]
pub struct EquipmentCatalogJs {
    pub item_skills: Vec<EquipItemSkillEntryJs>,
    pub skills: Vec<EquipSkillEntryJs>,
    pub conditional_skill_stats: Vec<CondSkillJs>,
}

#[napi(object)]
pub struct EquipmentStatsResultJs {
    pub skill_id: i32,
    pub level: i32,
    pub name: String,
    pub source: String,
    pub conditional: Vec<String>,
    pub conditional_stats_levels: Vec<CondLevelJs>,
    pub stats: Vec<StatKvJs>,
}

#[napi]
pub fn items_equipment_catalog() -> EquipmentCatalogJs {
    EquipmentCatalogJs {
        item_skills: ITEM_SKILLS
            .iter()
            .map(|r| EquipItemSkillEntryJs {
                self_id: r.self_id,
                skill_id: r.skill_id,
                level: r.level,
                name: r.name.to_string(),
                kind: r.kind.to_string(),
            })
            .collect(),
        skills: SKILLS
            .iter()
            .map(|s| EquipSkillEntryJs {
                skill_id: s.skill_id,
                name: s.name.to_string(),
                source: s.source.to_string(),
                conditional: s.conditional.iter().map(|c| (*c).to_string()).collect(),
                levels: s
                    .levels
                    .iter()
                    .map(|l| SkillLevelJs {
                        level: l.level,
                        stats: l
                            .stats
                            .iter()
                            .map(|kv| StatKvJs {
                                key: kv.key.to_string(),
                                val: kv.val,
                            })
                            .collect(),
                    })
                    .collect(),
            })
            .collect(),
        conditional_skill_stats: CONDITIONAL_SKILL_STATS
            .iter()
            .map(|c| CondSkillJs {
                skill_id: c.skill_id,
                levels: map_cond_levels(c.levels),
            })
            .collect(),
    }
}

#[napi]
pub fn items_equipment_resolve_item(self_id: i32) -> Option<EquipItemSkillEntryJs> {
    resolve_item(self_id).map(|r| EquipItemSkillEntryJs {
        self_id: r.self_id,
        skill_id: r.skill_id,
        level: r.level,
        name: r.name.to_string(),
        kind: r.kind.to_string(),
    })
}

#[napi]
pub fn items_equipment_stats_for(
    skill_id: i32,
    level: i32,
    hp: Option<f64>,
    max_hp: Option<f64>,
    behind_target: Option<bool>,
) -> Option<EquipmentStatsResultJs> {
    stats_for(
        skill_id,
        level,
        EvalContext {
            hp,
            max_hp,
            behind_target,
        },
    )
    .map(|r| EquipmentStatsResultJs {
        skill_id: r.skill_id,
        level: r.level,
        name: r.name.to_string(),
        source: r.source.to_string(),
        conditional: r.conditional.iter().map(|c| (*c).to_string()).collect(),
        conditional_stats_levels: map_cond_levels(r.conditional_stats_levels),
        stats: r
            .stats
            .into_iter()
            .map(|(k, v)| StatKvJs {
                key: k.to_string(),
                val: v,
            })
            .collect(),
    })
}

#[napi]
pub fn items_equipment_conditional_stats_for(
    skill_id: i32,
    level: i32,
    hp: Option<f64>,
    max_hp: Option<f64>,
    behind_target: Option<bool>,
) -> Vec<StatKvJs> {
    conditional_stats_for(
        skill_id,
        level,
        EvalContext {
            hp,
            max_hp,
            behind_target,
        },
    )
    .into_iter()
    .map(|(k, v)| StatKvJs {
        key: k.to_string(),
        val: v,
    })
    .collect()
}

#[napi]
pub fn items_equipment_situational_stats(
    item_self_ids: Vec<i32>,
    hp: Option<f64>,
    max_hp: Option<f64>,
    behind_target: Option<bool>,
) -> Vec<StatKvJs> {
    situational_stats_for_items(
        &item_self_ids,
        EvalContext {
            hp,
            max_hp,
            behind_target,
        },
    )
    .into_iter()
    .map(|(k, v)| StatKvJs {
        key: k.to_string(),
        val: v,
    })
    .collect()
}

#[napi]
pub fn items_equipment_condition_key(
    item_self_ids: Vec<i32>,
    hp: Option<f64>,
    max_hp: Option<f64>,
) -> String {
    condition_key_for_items(
        &item_self_ids,
        EvalContext {
            hp,
            max_hp,
            behind_target: None,
        },
    )
}

#[napi(object)]
pub struct ItemSkillDefJs {
    pub self_id: i32,
    pub skill_id: i32,
    pub level: i32,
    pub consume: bool,
    pub handler: Option<String>,
    pub food_for: Vec<String>,
    pub teleport: Option<String>,
    pub npc_id: Option<i32>,
    pub summon_type: Option<i32>,
    pub grade: Option<String>,
}

#[napi]
pub fn items_item_skills_catalog() -> Vec<ItemSkillDefJs> {
    item_skills::ITEM_SKILLS
        .iter()
        .map(|d| ItemSkillDefJs {
            self_id: d.self_id,
            skill_id: d.skill_id,
            level: d.level,
            consume: d.consume,
            handler: d.handler.map(str::to_string),
            food_for: d.food_for.iter().map(|s| (*s).to_string()).collect(),
            teleport: d.teleport.map(str::to_string),
            npc_id: d.npc_id,
            summon_type: d.summon_type,
            grade: d.grade.map(str::to_string),
        })
        .collect()
}

#[napi]
pub fn items_item_skills_resolve(self_id: i32) -> Option<ItemSkillDefJs> {
    item_skills::resolve(self_id).map(|d| ItemSkillDefJs {
        self_id: d.self_id,
        skill_id: d.skill_id,
        level: d.level,
        consume: d.consume,
        handler: d.handler.map(str::to_string),
        food_for: d.food_for.iter().map(|s| (*s).to_string()).collect(),
        teleport: d.teleport.map(str::to_string),
        npc_id: d.npc_id,
        summon_type: d.summon_type,
        grade: d.grade.map(str::to_string),
    })
}

#[napi(object)]
pub struct ArmorSetDefJs {
    pub name: String,
    pub chest: i32,
    pub legs: i32,
    pub head: i32,
    pub gloves: i32,
    pub feet: i32,
    pub skill_id: i32,
    pub shield: i32,
    pub shield_skill_id: i32,
}

#[napi(object)]
pub struct ArmorSetCondEntryJs {
    pub weapon_kinds: Vec<String>,
    pub stats: Vec<StatKvJs>,
}

#[napi(object)]
pub struct ArmorSetSkillJs {
    pub skill_id: i32,
    pub name: String,
    pub stats: Vec<StatKvJs>,
    pub conditional_stats: Vec<ArmorSetCondEntryJs>,
}

#[napi(object)]
pub struct ArmorSetsCatalogJs {
    pub armor_sets: Vec<ArmorSetDefJs>,
    pub set_skills: Vec<ArmorSetSkillJs>,
}

#[napi]
pub fn items_armor_sets_catalog() -> ArmorSetsCatalogJs {
    ArmorSetsCatalogJs {
        armor_sets: armor_sets::ARMOR_SETS
            .iter()
            .map(|s| ArmorSetDefJs {
                name: s.name.to_string(),
                chest: s.chest,
                legs: s.legs,
                head: s.head,
                gloves: s.gloves,
                feet: s.feet,
                skill_id: s.skill_id,
                shield: s.shield,
                shield_skill_id: s.shield_skill_id,
            })
            .collect(),
        set_skills: armor_sets::SET_SKILLS
            .iter()
            .map(|sk| ArmorSetSkillJs {
                skill_id: sk.skill_id,
                name: sk.name.to_string(),
                stats: sk
                    .stats
                    .iter()
                    .map(|kv| StatKvJs {
                        key: kv.key.to_string(),
                        val: kv.val,
                    })
                    .collect(),
                conditional_stats: sk
                    .conditional_stats
                    .iter()
                    .map(|c| ArmorSetCondEntryJs {
                        weapon_kinds: c.weapon_kinds.iter().map(|w| (*w).to_string()).collect(),
                        stats: c
                            .stats
                            .iter()
                            .map(|kv| StatKvJs {
                                key: kv.key.to_string(),
                                val: kv.val,
                            })
                            .collect(),
                    })
                    .collect(),
            })
            .collect(),
    }
}

#[napi]
pub fn items_armor_sets_active_indices(equipped_ids: Vec<i32>) -> Vec<u32> {
    armor_sets::active_set_indices(&equipped_ids)
}

#[napi(object)]
pub struct DualSwordStationJs {
    pub key: String,
    pub id: String,
    pub npc_id: i32,
    pub npc_name: String,
    pub town_name: String,
    pub region_name: String,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
}

#[napi(object)]
pub struct DualSwordComboJs {
    pub product_id: i32,
    pub left_id: i32,
    pub right_id: i32,
    pub station_key: String,
}

#[napi(object)]
pub struct DualSwordsCatalogJs {
    pub recipe_id_offset: i32,
    pub stations: Vec<DualSwordStationJs>,
    pub combinations: Vec<DualSwordComboJs>,
}

#[napi]
pub fn items_dual_swords_catalog() -> DualSwordsCatalogJs {
    DualSwordsCatalogJs {
        recipe_id_offset: dual_swords::RECIPE_ID_OFFSET,
        stations: dual_swords::STATIONS
            .iter()
            .map(|st| DualSwordStationJs {
                key: st.key.to_string(),
                id: st.id.to_string(),
                npc_id: st.npc_id,
                npc_name: st.npc_name.to_string(),
                town_name: st.town_name.to_string(),
                region_name: st.region_name.to_string(),
                loc_x: st.loc_x,
                loc_y: st.loc_y,
                loc_z: st.loc_z,
            })
            .collect(),
        combinations: dual_swords::COMBINATIONS
            .iter()
            .map(|c| DualSwordComboJs {
                product_id: c.product_id,
                left_id: c.left_id,
                right_id: c.right_id,
                station_key: c.station_key.to_string(),
            })
            .collect(),
    }
}

#[napi(object)]
pub struct NpcShopEntryJs {
    pub self_id: i32,
    pub base_price: Option<f64>,
}

#[napi]
pub fn items_npc_shop_ids() -> Vec<i32> {
    npc_shop_buy_lists::npc_ids()
}

#[napi]
pub fn items_npc_shop_for_npc(npc_id: i32) -> Vec<NpcShopEntryJs> {
    npc_shop_buy_lists::fetch_for_npc(npc_id)
        .into_iter()
        .map(|e| NpcShopEntryJs {
            self_id: e.self_id,
            base_price: e.base_price,
        })
        .collect()
}

#[napi]
pub fn items_npc_shop_fallback(key: String) -> Vec<NpcShopEntryJs> {
    npc_shop_buy_lists::fetch_fallback(&key)
        .into_iter()
        .map(|e| NpcShopEntryJs {
            self_id: e.self_id,
            base_price: e.base_price,
        })
        .collect()
}

#[napi]
pub fn items_npc_shop_all_entries() -> Vec<NpcShopEntryJs> {
    npc_shop_buy_lists::all_entries()
        .into_iter()
        .map(|e| NpcShopEntryJs {
            self_id: e.self_id,
            base_price: e.base_price,
        })
        .collect()
}

#[napi(object)]
pub struct ExtractableItemAmountJs {
    pub self_id: i32,
    pub amount: i32,
}

#[napi(object)]
pub struct ExtractableProductGroupJs {
    pub self_id: Option<i32>,
    pub amount: Option<i32>,
    pub items: Option<Vec<ExtractableItemAmountJs>>,
    pub chance: f64,
}

#[napi(object)]
pub struct ExtractableEntryJs {
    pub self_id: i32,
    pub products: Vec<ExtractableProductGroupJs>,
}

#[napi]
pub fn items_parse_extractable_csv(content: String) -> Vec<ExtractableEntryJs> {
    extractable_items::parse_extractable_csv(&content)
        .into_iter()
        .map(|e| ExtractableEntryJs {
            self_id: e.self_id,
            products: e
                .products
                .into_iter()
                .map(|g| match g.single {
                    Some(s) => ExtractableProductGroupJs {
                        self_id: Some(s.self_id),
                        amount: Some(s.amount),
                        items: None,
                        chance: g.chance,
                    },
                    None => ExtractableProductGroupJs {
                        self_id: None,
                        amount: None,
                        items: Some(
                            g.items
                                .into_iter()
                                .map(|it| ExtractableItemAmountJs {
                                    self_id: it.self_id,
                                    amount: it.amount,
                                })
                                .collect(),
                        ),
                        chance: g.chance,
                    },
                })
                .collect(),
        })
        .collect()
}

#[napi]
pub fn items_roll_extractable_products(
    products: Vec<ExtractableProductGroupJs>,
    rng_val: f64,
) -> Vec<ExtractableItemAmountJs> {
    let parsed: Vec<extractable_items::ExtractableProductGroup> = products
        .into_iter()
        .map(|g| extractable_items::ExtractableProductGroup {
            single: match (g.self_id, g.amount) {
                (Some(self_id), Some(amount)) => {
                    Some(extractable_items::ExtractableItemAmount { self_id, amount })
                }
                _ => None,
            },
            items: g
                .items
                .unwrap_or_default()
                .into_iter()
                .map(|it| extractable_items::ExtractableItemAmount {
                    self_id: it.self_id,
                    amount: it.amount,
                })
                .collect(),
            chance: g.chance,
        })
        .collect();
    extractable_items::roll_products(&parsed, rng_val)
        .into_iter()
        .map(|it| ExtractableItemAmountJs {
            self_id: it.self_id,
            amount: it.amount,
        })
        .collect()
}

#[napi(object)]
pub struct RecipeItemAmountJs {
    pub self_id: i32,
    pub amount: i32,
}

#[napi(object)]
pub struct RecipeEntryJs {
    pub r#type: String,
    pub recipe_id: i32,
    pub recipe_item_id: i32,
    pub level: i32,
    pub materials: Vec<RecipeItemAmountJs>,
    pub product_id: i32,
    pub product_count: i32,
    pub npc_fee: Vec<RecipeItemAmountJs>,
    pub mp_cost: i32,
    pub success_rate: i32,
}

#[napi]
pub fn items_parse_recipes_csv(content: String) -> Vec<RecipeEntryJs> {
    recipe_items::parse_recipes_csv(&content)
        .into_iter()
        .map(|r| RecipeEntryJs {
            r#type: r.recipe_type.to_string(),
            recipe_id: r.recipe_id,
            recipe_item_id: r.recipe_item_id,
            level: r.level,
            materials: r
                .materials
                .into_iter()
                .map(|m| RecipeItemAmountJs {
                    self_id: m.self_id,
                    amount: m.amount,
                })
                .collect(),
            product_id: r.product_id,
            product_count: r.product_count,
            npc_fee: r
                .npc_fee
                .into_iter()
                .map(|m| RecipeItemAmountJs {
                    self_id: m.self_id,
                    amount: m.amount,
                })
                .collect(),
            mp_cost: r.mp_cost,
            success_rate: r.success_rate,
        })
        .collect()
}

#[napi(object)]
pub struct UtilityItemEntryJs {
    pub self_id: i32,
    pub handler: String,
}

#[napi]
pub fn items_resolve_utility_item(self_id: i32) -> Option<String> {
    utility_items::resolve_utility_item(self_id).map(str::to_string)
}

#[napi]
pub fn items_utility_item_entries() -> Vec<UtilityItemEntryJs> {
    utility_items::UTILITY_ITEMS
        .iter()
        .map(|&(self_id, handler)| UtilityItemEntryJs {
            self_id,
            handler: handler.to_string(),
        })
        .collect()
}

#[napi]
pub fn items_enchant_crystal_count(
    base: i32,
    grade: String,
    is_weapon: bool,
    enchant_level: i32,
) -> i32 {
    enchant_rules::crystal_count(base, &grade, is_weapon, enchant_level)
}

#[napi]
pub fn items_enchant_valid_target(
    category: Option<String>,
    scroll_target: Option<String>,
    item_grade: String,
    scroll_grade: String,
    self_id: i32,
    amount: i32,
) -> bool {
    enchant_rules::valid_enchant_target(
        category.as_deref(),
        scroll_target.as_deref(),
        &item_grade,
        &scroll_grade,
        self_id,
        amount,
    )
}

#[napi]
pub fn items_enchant_is_safe(
    category: Option<String>,
    slot: i32,
    level: i32,
    safe_max: i32,
    safe_max_full: i32,
) -> bool {
    enchant_rules::is_safe_enchant(category.as_deref(), slot, level, safe_max, safe_max_full)
}
