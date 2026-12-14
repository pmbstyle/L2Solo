//! Thin, worker-safe Node-API bridge exposing `l2_bot_ops_core::bot_roles` to Node.js.

use l2_bot_ops_core::bot_roles::{
    self, ActorRoleInput, ArmorViewRow, GearCatalog, GearCatalogItem, StopgapWeaponRow,
    WishSlotCandidate, CASTER_BUFFER_CLASSES, CRAFTER_CLASS_IDS, DWARF_CLASS_IDS,
    NECROMANCER_CLASSES, PARTY_MUSIC_CLASSES, ROLE_ARCHER_CLASSES, ROLE_BUFFER_CLASSES,
    ROLE_CRAFTER_CLASSES, ROLE_DAGGER_CLASSES, ROLE_HEALER_CLASSES, ROLE_MAGE_CLASSES,
    ROLE_SPOILER_CLASSES, ROLE_TANK_CLASSES, SPLIT_KIT_CLASSES, SPOILER_CLASS_IDS,
    SUMMONER_CLASSES,
};
use napi_derive::napi;

#[inline]
fn to_opt_i64(v: Option<f64>) -> Option<i64> {
    let n = v?;
    if n.is_finite() && n >= 0.0 && n.fract() == 0.0 && n <= 9_007_199_254_740_991.0 {
        Some(n as i64)
    } else {
        None
    }
}

#[inline]
fn to_opt_pos_i64(v: Option<f64>) -> Option<i64> {
    to_opt_i64(v).filter(|&id| id > 0)
}

#[inline]
fn role_input(
    class_id: Option<f64>,
    level: Option<f64>,
    bot_character_id: Option<f64>,
) -> ActorRoleInput {
    ActorRoleInput {
        class_id: to_opt_i64(class_id),
        level,
        bot_character_id: to_opt_pos_i64(bot_character_id),
    }
}

#[napi(object)]
pub struct BotRoleClassesJs {
    pub healer: Vec<i32>,
    pub buffer: Vec<i32>,
    pub tank: Vec<i32>,
    pub dagger: Vec<i32>,
    pub archer: Vec<i32>,
    pub mage: Vec<i32>,
    pub spoiler: Vec<i32>,
    pub crafter: Vec<i32>,
}

#[napi(object)]
pub struct BotRolesTablesJs {
    pub role_classes: BotRoleClassesJs,
    pub summoner_classes: Vec<i32>,
    pub necromancer_classes: Vec<i32>,
    pub dwarf_classes: Vec<i32>,
    pub spoiler_classes: Vec<i32>,
    pub crafter_classes: Vec<i32>,
    pub caster_buffer_classes: Vec<i32>,
    pub party_music_classes: Vec<i32>,
    pub split_kit_classes: Vec<i32>,
    pub static_infer_roles: Vec<String>,
    pub static_strict_roles: Vec<String>,
}

#[inline]
fn to_i32_vec(slice: &[i64]) -> Vec<i32> {
    slice.iter().map(|&v| v as i32).collect()
}

#[napi]
pub fn bot_roles_tables() -> BotRolesTablesJs {
    BotRolesTablesJs {
        role_classes: BotRoleClassesJs {
            healer: to_i32_vec(ROLE_HEALER_CLASSES),
            buffer: to_i32_vec(ROLE_BUFFER_CLASSES),
            tank: to_i32_vec(ROLE_TANK_CLASSES),
            dagger: to_i32_vec(ROLE_DAGGER_CLASSES),
            archer: to_i32_vec(ROLE_ARCHER_CLASSES),
            mage: to_i32_vec(ROLE_MAGE_CLASSES),
            spoiler: to_i32_vec(ROLE_SPOILER_CLASSES),
            crafter: to_i32_vec(ROLE_CRAFTER_CLASSES),
        },
        summoner_classes: to_i32_vec(SUMMONER_CLASSES),
        necromancer_classes: to_i32_vec(NECROMANCER_CLASSES),
        dwarf_classes: to_i32_vec(DWARF_CLASS_IDS),
        spoiler_classes: to_i32_vec(SPOILER_CLASS_IDS),
        crafter_classes: to_i32_vec(CRAFTER_CLASS_IDS),
        caster_buffer_classes: to_i32_vec(CASTER_BUFFER_CLASSES),
        party_music_classes: to_i32_vec(PARTY_MUSIC_CLASSES),
        split_kit_classes: to_i32_vec(SPLIT_KIT_CLASSES),
        static_infer_roles: (0..=118)
            .map(|c| {
                bot_roles::infer_role(&ActorRoleInput {
                    class_id: Some(c),
                    level: None,
                    bot_character_id: None,
                })
                .to_string()
            })
            .collect(),
        static_strict_roles: (0..=118)
            .map(|c| {
                let input = ActorRoleInput {
                    class_id: Some(c),
                    level: None,
                    bot_character_id: None,
                };
                for role in [
                    "healer", "buffer", "tank", "dagger", "archer", "mage", "spoiler", "crafter",
                ] {
                    if bot_roles::is_role(&input, role) {
                        return role.to_string();
                    }
                }
                String::new()
            })
            .collect(),
    }
}

#[napi]
pub fn bot_roles_role_class_id(class_id: Option<f64>) -> Option<f64> {
    bot_roles::role_class_id(to_opt_i64(class_id)).map(|v| v as f64)
}

#[napi]
pub fn bot_roles_kit_class_id(
    class_id: Option<f64>,
    level: Option<f64>,
    bot_character_id: Option<f64>,
) -> Option<f64> {
    bot_roles::kit_class_id(&role_input(class_id, level, bot_character_id)).map(|v| v as f64)
}

#[napi]
pub fn bot_roles_is_spoiler(
    class_id: Option<f64>,
    level: Option<f64>,
    bot_character_id: Option<f64>,
) -> bool {
    bot_roles::is_spoiler(&role_input(class_id, level, bot_character_id))
}

#[napi]
pub fn bot_roles_is_crafter_class(class_id: Option<f64>) -> bool {
    bot_roles::is_crafter_class(to_opt_i64(class_id))
}

#[napi]
pub fn bot_roles_infer_role(
    class_id: Option<f64>,
    level: Option<f64>,
    bot_character_id: Option<f64>,
) -> String {
    bot_roles::infer_role(&role_input(class_id, level, bot_character_id)).to_string()
}

#[napi]
pub fn bot_roles_table_role_for(
    explicit_role: Option<String>,
    fallback_class_id: Option<f64>,
    raw_class_id: Option<f64>,
    character_id: Option<f64>,
) -> String {
    bot_roles::table_role_for(
        explicit_role.as_deref(),
        to_opt_i64(fallback_class_id),
        to_opt_i64(raw_class_id),
        to_opt_pos_i64(character_id),
    )
}

#[napi]
pub fn bot_roles_combat_role_for(
    class_id: Option<f64>,
    level: Option<f64>,
    bot_character_id: Option<f64>,
) -> String {
    bot_roles::combat_role_for(&role_input(class_id, level, bot_character_id)).to_string()
}

#[napi]
pub fn bot_roles_is_role(
    class_id: Option<f64>,
    level: Option<f64>,
    bot_character_id: Option<f64>,
    role: String,
) -> bool {
    bot_roles::is_role(&role_input(class_id, level, bot_character_id), &role)
}

#[napi]
pub fn bot_roles_uses_caster_weapon_combat(
    class_id: Option<f64>,
    level: Option<f64>,
    bot_character_id: Option<f64>,
) -> bool {
    bot_roles::uses_caster_weapon_combat(&role_input(class_id, level, bot_character_id))
}

#[napi]
pub fn bot_roles_is_summoner(
    class_id: Option<f64>,
    level: Option<f64>,
    bot_character_id: Option<f64>,
) -> bool {
    bot_roles::is_summoner(&role_input(class_id, level, bot_character_id))
}

#[napi]
pub fn bot_roles_is_necromancer(class_id: Option<f64>) -> bool {
    bot_roles::is_necromancer(to_opt_i64(class_id))
}

#[napi]
pub fn bot_roles_is_healing_buffer(class_id: Option<f64>) -> bool {
    bot_roles::is_healing_buffer(to_opt_i64(class_id))
}

#[napi]
pub fn bot_roles_is_party_music_fighter(class_id: Option<f64>) -> bool {
    bot_roles::is_party_music_fighter(to_opt_i64(class_id))
}

#[napi]
pub fn bot_roles_is_party_caster_support(
    class_id: Option<f64>,
    level: Option<f64>,
    bot_character_id: Option<f64>,
) -> bool {
    bot_roles::is_party_caster_support(&role_input(class_id, level, bot_character_id))
}

#[napi]
pub fn bot_roles_should_rest_for_mana(
    class_id: Option<f64>,
    level: Option<f64>,
    bot_character_id: Option<f64>,
) -> bool {
    bot_roles::should_rest_for_mana(&role_input(class_id, level, bot_character_id))
}

#[napi]
pub fn bot_roles_needs_party_mana_recovery(
    class_id: Option<f64>,
    level: Option<f64>,
    bot_character_id: Option<f64>,
) -> bool {
    bot_roles::needs_party_mana_recovery(&role_input(class_id, level, bot_character_id))
}

#[napi]
pub fn bot_roles_is_ranged_role(role: String) -> bool {
    bot_roles::is_ranged_role(&role)
}

#[napi]
pub fn bot_roles_is_ranged_actor(
    class_id: Option<f64>,
    level: Option<f64>,
    bot_character_id: Option<f64>,
) -> bool {
    let role = bot_roles::infer_role(&role_input(class_id, level, bot_character_id));
    bot_roles::is_ranged_role(role)
}

#[napi]
pub fn bot_roles_has_melee_weapon(
    kind: String,
    name: String,
    p_atk: Option<f64>,
    m_atk: Option<f64>,
) -> bool {
    bot_roles::has_melee_weapon(&kind, &name, p_atk.unwrap_or(0.0), m_atk.unwrap_or(0.0))
}

#[napi]
pub fn bot_roles_party_role_stance(role: String) -> String {
    bot_roles::party_role_stance(&role).to_string()
}

// ---------------------------------------------------------------------------
// Weapon & Armor Compatibility + Gear Catalog / Planner
// ---------------------------------------------------------------------------

#[napi]
pub fn bot_gear_is_caster_role(role: Option<String>, class_id: Option<f64>) -> bool {
    bot_roles::is_caster_role(role.as_deref().unwrap_or(""), to_opt_i64(class_id))
}

#[napi]
pub fn bot_gear_is_fist_class(class_id: Option<f64>) -> bool {
    bot_roles::is_fist_class(to_opt_i64(class_id))
}

#[napi]
pub fn bot_gear_is_caster_weapon(
    kind: Option<String>,
    name: Option<String>,
    p_atk: Option<f64>,
    m_atk: Option<f64>,
) -> bool {
    bot_roles::is_caster_weapon(
        kind.as_deref().unwrap_or(""),
        name.as_deref().unwrap_or(""),
        p_atk.unwrap_or(0.0),
        m_atk.unwrap_or(0.0),
    )
}

#[napi]
pub fn bot_gear_score_weapon(
    p_atk: Option<f64>,
    m_atk: Option<f64>,
    role: Option<String>,
    class_id: Option<f64>,
) -> f64 {
    bot_roles::score_weapon(
        p_atk.unwrap_or(0.0),
        m_atk.unwrap_or(0.0),
        role.as_deref().unwrap_or(""),
        to_opt_i64(class_id),
    )
}

#[napi]
pub fn bot_gear_weapon_kinds_for(role: Option<String>, class_id: Option<f64>) -> Vec<String> {
    bot_roles::weapon_kinds_for(role.as_deref().unwrap_or(""), to_opt_i64(class_id))
        .into_iter()
        .map(str::to_string)
        .collect()
}

#[napi]
pub fn bot_gear_is_compatible_weapon(
    kind: Option<String>,
    role: Option<String>,
    class_id: Option<f64>,
) -> bool {
    bot_roles::is_compatible_weapon(
        kind.as_deref().unwrap_or(""),
        role.as_deref().unwrap_or(""),
        to_opt_i64(class_id),
    )
}

#[napi]
pub fn bot_gear_is_suitable_weapon(
    kind: Option<String>,
    name: Option<String>,
    p_atk: Option<f64>,
    m_atk: Option<f64>,
    role: Option<String>,
    class_id: Option<f64>,
) -> bool {
    bot_roles::is_suitable_weapon(
        kind.as_deref().unwrap_or(""),
        name.as_deref().unwrap_or(""),
        p_atk.unwrap_or(0.0),
        m_atk.unwrap_or(0.0),
        role.as_deref().unwrap_or(""),
        to_opt_i64(class_id),
    )
}

#[napi(object)]
pub struct StopgapWeaponRowJs {
    pub kind: Option<String>,
    pub p_atk: Option<f64>,
    pub m_atk: Option<f64>,
    pub price: Option<f64>,
    pub id: Option<f64>,
}

#[napi]
pub fn bot_gear_stopgap_weapon(
    rows: Vec<StopgapWeaponRowJs>,
    role: Option<String>,
    class_id: Option<f64>,
) -> Option<u32> {
    let core_rows: Vec<StopgapWeaponRow> = rows
        .into_iter()
        .map(|r| StopgapWeaponRow {
            kind: r.kind.unwrap_or_default(),
            p_atk: r.p_atk.unwrap_or(0.0),
            m_atk: r.m_atk.unwrap_or(0.0),
            price: r.price.unwrap_or(f64::NAN),
            id: r.id.unwrap_or(f64::NAN),
        })
        .collect();
    bot_roles::stopgap_weapon_index(
        &core_rows,
        role.as_deref().unwrap_or(""),
        to_opt_i64(class_id),
    )
    .map(|idx| idx as u32)
}

#[napi(object)]
pub struct ArmorViewRowJs {
    pub id: Option<f64>,
    pub slot: Option<i32>,
    pub p_def: Option<f64>,
    pub mp: Option<f64>,
    pub price: Option<f64>,
}

impl ArmorViewRowJs {
    fn into_core(self) -> ArmorViewRow {
        ArmorViewRow {
            id: self.id.unwrap_or(f64::NAN),
            slot: self.slot.unwrap_or(0),
            p_def: self.p_def.unwrap_or(0.0),
            mp: self.mp.unwrap_or(0.0),
            price: self.price.unwrap_or(0.0),
        }
    }
}

#[napi(object)]
pub struct ArmorOptimizePickJs {
    pub from_available: bool,
    pub index: u32,
}

#[napi]
pub fn bot_gear_armor_complete_sets(ids: Vec<f64>) -> Vec<u32> {
    bot_roles::complete_set_indices(&ids)
        .into_iter()
        .map(|idx| idx as u32)
        .collect()
}

#[napi]
pub fn bot_gear_armor_score(
    items: Vec<ArmorViewRowJs>,
    role: Option<String>,
    class_id: Option<f64>,
) -> f64 {
    let rows: Vec<ArmorViewRow> = items.into_iter().map(ArmorViewRowJs::into_core).collect();
    bot_roles::score_armor(&rows, role.as_deref().unwrap_or(""), to_opt_i64(class_id))
}

#[napi]
pub fn bot_gear_armor_optimize(
    baseline: Vec<ArmorViewRowJs>,
    available: Vec<ArmorViewRowJs>,
    role: Option<String>,
    class_id: Option<f64>,
    budget: Option<f64>,
) -> Vec<ArmorOptimizePickJs> {
    let base_rows: Vec<ArmorViewRow> = baseline.into_iter().map(ArmorViewRowJs::into_core).collect();
    let avail_rows: Vec<ArmorViewRow> =
        available.into_iter().map(ArmorViewRowJs::into_core).collect();
    bot_roles::optimize_armor(
        &base_rows,
        &avail_rows,
        role.as_deref().unwrap_or(""),
        to_opt_i64(class_id),
        budget.unwrap_or(f64::INFINITY),
    )
    .into_iter()
    .map(|p| ArmorOptimizePickJs {
        from_available: p.from_available,
        index: p.index as u32,
    })
    .collect()
}

#[napi]
pub fn bot_gear_is_named_item(name: Option<String>) -> bool {
    bot_roles::is_named_item(name.as_deref().unwrap_or(""))
}

#[napi(object)]
pub struct WishSlotCandidateJs {
    pub index: u32,
    pub score: Option<f64>,
    pub price: Option<f64>,
    pub self_id: Option<f64>,
    pub rank: Option<String>,
}

#[napi(object)]
pub struct WishSlotSortedJs {
    pub indices: Vec<u32>,
    pub scores: Vec<f64>,
    pub ranks: Vec<i32>,
}

#[napi]
pub fn bot_gear_sort_wish_slot(entries: Vec<WishSlotCandidateJs>) -> WishSlotSortedJs {
    let core_entries: Vec<WishSlotCandidate> = entries
        .into_iter()
        .map(|e| WishSlotCandidate {
            index: e.index,
            score: e.score.unwrap_or(f64::NAN),
            price: e.price.unwrap_or(f64::NAN),
            self_id: e.self_id.unwrap_or(f64::NAN),
            rank: e.rank.unwrap_or_else(|| "none".to_string()),
        })
        .collect();
    let sorted = bot_roles::sort_wish_slot(core_entries);
    WishSlotSortedJs {
        indices: sorted.indices,
        scores: sorted.scores,
        ranks: sorted.ranks,
    }
}

#[napi(object)]
pub struct GearCatalogItemJs {
    pub self_id: Option<f64>,
    pub name: Option<String>,
    pub kind: Option<String>,
    pub price: Option<f64>,
    pub slot: Option<i32>,
    pub rank: Option<String>,
    pub p_atk: Option<f64>,
    pub m_atk: Option<f64>,
    pub p_def: Option<f64>,
    pub m_def: Option<f64>,
    pub max_mp: Option<f64>,
}

#[napi(object)]
pub struct GearPlanEntryJs {
    pub self_id: f64,
    pub name: String,
    pub amount: i32,
    pub equipped: bool,
    pub slot: i32,
}

#[napi(object)]
pub struct GearPlanResultJs {
    pub rank: String,
    pub role: String,
    pub style: String,
    pub items: Vec<GearPlanEntryJs>,
}

#[napi]
pub struct BotGearCatalog {
    inner: GearCatalog,
}

#[napi]
impl BotGearCatalog {
    #[napi(constructor)]
    pub fn new(items: Vec<GearCatalogItemJs>) -> Self {
        let core_items: Vec<GearCatalogItem> = items
            .into_iter()
            .map(|i| GearCatalogItem {
                self_id: i.self_id.unwrap_or(f64::NAN),
                name: i.name.unwrap_or_default(),
                kind: i.kind.unwrap_or_default(),
                price: i.price.unwrap_or(0.0),
                slot: i.slot.unwrap_or(0),
                rank: i.rank.unwrap_or_else(|| "none".to_string()),
                p_atk: i.p_atk.unwrap_or(0.0),
                m_atk: i.m_atk.unwrap_or(0.0),
                p_def: i.p_def.unwrap_or(0.0),
                m_def: i.m_def.unwrap_or(0.0),
                max_mp: i.max_mp.unwrap_or(0.0),
            })
            .collect();
        Self {
            inner: GearCatalog::new(core_items),
        }
    }

    #[napi]
    pub fn build_plan(&self, class_id: f64, level: f64, role: String) -> GearPlanResultJs {
        let cid = to_opt_i64(Some(class_id)).unwrap_or(-1);
        let plan = self.inner.build_plan(cid, level, &role);
        GearPlanResultJs {
            rank: plan.rank,
            role: plan.role,
            style: plan.style,
            items: plan
                .items
                .into_iter()
                .map(|e| GearPlanEntryJs {
                    self_id: e.self_id,
                    name: e.name,
                    amount: e.amount,
                    equipped: e.equipped,
                    slot: e.slot,
                })
                .collect(),
        }
    }
}
