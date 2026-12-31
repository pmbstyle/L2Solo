//! Recipe book registration (`UseItem` on recipe scrolls), `RecipeBookOpen` (`0xac`),
//! `RecipeItemMakeInfo` (`0xae`), and `RecipeItemMakeSelf` (`0xaf`).

use l2_c4_protocol::economy_responses::{
    encode_recipe_book_item_list, encode_recipe_item_make_info, encode_recipe_shop_item_info,
    encode_recipe_shop_manage_list, encode_recipe_shop_sell_list,
};
use l2_c4_protocol::game_responses::{encode_action_failed, encode_recipe_shop_msg};
use l2_c4_protocol::wire::js_num_to_wire_i32;
use l2_items_core::recipe_items::RecipeItemAmount;
use l2_items_core::store_craft::{
    build_material_plan as build_material_plan_core,
    check_craft_limits as check_craft_limits_core,
    check_manufacture_batch,
    craft_level_for as craft_level_for_core,
    store_row_count_allowed, store_title_length_valid,
    strip_recipe_scroll_material,
    CraftInventoryItem, MAX_STORE_TITLE_CHARS,
};
use l2_world_data::ADENA_ITEM_ID;

use crate::persistence::{AddItemSpec, ItemRecord};

use super::aoi::broadcast_to_player_and_viewers;
use super::items::refresh_actor_equipment_and_stats;
use super::private_store::{
    can_manage_store, clear_viewer_windows, send_ex_storage_max_count, set_posture,
    PRIVATE_STORE_MANUFACTURE, PRIVATE_STORE_MANUFACTURE_MANAGE, PRIVATE_STORE_NONE,
};
use super::*;

const CREATE_ITEM_SKILL_ID: i32 = 172;
const CREATE_COMMON_ITEM_SKILL_ID: i32 = 1320;
const EXPAND_INVENTORY_SKILL_ID: i32 = 1372;
const MAX_MANUFACTURE_ENTRIES: usize = 100;
const MANUFACTURE_INTERACT_RANGE: f64 = 150.0;
const MANUFACTURE_CRAFT_RANGE: f64 = 300.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PlayerManufactureEntry {
    pub recipe_id: i32,
    pub price: i64,
}

#[derive(Clone, Debug, Default)]
pub(super) struct PlayerManufactureShop {
    pub dwarven: bool,
    pub title: String,
    pub entries: Vec<PlayerManufactureEntry>,
}

fn total_adena_of(items: &[ItemRecord]) -> i64 {
    items
        .iter()
        .filter(|it| it.self_id == ADENA_ITEM_ID && !it.equipped && it.amount > 0)
        .map(|it| it.amount)
        .fold(0i64, i64::saturating_add)
}

fn encode_manufacture_sell_list_for(
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    buyer_id: i64,
    crafter_id: i64,
    shop: &PlayerManufactureShop,
) -> Option<Vec<u8>> {
    let snap = state.hot_world.get_entity(crafter_id as u32)?;
    let adena = {
        let st = store.lock().ok()?;
        let ch = st.character_by_id(buyer_id)?;
        total_adena_of(&ch.items)
    };
    let mut entries = Vec::with_capacity(shop.entries.len() * 2);
    for e in &shop.entries {
        entries.push(f64::from(e.recipe_id));
        entries.push(e.price as f64);
    }
    Some(encode_recipe_shop_sell_list(
        crafter_id as f64,
        f64::from(snap.mp.max(0.0)),
        f64::from(snap.max_mp.max(0.0)),
        adena as f64,
        &entries,
    ))
}

#[inline]
fn has_recipe(session: &ConnSession, recipe_id: i32) -> bool {
    session.dwarven_recipes.contains(&recipe_id) || session.common_recipes.contains(&recipe_id)
}

fn craft_inventory_views(items: &[ItemRecord]) -> Vec<CraftInventoryItem> {
    items
        .iter()
        .map(|it| CraftInventoryItem {
            id: it.id,
            self_id: it.self_id,
            amount: it.amount,
            enchant: i32::from(it.enchant),
            equipped: it.equipped,
        })
        .collect()
}

fn craft_level_for(
    world_data: &LoadedWorldData,
    session: &ConnSession,
    actor: &PlayerActorView,
    dwarven: bool,
) -> i32 {
    let known = if dwarven {
        session.known_skills.get(&CREATE_ITEM_SKILL_ID).map(|&(lv, _)| lv)
    } else {
        session
            .known_skills
            .get(&CREATE_COMMON_ITEM_SKILL_ID)
            .map(|&(lv, _)| lv)
    };
    let is_crafter = world_data
        .class_motion
        .get(&(actor.class_id as u32))
        .is_some_and(|m| m.is_crafter);
    craft_level_for_core(dwarven, known, is_crafter, actor.level)
}

fn build_material_plan(
    world_data: &LoadedWorldData,
    items: &[ItemRecord],
    materials: &[RecipeItemAmount],
) -> Option<(Vec<(i64, u32, i64)>, f64)> {
    let views = craft_inventory_views(items);
    build_material_plan_core(&views, materials, |sid| {
        world_data
            .item_wire
            .get(&sid)
            .map(|w| w.mass)
            .unwrap_or(0.0)
    })
}

#[allow(clippy::too_many_arguments)]
fn check_craft_limits(
    items: &[ItemRecord],
    consumed: &[(i64, u32, i64)],
    consumed_load: f64,
    product_self_id: u32,
    product_count: i64,
    product_stackable: bool,
    product_mass: f64,
    inv_limit: i32,
    current_load: f64,
    max_load: f64,
) -> bool {
    let views = craft_inventory_views(items);
    check_craft_limits_core(
        &views,
        consumed,
        consumed_load,
        product_self_id,
        product_count,
        product_stackable,
        product_mass,
        inv_limit,
        current_load,
        max_load,
    )
}

fn send_make_info_packet(
    state: &mut WorldState,
    conn_id: u64,
    recipe_id: i32,
    dwarven: bool,
    mp: f64,
    max_mp: f64,
    status: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let pkt = encode_recipe_item_make_info(
        recipe_id,
        dwarven,
        js_num_to_wire_i32(mp.max(0.0)),
        js_num_to_wire_i32(max_mp.max(0.0)),
        status,
    );
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

/// Opens the Dwarven (`1321`) or Common (`1322`) recipe book from either the
/// `RecipeBookOpen (0xac)` client request or direct active-skill invocation.
pub(super) fn open_recipe_book_from_skill(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    conn_id: u64,
    dwarven: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((can_open, max_mp, recipe_ids)) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| {
            let actor = s.actor.as_ref()?;
            let snap = state.hot_world.get_entity(actor.char_id as u32)?;
            let level = craft_level_for(world_data, s, actor, dwarven);
            let can_open = actor.private_store_type == 0 && level > 0;
            let ids = if dwarven {
                s.dwarven_recipes.clone()
            } else {
                s.common_recipes.clone()
            };
            Some((can_open, f64::from(snap.max_mp), ids))
        })
    else {
        return false;
    };

    if !can_open {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return false;
    }

    let pkt = encode_recipe_book_item_list(
        dwarven,
        js_num_to_wire_i32(max_mp.max(0.0)),
        &recipe_ids,
    );
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    true
}

/// Opens the Dwarven recipe book for skill `1321` (`i_open_dwarf_recipebook`).
pub(super) fn open_dwarf_recipe_book_from_skill(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    open_recipe_book_from_skill(world_data, state, conn_id, true, outbound)
}

/// Opens the Common recipe book for skill `1322` (`i_open_common_recipebook`).
pub(super) fn open_common_recipe_book_from_skill(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    open_recipe_book_from_skill(world_data, state, conn_id, false, outbound)
}

impl GameRuntime {
    pub(super) fn on_use_recipe_item(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        item_id: i64,
        self_id: u32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(recipe) = self.world_data.recipe_by_item_id(self_id).cloned() else {
            return;
        };
        let dwarven = recipe.recipe_type == "dwarven";

        let Some((char_id, can_learn, should_register)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let actor = s.actor.as_ref()?;
                let snap = state.hot_world.get_entity(actor.char_id as u32)?;
                let alive = (snap.flags & FLAG_ALIVE) != 0;
                let in_combat = (snap.flags & FLAG_COMBAT) != 0;
                let busy = s.active_enchant_item.is_some()
                    || s.active_trade.is_some()
                    || s.active_merchant_trade.is_some()
                    || s.fishing.is_some()
                    || actor.private_store_type != 0
                    || s.combat.is_active()
                    || s.skill_approach.is_some()
                    || in_combat;
                if !alive || busy {
                    return Some((actor.char_id, false, false));
                }
                let already = has_recipe(s, recipe.recipe_id);
                let craft_lv = craft_level_for(&self.world_data, s, actor, dwarven);
                let outcome = l2_items_core::store_craft::evaluate_recipe_scroll_learn(
                    already,
                    craft_lv,
                    recipe.level,
                    1,
                )?;
                Some((actor.char_id, true, outcome.learnable))
            })
        else {
            return;
        };

        if !can_learn {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        if should_register {
            let persisted = {
                let Ok(mut st) = self.store.lock() else {
                    return;
                };
                st.register_recipe_from_item(char_id, item_id, recipe.recipe_id, recipe.recipe_type)
                    .is_ok()
            };
            if !persisted {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                let book = if dwarven {
                    &mut session.dwarven_recipes
                } else {
                    &mut session.common_recipes
                };
                if !book.contains(&recipe.recipe_id) {
                    book.push(recipe.recipe_id);
                }
            }
        }

        refresh_actor_equipment_and_stats(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            true,
            true,
            true,
            outbound,
        );
    }

    pub(super) fn on_recipe_book_open(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        dwarven: bool,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let _ = open_recipe_book_from_skill(&self.world_data, state, conn_id, dwarven, outbound);
    }

    /// Handles `RequestRecipeBookItemDelete` (`0xad`): removes a learned recipe from the
    /// character's recipe book and shortcut bar, then refreshes `RecipeBookItemList` (`0xd6`).
    pub(super) fn on_request_recipe_book_item_delete(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        recipe_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, blocked, in_dwarven, in_common, max_mp)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let actor = s.actor.as_ref()?;
                let snap = state.hot_world.get_entity(actor.char_id as u32)?;
                let blocked = (snap.flags & l2_hot_world_core::FLAG_ALIVE) == 0
                    || s.active_trade.is_some()
                    || s.active_merchant_trade.is_some()
                    || s.fishing.is_some()
                    || actor.private_store_type == PRIVATE_STORE_MANUFACTURE
                    || actor.private_store_type == PRIVATE_STORE_MANUFACTURE_MANAGE;
                Some((
                    actor.char_id,
                    blocked,
                    s.dwarven_recipes.contains(&recipe_id),
                    s.common_recipes.contains(&recipe_id),
                    f64::from(snap.max_mp),
                ))
            })
        else {
            return;
        };
        if recipe_id <= 0 || blocked || (!in_dwarven && !in_common) {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
        let shortcuts_after = {
            let Ok(mut st) = self.store.lock() else {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            };
            let outcome = match st.delete_character_recipe_with_shortcuts_atomic(char_id, recipe_id)
            {
                Ok(outcome) => outcome,
                Err(err) => {
                    eprintln!(
                        "l2-server: failed to delete recipe {recipe_id} for char {char_id}: {err}"
                    );
                    queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                    return;
                }
            };
            if !outcome.recipe_deleted {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            }
            (outcome.removed_shortcuts > 0).then(|| st.shortcuts_for_character(char_id))
        };
        let (dwarven_after, common_after, skills_snapshot) = {
            let Some(session) = state.sessions.get_mut(&conn_id) else {
                return;
            };
            session.dwarven_recipes.retain(|&id| id != recipe_id);
            session.common_recipes.retain(|&id| id != recipe_id);
            let skills: Vec<(i32, i32, bool)> = session
                .known_skills
                .iter()
                .map(|(&id, &(lv, passive))| (id, lv, passive))
                .collect();
            (
                session.dwarven_recipes.clone(),
                session.common_recipes.clone(),
                skills,
            )
        };
        if in_dwarven {
            let pkt = encode_recipe_book_item_list(
                true,
                js_num_to_wire_i32(max_mp.max(0.0)),
                &dwarven_after,
            );
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        }
        if in_common {
            let pkt = encode_recipe_book_item_list(
                false,
                js_num_to_wire_i32(max_mp.max(0.0)),
                &common_after,
            );
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        }
        if let Some(shortcuts) = shortcuts_after {
            let sc_pkt = super::packets::build_shortcut_init_packet(&shortcuts, &skills_snapshot);
            queue_send(&mut state.sessions, conn_id, &sc_pkt, outbound);
        }
    }

    pub(super) fn on_recipe_item_make_info(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        recipe_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((dwarven, known, mp, max_mp)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let actor = s.actor.as_ref()?;
                let snap = state.hot_world.get_entity(actor.char_id as u32)?;
                let recipe = self.world_data.recipe_by_id(recipe_id)?;
                Some((
                    recipe.recipe_type == "dwarven",
                    has_recipe(s, recipe.recipe_id),
                    f64::from(snap.mp),
                    f64::from(snap.max_mp),
                ))
            })
        else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        if !known {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        send_make_info_packet(state, conn_id, recipe_id, dwarven, mp, max_mp, -1, outbound);
    }
}

/// Handles canonical C4 `bypass -h recipe [dwarven|common|<recipe_id>]`.
pub(super) fn handle_bypass_recipe(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let arg = parts.get(1).copied().unwrap_or("dwarven");
    match arg {
        "" | "dwarven" => runtime.on_recipe_book_open(state, conn_id, true, outbound),
        "common" => runtime.on_recipe_book_open(state, conn_id, false, outbound),
        "book" => match parts.get(2).copied().unwrap_or("0") {
            "0" | "dwarven" => runtime.on_recipe_book_open(state, conn_id, true, outbound),
            "1" | "common" => runtime.on_recipe_book_open(state, conn_id, false, outbound),
            _ => {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
        },
        other => {
            if let Ok(recipe_id) = other.parse::<i32>()
                && recipe_id > 0
            {
                runtime.on_recipe_item_make_info(state, conn_id, recipe_id, outbound);
            } else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
        }
    }
}

/// Handles canonical C4 `bypass -h recipenpc [list [page]|<recipe_id>]` (read-only NPC recipe browser).
pub(super) fn handle_bypass_recipe_npc(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(talk_obj_id) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        let talk = s.active_npc_talk.as_ref()?;
        let npc = state.npc_world.npcs.get(&talk.object_id)?;
        if npc.dead || npc.template.self_id != talk.self_id {
            return None;
        }
        let psnap = state.hot_world.get_entity(actor.char_id as u32)?;
        if (psnap.flags & FLAG_ALIVE) == 0 {
            return None;
        }
        let nsnap = state.hot_world.get_entity(talk.object_id)?;
        let dx = f64::from(psnap.x) - f64::from(nsnap.x);
        let dy = f64::from(psnap.y) - f64::from(nsnap.y);
        let dz = (f64::from(psnap.z) - f64::from(nsnap.z)).abs();
        let r = super::npc_dialog::TALK_RANGE;
        (dx * dx + dy * dy <= r * r && dz <= r).then_some(talk.object_id)
    }) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };

    const PAGE_SIZE: usize = 20;
    let sub = parts.get(1).copied().unwrap_or("list");
    if let Ok(recipe_id) = sub.parse::<i32>()
        && recipe_id > 0
        && let Some(rec) = runtime.world_data.recipe_by_id(recipe_id)
    {
        let prod_name = u32::try_from(rec.product_id)
            .ok()
            .and_then(|id| runtime.world_data.static_world.get_item_meta(id))
            .map_or("Unknown", |m| m.name.as_str());
        let mut html = format!(
            "<html><body><center><font color=\"LEVEL\">Recipe #{}</font></center><br>\
             Type: {} | Lv.{} | Product: {} x{} (id {})<br>\
             MP Cost: {} | Success Rate: {}%<br><br>Ingredients:<br>",
            rec.recipe_id,
            rec.recipe_type,
            rec.level,
            super::npc_dialog::html_esc(prod_name),
            rec.product_count,
            rec.product_id,
            rec.mp_cost,
            rec.success_rate,
        );
        for mat in &rec.materials {
            let mname = u32::try_from(mat.self_id)
                .ok()
                .and_then(|id| runtime.world_data.static_world.get_item_meta(id))
                .map_or("Item", |m| m.name.as_str());
            html.push_str(&format!(
                "- {} (id {}) x{}<br>",
                super::npc_dialog::html_esc(mname),
                mat.self_id,
                mat.amount
            ));
        }
        html.push_str(&format!(
            "<br><a action=\"bypass -h recipe {}\">Open Craft Window</a><br>\
             <a action=\"bypass -h recipenpc list 0\">Back to Recipe List</a></body></html>",
            rec.recipe_id
        ));
        super::npc_dialog::send_npc_html(&mut state.sessions, conn_id, talk_obj_id, &html, outbound);
        return;
    }

    if sub != "list" && sub != "" {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let req_page = parts
        .get(2)
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let mut ids: Vec<i32> = runtime.world_data.recipes_by_id.keys().copied().collect();
    ids.sort_unstable();
    let total_pages = ids.len().div_ceil(PAGE_SIZE).max(1);
    let page = req_page.min(total_pages - 1);
    let start = page * PAGE_SIZE;
    let end = (start + PAGE_SIZE).min(ids.len());
    let mut html = format!(
        "<html><body><center><font color=\"LEVEL\">NPC Recipe Catalog (Page {}/{total_pages})</font></center><br>",
        page + 1
    );
    for rid in &ids[start..end] {
        if let Some(rec) = runtime.world_data.recipe_by_id(*rid) {
            let prod_name = u32::try_from(rec.product_id)
                .ok()
                .and_then(|id| runtime.world_data.static_world.get_item_meta(id))
                .map_or("Item", |m| m.name.as_str());
            html.push_str(&format!(
                "<a action=\"bypass -h recipenpc {rid}\">#{} {} ({}, Lv.{})</a><br>",
                rec.recipe_id,
                super::npc_dialog::html_esc(prod_name),
                rec.recipe_type,
                rec.level
            ));
        }
    }
    html.push_str("<br>");
    if page > 0 {
        html.push_str(&format!(
            "<a action=\"bypass -h recipenpc list {}\">Prev</a> ",
            page - 1
        ));
    }
    if page + 1 < total_pages {
        html.push_str(&format!(
            "<a action=\"bypass -h recipenpc list {}\">Next</a>",
            page + 1
        ));
    }
    html.push_str("<br><a action=\"bypass -h recipe dwarven\">Dwarven Recipe Book</a> | ");
    html.push_str("<a action=\"bypass -h recipe common\">Common Recipe Book</a></body></html>");
    super::npc_dialog::send_npc_html(&mut state.sessions, conn_id, talk_obj_id, &html, outbound);
}

impl GameRuntime {
    pub(super) fn on_recipe_item_make_self(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        recipe_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(recipe) = self.world_data.recipe_by_id(recipe_id).cloned() else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let dwarven = recipe.recipe_type == "dwarven";

        let Some((
            char_id,
            race,
            expand_inv_level,
            cur_load,
            max_load,
            can_craft,
            hp,
            max_hp,
            mp,
            max_mp,
            cp,
            max_cp,
        )) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let actor = s.actor.as_ref()?;
                let snap = state.hot_world.get_entity(actor.char_id as u32)?;
                let alive = (snap.flags & FLAG_ALIVE) != 0;
                let in_combat = (snap.flags & FLAG_COMBAT) != 0;
                let busy = s.active_enchant_item.is_some()
                    || s.active_trade.is_some()
                    || s.active_merchant_trade.is_some()
                    || s.fishing.is_some()
                    || actor.private_store_type != 0
                    || s.combat.is_active()
                    || s.skill_approach.is_some()
                    || in_combat;
                let level_ok = craft_level_for(&self.world_data, s, actor, dwarven) >= recipe.level;
                let known = has_recipe(s, recipe.recipe_id);
                let can_craft = alive && !busy && known && level_ok;
                let expand_lv = crate::warehouse_limits::effective_expand_inventory_level(
                    s.known_skills
                        .get(&EXPAND_INVENTORY_SKILL_ID)
                        .map_or(0, |&(lv, _)| lv),
                    s.known_skills
                        .get(&crate::warehouse_limits::EXTRA_INVENTORY_SKILL_ID)
                        .map_or(0, |&(lv, _)| lv),
                );
                Some((
                    actor.char_id,
                    actor.race,
                    expand_lv,
                    actor.cur_load,
                    actor.max_load,
                    can_craft,
                    f64::from(snap.hp),
                    f64::from(snap.max_hp),
                    f64::from(snap.mp),
                    f64::from(snap.max_mp),
                    f64::from(snap.cp),
                    f64::from(snap.max_cp),
                ))
            })
        else {
            return;
        };

        if !can_craft {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let fail_with_info = |state: &mut WorldState, outbound: &mut Vec<OutboundCmd>| {
            send_make_info_packet(state, conn_id, recipe.recipe_id, dwarven, mp, max_mp, 0, outbound);
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        };

        let Some(product_wire) = u32::try_from(recipe.product_id)
            .ok()
            .and_then(|pid| self.world_data.item_wire.get(&pid))
        else {
            fail_with_info(state, outbound);
            return;
        };

        let (mp_ok, next_mp) =
            l2_items_core::store_craft::check_craft_mp(mp, f64::from(recipe.mp_cost.max(0)));
        if !mp_ok {
            fail_with_info(state, outbound);
            return;
        }
        let inv_limit = inventory_limit(race, expand_inv_level);
        let raw_roll = state.npc_world.rng.next_f64();
        let roll_percent = if raw_roll.is_finite() {
            (raw_roll.clamp(0.0, 1.0 - f64::EPSILON) * 100.0).floor() as i64
        } else {
            99
        };
        let success = l2_items_core::store_craft::evaluate_craft_success_roll(
            i64::from(recipe.success_rate),
            roll_percent,
        )
        .success;

        let product_spec = AddItemSpec {
            self_id: product_wire.self_id,
            name: product_wire.name.clone(),
            amount: i64::from(recipe.product_count),
            enchant: 0,
            slot: product_wire.slot as i32,
            stackable: product_wire.stackable,
        };

        let persisted = {
            let Ok(mut st) = self.store.lock() else {
                fail_with_info(state, outbound);
                return;
            };
            let Some(ch) = st.character_by_id(char_id) else {
                fail_with_info(state, outbound);
                return;
            };
            let Some((consumed, consumed_load)) =
                build_material_plan(&self.world_data, &ch.items, &recipe.materials)
            else {
                drop(st);
                fail_with_info(state, outbound);
                return;
            };
            if consumed.iter().any(|&(row_id, _, _)| {
                let pet_locked =
                    super::summon::is_pet_control_item_locked(state, &st, char_id, row_id);
                !l2_items_core::eligibility::is_craft_material_allowed(pet_locked, true)
            }) {
                drop(st);
                fail_with_info(state, outbound);
                return;
            }
            if !check_craft_limits(
                &ch.items,
                &consumed,
                consumed_load,
                product_wire.self_id,
                i64::from(recipe.product_count),
                product_wire.stackable,
                product_wire.mass,
                inv_limit,
                cur_load,
                max_load,
            ) {
                drop(st);
                fail_with_info(state, outbound);
                return;
            }
            st.craft_items(
                char_id,
                &consumed,
                if success { Some(&product_spec) } else { None },
                next_mp,
                inv_limit,
            )
            .is_ok()
        };

        if !persisted {
            fail_with_info(state, outbound);
            return;
        }

        let _ = state.hot_world.set_vitals(
            char_id as u32,
            hp as f32,
            max_hp as f32,
            next_mp as f32,
            max_mp as f32,
            cp as f32,
            max_cp as f32,
        );

        let refreshed = refresh_actor_equipment_and_stats(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            false,
            false,
            false,
            outbound,
        );
        if let Some((ch, view)) = refreshed {
            let status_pkt = build_self_vitals_and_load_status_update(
                char_id as i32,
                hp,
                max_hp,
                next_mp,
                max_mp,
                cp,
                max_cp,
                view.cur_load,
                view.max_load,
            );
            queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);
            let items_pkt = build_items_list_sorted_packet(false, &ch.items);
            queue_send(&mut state.sessions, conn_id, &items_pkt, outbound);
        }

        send_make_info_packet(
            state,
            conn_id,
            recipe.recipe_id,
            dwarven,
            next_mp,
            max_mp,
            i32::from(success),
            outbound,
        );
    }

    /// Handles `RequestRecipeShopManageList` (`0xb0`) and `ActionUse` `0x25` / `0x33`.
    pub(super) fn on_recipe_shop_manage_list(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        requested_dwarven: Option<bool>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if !can_manage_store(state, conn_id) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let Some((char_id, dwarven, mp, max_mp, recipe_ids, prev_entries)) =
            state.sessions.get_mut(&conn_id).and_then(|s| {
                let actor = s.actor.as_ref()?;
                let dwarf_lv = craft_level_for(&self.world_data, s, actor, true);
                let common_lv = craft_level_for(&self.world_data, s, actor, false);
                let dwarven = match requested_dwarven {
                    Some(true) if dwarf_lv > 0 => true,
                    Some(false) if common_lv > 0 => false,
                    Some(_) => return None,
                    None if dwarf_lv > 0 => true,
                    None if common_lv > 0 => false,
                    None => return None,
                };
                let snap = state.hot_world.get_entity(actor.char_id as u32)?;
                s.active_warehouse = None;
                s.active_enchant_item = None;
                s.active_multisell = None;
                s.private_store = None;
                let char_id = actor.char_id;
                let shop = s.manufacture_shop.get_or_insert_with(|| PlayerManufactureShop {
                    dwarven,
                    title: String::new(),
                    entries: Vec::new(),
                });
                if shop.dwarven != dwarven {
                    *shop = PlayerManufactureShop {
                        dwarven,
                        title: String::new(),
                        entries: Vec::new(),
                    };
                }
                let recipe_ids: Vec<f64> = if dwarven {
                    s.dwarven_recipes.iter().map(|&id| f64::from(id)).collect()
                } else {
                    s.common_recipes.iter().map(|&id| f64::from(id)).collect()
                };
                let mut entries = Vec::with_capacity(shop.entries.len() * 2);
                for e in &shop.entries {
                    entries.push(f64::from(e.recipe_id));
                    entries.push(e.price as f64);
                }
                if let Some(a) = s.actor.as_mut() {
                    a.private_store_type = PRIVATE_STORE_MANUFACTURE_MANAGE;
                }
                Some((
                    char_id,
                    dwarven,
                    f64::from(snap.mp.max(0.0)),
                    f64::from(snap.max_mp.max(0.0)),
                    recipe_ids,
                    entries,
                ))
            })
        else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        clear_viewer_windows(state, char_id);
        set_posture(state, conn_id, false, outbound);
        refresh_actor_equipment_and_stats(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            true,
            true,
            false,
            outbound,
        );
        send_ex_storage_max_count(state, conn_id, outbound);
        let pkt = encode_recipe_shop_manage_list(dwarven, mp, max_mp, &recipe_ids, &prev_entries);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    /// Handles `RequestRecipeShopMessageSet` (`0xb1`).
    pub(super) fn on_recipe_shop_message_set(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        title: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, clean_title)) = state.sessions.get_mut(&conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = s.actor.as_ref()?;
            if actor.private_store_type != PRIVATE_STORE_MANUFACTURE_MANAGE
                && actor.private_store_type != PRIVATE_STORE_MANUFACTURE
            {
                return None;
            }
            let cleaned: String = title
                .trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(MAX_STORE_TITLE_CHARS)
                .collect();
            if !store_title_length_valid(cleaned.chars().count() as i64) {
                return None;
            }
            let shop = s.manufacture_shop.as_mut()?;
            shop.title = cleaned.clone();
            Some((actor.char_id, cleaned))
        }) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let pkt = encode_recipe_shop_msg(char_id as i32, &clean_title);
        broadcast_to_player_and_viewers(state, conn_id, &pkt, outbound);
    }

    /// Handles `RequestRecipeShopListSet` (`0xb2`).
    pub(super) fn on_recipe_shop_list_set(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        pairs_flat: Option<Vec<i32>>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        // Malformed packet: explicit silent guard.
        let Some(pairs) = pairs_flat else {
            return;
        };
        if pairs.is_empty() {
            self.on_recipe_shop_manage_quit(state, conn_id, outbound);
            return;
        }
        if pairs.len() % 2 != 0
            || !store_row_count_allowed(
                MAX_MANUFACTURE_ENTRIES as i64,
                (pairs.len() / 2) as i64,
            )
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        if !can_manage_store(state, conn_id) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let Some((char_id, title)) = state.sessions.get_mut(&conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = s.actor.as_ref()?;
            if actor.private_store_type != PRIVATE_STORE_MANUFACTURE_MANAGE {
                return None;
            }
            let snap = state.hot_world.get_entity(actor.char_id as u32)?;
            if (snap.flags & FLAG_ALIVE) == 0 {
                return None;
            }
            let dwarven = s.manufacture_shop.as_ref()?.dwarven;
            let craft_lv = craft_level_for(&self.world_data, s, actor, dwarven);
            if craft_lv <= 0 {
                return None;
            }
            let book = if dwarven {
                &s.dwarven_recipes
            } else {
                &s.common_recipes
            };
            let mut entries = Vec::with_capacity(pairs.len() / 2);
            let mut seen = HashSet::with_capacity(pairs.len() / 2);
            for chunk in pairs.chunks_exact(2) {
                let recipe_id = chunk[0];
                let price = i64::from(chunk[1]);
                if recipe_id <= 0
                    || price < 0
                    || !seen.insert(recipe_id)
                    || !book.contains(&recipe_id)
                {
                    return None;
                }
                let recipe = self.world_data.recipe_by_id(recipe_id)?;
                let has_product = recipe.product_count > 0
                    && u32::try_from(recipe.product_id)
                        .ok()
                        .is_some_and(|pid| self.world_data.item_wire.contains_key(&pid));
                if recipe.level > craft_lv || !has_product {
                    return None;
                }
                entries.push(PlayerManufactureEntry { recipe_id, price });
            }
            let title = s
                .manufacture_shop
                .as_ref()
                .map(|m| m.title.clone())
                .unwrap_or_default();
            if let Some(m) = s.manufacture_shop.as_mut() {
                m.entries = entries;
            }
            let char_id = actor.char_id;
            if let Some(a) = s.actor.as_mut() {
                a.private_store_type = PRIVATE_STORE_MANUFACTURE;
            }
            Some((char_id, title))
        }) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        set_posture(state, conn_id, true, outbound);
        refresh_actor_equipment_and_stats(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            true,
            true,
            false,
            outbound,
        );
        let msg_pkt = encode_recipe_shop_msg(char_id as i32, &title);
        broadcast_to_player_and_viewers(state, conn_id, &msg_pkt, outbound);
    }

    /// Handles `RequestRecipeShopManageQuit` (`0xb3`).
    pub(super) fn on_recipe_shop_manage_quit(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(char_id) = state.sessions.get_mut(&conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = s.actor.as_mut()?;
            if actor.private_store_type != PRIVATE_STORE_MANUFACTURE
                && actor.private_store_type != PRIVATE_STORE_MANUFACTURE_MANAGE
            {
                return None;
            }
            actor.private_store_type = PRIVATE_STORE_NONE;
            s.manufacture_shop = None;
            Some(actor.char_id)
        }) else {
            return;
        };

        set_posture(state, conn_id, false, outbound);
        refresh_actor_equipment_and_stats(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            true,
            true,
            false,
            outbound,
        );
        clear_viewer_windows(state, char_id);
    }

    /// Handles `RequestRecipeShopManageCancel` (`0xb4`).
    ///
    /// Cancels an active manufacture setup window (`PRIVATE_STORE_MANUFACTURE_MANAGE`)
    /// or clears a buyer's viewed manufacture shop window without closing an already
    /// open workshop (`PRIVATE_STORE_MANUFACTURE`).
    pub(super) fn on_recipe_shop_manage_cancel(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let exited_manage = state.sessions.get_mut(&conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            if let Some(actor) = s.actor.as_mut()
                && actor.private_store_type == PRIVATE_STORE_MANUFACTURE_MANAGE
            {
                actor.private_store_type = PRIVATE_STORE_NONE;
                s.manufacture_shop = None;
                return Some(actor.char_id);
            }
            s.viewed_manufacture_crafter = None;
            None
        });
        let Some(char_id) = exited_manage else {
            return;
        };

        set_posture(state, conn_id, false, outbound);
        refresh_actor_equipment_and_stats(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            true,
            true,
            false,
            outbound,
        );
        clear_viewer_windows(state, char_id);
    }

    /// Opens a crafter's manufacture recipe sell list when a visitor interacts with them.
    pub(super) fn on_interact_with_manufacture_shop(
        &self,
        state: &mut WorldState,
        buyer_conn_id: u64,
        crafter_conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(buyer_id) = state.sessions.get(&buyer_conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            Some(s.actor.as_ref()?.char_id)
        }) else {
            return;
        };
        let Some((crafter_id, shop)) = state.sessions.get(&crafter_conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = s.actor.as_ref()?;
            if actor.private_store_type != PRIVATE_STORE_MANUFACTURE {
                return None;
            }
            let shop = s.manufacture_shop.clone()?;
            if shop.entries.is_empty() {
                return None;
            }
            Some((actor.char_id, shop))
        }) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, buyer_conn_id, &fail, outbound);
            return;
        };
        let (Some(bsnap), Some(csnap)) = (
            state.hot_world.get_entity(buyer_id as u32),
            state.hot_world.get_entity(crafter_id as u32),
        ) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, buyer_conn_id, &fail, outbound);
            return;
        };
        let dx = f64::from(bsnap.x) - f64::from(csnap.x);
        let dy = f64::from(bsnap.y) - f64::from(csnap.y);
        let dz = f64::from(bsnap.z) - f64::from(csnap.z);
        if (csnap.flags & FLAG_ALIVE) == 0
            || (dx * dx + dy * dy + dz * dz) > (MANUFACTURE_INTERACT_RANGE * MANUFACTURE_INTERACT_RANGE)
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, buyer_conn_id, &fail, outbound);
            return;
        }

        if let Some(buyer_s) = state.sessions.get_mut(&buyer_conn_id) {
            buyer_s.active_npc_shop = None;
            buyer_s.active_npc_sell_shop = None;
            buyer_s.active_merchant_trade = None;
            buyer_s.viewed_manufacture_crafter = Some(crafter_id);
        }

        let Some(list_pkt) =
            encode_manufacture_sell_list_for(&self.store, state, buyer_id, crafter_id, &shop)
        else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, buyer_conn_id, &fail, outbound);
            return;
        };
        let msg_pkt = encode_recipe_shop_msg(crafter_id as i32, &shop.title);
        queue_send(&mut state.sessions, buyer_conn_id, &msg_pkt, outbound);
        queue_send(&mut state.sessions, buyer_conn_id, &list_pkt, outbound);
    }

    /// Handles `RequestRecipeShopMakeInfo` (`0xb5`).
    pub(super) fn on_recipe_shop_make_info(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        crafter_id: i32,
        recipe_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let crafter_id_i64 = i64::from(crafter_id);
        let Some((buyer_id, crafter_conn_id)) = state.sessions.get(&conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let buyer_id = s.actor.as_ref()?.char_id;
            if buyer_id == crafter_id_i64 || s.fishing.is_some() {
                return None;
            }
            let c_conn = *state.char_to_conn.get(&crafter_id_i64)?;
            Some((buyer_id, c_conn))
        }) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let (Some(bsnap), Some(csnap)) = (
            state.hot_world.get_entity(buyer_id as u32),
            state.hot_world.get_entity(crafter_id_i64 as u32),
        ) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let dx = f64::from(bsnap.x) - f64::from(csnap.x);
        let dy = f64::from(bsnap.y) - f64::from(csnap.y);
        let dz = f64::from(bsnap.z) - f64::from(csnap.z);
        let preview_fee = state.sessions.get(&crafter_conn_id).and_then(|cs| {
            cs.manufacture_shop
                .as_ref()?
                .entries
                .iter()
                .find(|e| e.recipe_id == recipe_id)
                .map(|e| e.price)
        });
        let listed = (bsnap.flags & FLAG_ALIVE) != 0
            && (csnap.flags & FLAG_ALIVE) != 0
            && (dx * dx + dy * dy + dz * dz) <= (MANUFACTURE_CRAFT_RANGE * MANUFACTURE_CRAFT_RANGE)
            && state.sessions.get(&crafter_conn_id).is_some_and(|cs| {
                cs.phase == ConnPhase::InWorld
                    && cs
                        .actor
                        .as_ref()
                        .is_some_and(|a| a.private_store_type == PRIVATE_STORE_MANUFACTURE)
            })
            && preview_fee.is_some();
        if !listed || self.world_data.recipe_by_id(recipe_id).is_none() {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let pkt = encode_recipe_shop_item_info(
            crafter_id,
            recipe_id,
            js_num_to_wire_i32(f64::from(csnap.mp.max(0.0))),
            js_num_to_wire_i32(f64::from(csnap.max_mp.max(0.0))),
            -1,
            i32::try_from(preview_fee.unwrap_or(0).max(0)).unwrap_or(i32::MAX),
        );
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    /// Handles `RequestRecipeShopMakeItem` (`0xb6`).
    pub(super) fn on_recipe_shop_make_item(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        crafter_id: i32,
        recipe_id: i32,
        _unknown: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let crafter_id_i64 = i64::from(crafter_id);
        let Some(recipe) = self.world_data.recipe_by_id(recipe_id).cloned() else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let Some(product_wire) = (recipe.product_count > 0)
            .then(|| u32::try_from(recipe.product_id).ok())
            .flatten()
            .and_then(|pid| self.world_data.item_wire.get(&pid))
        else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        let Some((buyer_id, buyer_race, buyer_expand_inv, buyer_cur_load, buyer_max_load, crafter_conn_id)) =
            state.sessions.get(&conn_id).and_then(|s| {
                if s.phase != ConnPhase::InWorld {
                    return None;
                }
                let actor = s.actor.as_ref()?;
                if actor.char_id == crafter_id_i64
                    || actor.private_store_type != PRIVATE_STORE_NONE
                    || s.viewed_manufacture_crafter != Some(crafter_id_i64)
                {
                    return None;
                }
                let snap = state.hot_world.get_entity(actor.char_id as u32)?;
                let alive = (snap.flags & FLAG_ALIVE) != 0;
                let in_combat = (snap.flags & FLAG_COMBAT) != 0;
                if !alive
                    || in_combat
                    || s.fishing.is_some()
                    || s.active_trade.is_some()
                    || s.active_enchant_item.is_some()
                    || s.combat.is_active()
                    || s.skill_approach.is_some()
                {
                    return None;
                }
                let c_conn = *state.char_to_conn.get(&crafter_id_i64)?;
                let expand_lv = crate::warehouse_limits::effective_expand_inventory_level(
                    s.known_skills
                        .get(&EXPAND_INVENTORY_SKILL_ID)
                        .map_or(0, |&(lv, _)| lv),
                    s.known_skills
                        .get(&crate::warehouse_limits::EXTRA_INVENTORY_SKILL_ID)
                        .map_or(0, |&(lv, _)| lv),
                );
                Some((
                    actor.char_id,
                    actor.race,
                    expand_lv,
                    actor.cur_load,
                    actor.max_load,
                    c_conn,
                ))
            })
        else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        let Some((crafter_hp, crafter_max_hp, crafter_mp, crafter_max_mp, crafter_cp, crafter_max_cp, fee)) =
            state.sessions.get(&crafter_conn_id).and_then(|cs| {
                if cs.phase != ConnPhase::InWorld {
                    return None;
                }
                let ca = cs.actor.as_ref()?;
                if ca.private_store_type != PRIVATE_STORE_MANUFACTURE {
                    return None;
                }
                let shop = cs.manufacture_shop.as_ref()?;
                let craft_lv = craft_level_for(&self.world_data, cs, ca, shop.dwarven);
                let book = if shop.dwarven {
                    &cs.dwarven_recipes
                } else {
                    &cs.common_recipes
                };
                if craft_lv < recipe.level || !book.contains(&recipe_id) {
                    return None;
                }
                let entry = shop.entries.iter().find(|e| e.recipe_id == recipe_id)?;
                let csnap = state.hot_world.get_entity(crafter_id_i64 as u32)?;
                let bsnap = state.hot_world.get_entity(buyer_id as u32)?;
                let dx = f64::from(bsnap.x) - f64::from(csnap.x);
                let dy = f64::from(bsnap.y) - f64::from(csnap.y);
                let dz = f64::from(bsnap.z) - f64::from(csnap.z);
                if (csnap.flags & FLAG_ALIVE) == 0
                    || (dx * dx + dy * dy + dz * dz) > (MANUFACTURE_CRAFT_RANGE * MANUFACTURE_CRAFT_RANGE)
                {
                    return None;
                }
                Some((
                    f64::from(csnap.hp),
                    f64::from(csnap.max_hp),
                    f64::from(csnap.mp),
                    f64::from(csnap.max_mp),
                    f64::from(csnap.cp),
                    f64::from(csnap.max_cp),
                    entry.price,
                ))
            })
        else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        let fail_with_info = |state: &mut WorldState, outbound: &mut Vec<OutboundCmd>| {
            let info = encode_recipe_shop_item_info(
                crafter_id,
                recipe.recipe_id,
                js_num_to_wire_i32(crafter_mp.max(0.0)),
                js_num_to_wire_i32(crafter_max_mp.max(0.0)),
                0,
                i32::try_from(fee.max(0)).unwrap_or(i32::MAX),
            );
            queue_send(&mut state.sessions, conn_id, &info, outbound);
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        };

        let (batch_ok, checked_fee) = check_manufacture_batch(fee, 1);
        let (mp_ok, crafter_next_mp) =
            l2_items_core::store_craft::check_craft_mp(crafter_mp, f64::from(recipe.mp_cost.max(0)));
        if !batch_ok || !mp_ok {
            fail_with_info(state, outbound);
            return;
        }
        let fee = checked_fee;
        let raw_materials: Vec<(u32, i64)> = recipe
            .materials
            .iter()
            .filter_map(|m| {
                u32::try_from(m.self_id)
                    .ok()
                    .map(|id| (id, i64::from(m.amount)))
            })
            .collect();
        let filtered_materials: Vec<RecipeItemAmount> = if recipe.recipe_item_id > 0 {
            strip_recipe_scroll_material(recipe.recipe_item_id as u32, &raw_materials)
                .into_iter()
                .filter_map(|(self_id, amount)| {
                    Some(RecipeItemAmount {
                        self_id: i32::try_from(self_id).ok()?,
                        amount: i32::try_from(amount).ok()?,
                    })
                })
                .collect()
        } else {
            recipe.materials.clone()
        };

        let inv_limit = inventory_limit(buyer_race, buyer_expand_inv);
        let raw_roll = state.npc_world.rng.next_f64();
        let roll_percent = if raw_roll.is_finite() {
            (raw_roll.clamp(0.0, 1.0 - f64::EPSILON) * 100.0).floor() as i64
        } else {
            99
        };
        let success = l2_items_core::store_craft::evaluate_craft_success_roll(
            i64::from(recipe.success_rate),
            roll_percent,
        )
        .success;

        let product_spec = AddItemSpec {
            self_id: product_wire.self_id,
            name: product_wire.name.clone(),
            amount: i64::from(recipe.product_count),
            enchant: 0,
            slot: product_wire.slot as i32,
            stackable: product_wire.stackable,
        };

        let persisted = {
            let Ok(mut st) = self.store.lock() else {
                fail_with_info(state, outbound);
                return;
            };
            let Some(buyer_ch) = st.character_by_id(buyer_id) else {
                fail_with_info(state, outbound);
                return;
            };
            if total_adena_of(&buyer_ch.items) < fee {
                drop(st);
                fail_with_info(state, outbound);
                return;
            }
            let Some((consumed, consumed_load)) =
                build_material_plan(&self.world_data, &buyer_ch.items, &filtered_materials)
            else {
                drop(st);
                fail_with_info(state, outbound);
                return;
            };
            if consumed.iter().any(|&(row_id, _, _)| {
                let pet_locked =
                    super::summon::is_pet_control_item_locked(state, &st, buyer_id, row_id);
                !l2_items_core::eligibility::is_craft_material_allowed(pet_locked, true)
            }) {
                drop(st);
                fail_with_info(state, outbound);
                return;
            }
            if !check_craft_limits(
                &buyer_ch.items,
                &consumed,
                consumed_load,
                product_wire.self_id,
                i64::from(recipe.product_count),
                product_wire.stackable,
                product_wire.mass,
                inv_limit,
                buyer_cur_load,
                buyer_max_load,
            ) {
                drop(st);
                fail_with_info(state, outbound);
                return;
            }
            st.craft_from_manufacture_shop_atomic(
                buyer_id,
                crafter_id_i64,
                fee,
                &consumed,
                if success { Some(&product_spec) } else { None },
                crafter_next_mp,
                inv_limit,
            )
            .is_ok()
        };

        if !persisted {
            fail_with_info(state, outbound);
            return;
        }

        let _ = state.hot_world.set_vitals(
            crafter_id_i64 as u32,
            crafter_hp as f32,
            crafter_max_hp as f32,
            crafter_next_mp as f32,
            crafter_max_mp as f32,
            crafter_cp as f32,
            crafter_max_cp as f32,
        );

        if let Some((buyer_ch, _)) = refresh_actor_equipment_and_stats(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            false,
            false,
            false,
            outbound,
        ) {
            let items_pkt = build_items_list_sorted_packet(false, &buyer_ch.items);
            queue_send(&mut state.sessions, conn_id, &items_pkt, outbound);
        }
        if let Some((crafter_ch, crafter_view)) = refresh_actor_equipment_and_stats(
            &self.world_data,
            &self.store,
            state,
            crafter_conn_id,
            false,
            false,
            false,
            outbound,
        ) {
            let status_pkt = build_self_vitals_and_load_status_update(
                crafter_id,
                crafter_hp,
                crafter_max_hp,
                crafter_next_mp,
                crafter_max_mp,
                crafter_cp,
                crafter_max_cp,
                crafter_view.cur_load,
                crafter_view.max_load,
            );
            queue_send(&mut state.sessions, crafter_conn_id, &status_pkt, outbound);
            let items_pkt = build_items_list_sorted_packet(false, &crafter_ch.items);
            queue_send(&mut state.sessions, crafter_conn_id, &items_pkt, outbound);
        }

        let done_pkt = encode_recipe_shop_item_info(
            crafter_id,
            recipe.recipe_id,
            js_num_to_wire_i32(crafter_next_mp.max(0.0)),
            js_num_to_wire_i32(crafter_max_mp.max(0.0)),
            i32::from(success),
            i32::try_from(fee.max(0)).unwrap_or(i32::MAX),
        );
        queue_send(&mut state.sessions, conn_id, &done_pkt, outbound);
    }

    /// Handles `RequestRecipeShopSellList` (`0xb7`, wire format `d(crafter_id)`).
    pub(super) fn on_recipe_shop_manage_prev(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        crafter_id_wire: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((buyer_id, crafter_id, shop)) = state.sessions.get(&conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld || crafter_id_wire <= 0 {
                return None;
            }
            let buyer_id = s.actor.as_ref()?.char_id;
            let crafter_id = i64::from(crafter_id_wire);
            if buyer_id == crafter_id || s.fishing.is_some() {
                return None;
            }
            let c_conn = *state.char_to_conn.get(&crafter_id)?;
            let cs = state.sessions.get(&c_conn)?;
            if cs.phase != ConnPhase::InWorld
                || cs
                    .actor
                    .as_ref()
                    .is_none_or(|a| a.private_store_type != PRIVATE_STORE_MANUFACTURE)
            {
                return None;
            }
            let shop = cs.manufacture_shop.clone()?;
            if shop.entries.is_empty() {
                return None;
            }
            let bsnap = state.hot_world.get_entity(buyer_id as u32)?;
            let csnap = state.hot_world.get_entity(crafter_id as u32)?;
            let dx = f64::from(bsnap.x) - f64::from(csnap.x);
            let dy = f64::from(bsnap.y) - f64::from(csnap.y);
            let dz = f64::from(bsnap.z) - f64::from(csnap.z);
            if (bsnap.flags & FLAG_ALIVE) == 0
                || (csnap.flags & FLAG_ALIVE) == 0
                || (dx * dx + dy * dy + dz * dz) > (MANUFACTURE_CRAFT_RANGE * MANUFACTURE_CRAFT_RANGE)
            {
                return None;
            }
            Some((buyer_id, crafter_id, shop))
        }) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        let Some(list_pkt) =
            encode_manufacture_sell_list_for(&self.store, state, buyer_id, crafter_id, &shop)
        else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.active_npc_shop = None;
            s.active_npc_sell_shop = None;
            s.active_merchant_trade = None;
            s.viewed_manufacture_crafter = Some(crafter_id);
        }
        queue_send(&mut state.sessions, conn_id, &list_pkt, outbound);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use l2_c4_protocol::wire::PacketReader;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct LocalTempDir {
        path: PathBuf,
    }

    impl LocalTempDir {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "l2_server_craft_{tag}_{}_{nanos}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for LocalTempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn empty_world_state(seed: u64) -> WorldState {
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(seed),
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
        }
    }

    fn setup_crafter(
        tag: &str,
        level: i32,
        with_create_item: bool,
    ) -> (
        LocalTempDir,
        Arc<LoadedWorldData>,
        Arc<Mutex<WorldStore>>,
        GameRuntime,
        WorldState,
        i64,
    ) {
        let dir = LocalTempDir::new(tag);
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).unwrap());
        let (mut store, _) = WorldStore::open(&dir.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_2", "").unwrap();
        let spawn = world_data.default_spawn_for_class(53);
        let (_, max_mp, max_cp) = world_data.vitals_for(53, level as u32);
        let skills = if with_create_item {
            vec![NewSkillSpec {
                self_id: 172,
                name: "Create Item".to_string(),
                passive: true,
                level: 1,
            }]
        } else {
            Vec::new()
        };
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_2".to_string(),
                name: "CraftDwarf".to_string(),
                class_id: 53,
                race: 4,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level,
                hp: 200.0,
                max_hp: 200.0,
                mp: max_mp,
                max_mp,
                cp: max_cp,
                max_cp,
                loc_x: spawn.loc_x,
                loc_y: spawn.loc_y,
                loc_z: spawn.loc_z,
                starter_items: Vec::new(),
                starter_skills: skills,
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        store
            .add_item(
                ch.id,
                AddItemSpec {
                    self_id: 1666,
                    name: "Recipe: Wooden Arrow".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        store
            .add_item(
                ch.id,
                AddItemSpec {
                    self_id: 1864,
                    name: "Stem".to_string(),
                    amount: 4,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        store
            .add_item(
                ch.id,
                AddItemSpec {
                    self_id: 1869,
                    name: "Iron Ore".to_string(),
                    amount: 2,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();

        let refreshed = store.character_by_id(ch.id).unwrap();
        let store = Arc::new(Mutex::new(store));
        let mut state = empty_world_state(17);
        let mut s = ConnSession::new([0u8; 8]);
        s.phase = ConnPhase::InWorld;
        s.username = Some(refreshed.username.clone());
        s.selected_char_id = Some(refreshed.id);
        if with_create_item {
            s.known_skills.insert(172, (1, true));
        }
        let (_, view) = build_user_info_and_view_with_stats(&refreshed, &world_data, 0, true);
        s.actor = Some(view);
        state.sessions.insert(1, s);
        state.char_to_conn.insert(refreshed.id, 1);
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: refreshed.id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 200.0,
            max_hp: 200.0,
            mp: max_mp as f32,
            max_mp: max_mp as f32,
            cp: max_cp as f32,
            max_cp: max_cp as f32,
            hp_regen: 2.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: refreshed.loc_x as f32,
            y: refreshed.loc_y as f32,
            z: refreshed.loc_z as f32,
            move_speed: 115.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });

        let rt = GameRuntime {
            opts: GameServerOptions::default(),
            world_data: Arc::clone(&world_data),
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(empty_world_state(17)),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };

        (dir, world_data, store, rt, state, refreshed.id)
    }

    fn unframe_opcodes(cmds: &[OutboundCmd]) -> Vec<(u64, u8, Vec<u8>)> {
        cmds.iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(conn, frame) => {
                    let body = unframe_body(frame).unwrap().to_vec();
                    let op = body[0];
                    Some((*conn, op, body))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn recipe_register_book_preview_craft_and_negative_guards() {
        let (_dir, _wd, store, rt, mut state, char_id) = setup_crafter("main", 10, true);
        let rec_item_id = store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .find(|i| i.self_id == 1666)
            .unwrap()
            .id;

        // 1. Register recipe 1 via UseItem -> consumes recipe scroll and persists recipe.
        let mut out = Vec::new();
        rt.on_use_item(&mut state, 1, rec_item_id as i32, &mut out);
        assert_eq!(state.sessions[&1].dwarven_recipes, vec![1]);
        assert!(store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .all(|i| i.self_id != 1666));

        // 2. Open Dwarven Recipe Book -> RecipeBookItemList (0xd6) with recipe 1 and maxMp=106.
        out.clear();
        rt.on_recipe_book_open(&mut state, 1, true, &mut out);
        let frames = unframe_opcodes(&out);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].1, 0xd6);
        let mut r = PacketReader::new(&frames[0].2);
        assert_eq!(r.read_d().unwrap(), 0); // dwarven
        assert_eq!(r.read_d().unwrap(), 106);
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 1);

        // 3. Preview RecipeItemMakeInfo (0xae) -> 0xd7 with status=-1.
        out.clear();
        rt.on_recipe_item_make_info(&mut state, 1, 1, &mut out);
        let frames = unframe_opcodes(&out);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].1, 0xd7);
        let mut mr = PacketReader::new(&frames[0].2);
        assert_eq!(mr.read_d().unwrap(), 1);
        assert_eq!(mr.read_d().unwrap(), 0);
        assert_eq!(mr.read_d().unwrap(), 106);
        assert_eq!(mr.read_d().unwrap(), 106);
        assert_eq!(mr.read_d().unwrap(), -1);

        // 4. Craft Wooden Arrow -> consumes Stem & Iron Ore, deducts 30 MP, awards 500 Wooden Arrows, sends StatusUpdate + ItemsList + RecipeItemMakeInfo(status=1).
        out.clear();
        rt.on_recipe_item_make_self(&mut state, 1, 1, &mut out);
        let frames = unframe_opcodes(&out);
        assert!(frames.iter().any(|(_, op, _)| *op == 0x0e));
        assert!(frames.iter().any(|(_, op, _)| *op == 0x1b));
        let done = frames.iter().find(|(_, op, _)| *op == 0xd7).unwrap();
        let mut dr = PacketReader::new(&done.2);
        assert_eq!(dr.read_d().unwrap(), 1);
        assert_eq!(dr.read_d().unwrap(), 0);
        assert_eq!(dr.read_d().unwrap(), 76);
        assert_eq!(dr.read_d().unwrap(), 106);
        assert_eq!(dr.read_d().unwrap(), 1);

        let ch_after = store.lock().unwrap().character_by_id(char_id).unwrap();
        assert_eq!(
            ch_after.items.iter().find(|i| i.self_id == 17).unwrap().amount,
            500
        );
        assert!(ch_after
            .items
            .iter()
            .all(|i| i.self_id != 1864 && i.self_id != 1869));

        // 5. Negative guard: second craft with 0 materials fails with status=0 + ActionFailed and produces no extra arrows.
        out.clear();
        rt.on_recipe_item_make_self(&mut state, 1, 1, &mut out);
        let frames = unframe_opcodes(&out);
        assert!(frames.iter().any(|(_, op, _)| *op == 0x25));
        assert_eq!(
            store
                .lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.self_id == 17)
                .unwrap()
                .amount,
            500
        );
    }

    #[test]
    fn recipe_book_and_craft_reject_missing_skill_or_low_mp() {
        let (_dir, _wd, store, rt, mut state, char_id) = setup_crafter("guards", 1, false);
        // Non-crafter class without skill 172 and level 1 without skill 1320 cannot open common book.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().class_id = 0;
        let mut out = Vec::new();
        rt.on_recipe_book_open(&mut state, 1, true, &mut out);
        assert_eq!(unframe_opcodes(&out)[0].1, 0x25);
        out.clear();
        rt.on_recipe_book_open(&mut state, 1, false, &mut out);
        assert_eq!(unframe_opcodes(&out)[0].1, 0x25);

        // Restore dwarf crafter and give recipe 1, but drain MP below 30 -> craft must reject without consuming mats.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().class_id = 53;
        state.sessions.get_mut(&1).unwrap().dwarven_recipes.push(1);
        store
            .lock()
            .unwrap()
            .set_character_recipe(char_id, 1, "dwarven")
            .unwrap();
        let snap = state.hot_world.get_entity(char_id as u32).unwrap();
        let _ = state.hot_world.set_vitals(
            char_id as u32,
            snap.hp,
            snap.max_hp,
            10.0,
            snap.max_mp,
            snap.cp,
            snap.max_cp,
        );
        out.clear();
        rt.on_recipe_item_make_self(&mut state, 1, 1, &mut out);
        let frames = unframe_opcodes(&out);
        assert!(frames.iter().any(|(_, op, _)| *op == 0x25));
        assert_eq!(
            store
                .lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.self_id == 1864)
                .unwrap()
                .amount,
            4
        );
    }

    #[test]
    fn recipe_book_open_refuses_private_store_and_dup_scroll_5008_keeps_138() {
        let (_dir, _wd, store, rt, mut state, char_id) = setup_crafter("book_store_dup", 60, false);
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.known_skills.insert(172, (8, true));
            s.known_skills.insert(1320, (5, true));
        }

        // Positive control: idle crafter opens both Dwarven and Common recipe books.
        let mut out = Vec::new();
        rt.on_recipe_book_open(&mut state, 1, true, &mut out);
        assert_eq!(unframe_opcodes(&out)[0].1, 0xd6);
        out.clear();
        rt.on_recipe_book_open(&mut state, 1, false, &mut out);
        assert_eq!(unframe_opcodes(&out)[0].1, 0xd6);

        // Negative control: private store / manufacture manage mode refuses 0xac (both books).
        for st_type in [1u8, PRIVATE_STORE_MANUFACTURE_MANAGE, PRIVATE_STORE_MANUFACTURE] {
            state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().private_store_type = st_type;
            for dwarven in [true, false] {
                out.clear();
                rt.on_recipe_book_open(&mut state, 1, dwarven, &mut out);
                let frames = unframe_opcodes(&out);
                assert_eq!(frames.len(), 1, "private_store_type={st_type} dwarven={dwarven}");
                assert_eq!(frames[0].1, 0x25, "private_store_type={st_type} dwarven={dwarven}");
            }
        }
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().private_store_type = 0;

        // Positive control: duplicate scroll 5008 registers 138 (not 436) once and keeps the 2nd scroll.
        let scroll_row_id = {
            let mut st = store.lock().unwrap();
            st.add_item(
                char_id,
                AddItemSpec {
                    self_id: 5008,
                    name: "Recipe: Pata (60%)".to_string(),
                    amount: 2,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap()
            .into_iter()
            .next()
            .unwrap()
            .id
        };
        out.clear();
        rt.on_use_recipe_item(&mut state, 1, scroll_row_id, 5008, &mut out);
        assert_eq!(state.sessions[&1].dwarven_recipes, vec![138]);
        let after_first = store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .filter(|i| i.self_id == 5008)
            .map(|i| i.amount)
            .sum::<i64>();
        assert_eq!(after_first, 1);

        out.clear();
        rt.on_use_recipe_item(&mut state, 1, scroll_row_id, 5008, &mut out);
        assert_eq!(state.sessions[&1].dwarven_recipes, vec![138]);
        let after_second = store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .filter(|i| i.self_id == 5008)
            .map(|i| i.amount)
            .sum::<i64>();
        assert_eq!(after_second, 1);
    }

    #[test]
    fn recipe_learn_and_craft_reject_busy_fishing_trade_and_store() {
        let (_dir, _wd, store, rt, mut state, char_id) = setup_crafter("busy_guards", 10, true);
        let rec_item_id = store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .find(|i| i.self_id == 1666)
            .unwrap()
            .id;

        let mp_before = state.hot_world.get_entity(char_id as u32).unwrap().mp;
        let busy_cases: [&str; 4] = ["trade", "merchant", "fishing", "store"];
        for case in busy_cases {
            {
                let s = state.sessions.get_mut(&1).unwrap();
                match case {
                    "trade" => s.active_trade = Some(trade::ActiveTrade { partner_char_id: 2, items: Vec::new(), confirmed: false }),
                    "merchant" => s.active_merchant_trade = Some(ActiveMerchantTrade { merchant_char_id: 2, revision: 1, package_sale: false }),
                    "fishing" => s.fishing = Some(super::fishing::ActiveFishingSession {
                        fight: l2_items_core::fishing::FishingFightState::new_waiting(10, false, 0.5),
                        rod_grade: l2_items_core::fishing::FishingGrade::D,
                        lure_item_id: 6519,
                        is_beginner_lure: false,
                        next_tick_ms: 1_000,
                    }),
                    "store" => s.actor.as_mut().unwrap().private_store_type = 1,
                    _ => unreachable!(),
                }
            }
            let mut out = Vec::new();
            rt.on_use_recipe_item(&mut state, 1, rec_item_id, 1666, &mut out);
            assert_eq!(unframe_opcodes(&out)[0].1, 0x25, "use_recipe must fail while {case}");
            assert!(state.sessions[&1].dwarven_recipes.is_empty(), "recipe must not register while {case}");

            // Pretend recipe 1 is already known so make_self exercises the busy guard directly.
            state.sessions.get_mut(&1).unwrap().dwarven_recipes.push(1);
            out.clear();
            rt.on_recipe_item_make_self(&mut state, 1, 1, &mut out);
            assert_eq!(unframe_opcodes(&out)[0].1, 0x25, "make_self must fail while {case}");
            state.sessions.get_mut(&1).unwrap().dwarven_recipes.clear();

            {
                let s = state.sessions.get_mut(&1).unwrap();
                s.active_trade = None;
                s.active_merchant_trade = None;
                s.fishing = None;
                s.actor.as_mut().unwrap().private_store_type = 0;
            }
        }

        // Positive control: once idle, recipe scroll still exists and registers cleanly, MP untouched.
        let ch = store.lock().unwrap().character_by_id(char_id).unwrap();
        assert!(ch.items.iter().any(|i| i.id == rec_item_id && i.amount == 1));
        assert_eq!(ch.items.iter().find(|i| i.self_id == 1864).unwrap().amount, 4);
        assert_eq!(state.hot_world.get_entity(char_id as u32).unwrap().mp, mp_before);
        let mut out = Vec::new();
        rt.on_use_recipe_item(&mut state, 1, rec_item_id, 1666, &mut out);
        assert_eq!(state.sessions[&1].dwarven_recipes, vec![1]);
    }

    const GOLDEN_CRAFT_JSON: &str =
        include_str!("../../tests/fixtures/craft_manufacture_golden.json");

    fn craft_golden_entry(label: &str) -> (usize, String) {
        let root = crate::json::parse_json(GOLDEN_CRAFT_JSON).expect("parse craft golden");
        let arr = root.as_array().expect("craft golden array");
        let entry = arr
            .iter()
            .find(|e| e.get("label").and_then(|v| v.as_str()) == Some(label))
            .unwrap_or_else(|| panic!("missing golden label {label}"));
        let byte_len = entry
            .get("byteLen")
            .and_then(|v| v.as_i64())
            .expect("golden byteLen") as usize;
        let canonical_hex = entry
            .get("canonicalHex")
            .and_then(|v| v.as_str())
            .expect("golden canonicalHex")
            .to_string();
        (byte_len, canonical_hex)
    }

    fn assert_matches_craft_golden(label: &str, name: &str, raw: &[u8]) {
        let (exp_len, exp_hex) = craft_golden_entry(label);
        assert_eq!(raw.len(), exp_len, "{label}: byte length mismatch");
        assert_eq!(
            super::super::tests::canonicalize_packet_hex(name, raw),
            exp_hex,
            "{label}: canonicalHex mismatch"
        );
    }

    #[test]
    fn craft_packets_match_golden_byte_for_byte() {
        let book = encode_recipe_book_item_list(true, 106, &[1]);
        assert_matches_craft_golden("craft.RecipeBookItemList", "RecipeBookItemList", &book);

        let preview = encode_recipe_item_make_info(1, true, 106, 106, -1);
        assert_matches_craft_golden("craft.RecipeItemMakeInfo.preview", "RecipeItemMakeInfo", &preview);

        let success = encode_recipe_item_make_info(1, true, 76, 106, 1);
        assert_matches_craft_golden("craft.RecipeItemMakeInfo.success", "RecipeItemMakeInfo", &success);

        // Negative controls: different recipe ID, MP, or status must NOT match golden.
        let (_, exp_book_hex) = craft_golden_entry("craft.RecipeBookItemList");
        assert_ne!(
            super::super::tests::canonicalize_packet_hex(
                "RecipeBookItemList",
                &encode_recipe_book_item_list(true, 106, &[2]),
            ),
            exp_book_hex
        );
        let (_, exp_prev_hex) = craft_golden_entry("craft.RecipeItemMakeInfo.preview");
        assert_ne!(
            super::super::tests::canonicalize_packet_hex(
                "RecipeItemMakeInfo",
                &encode_recipe_item_make_info(1, true, 105, 106, -1),
            ),
            exp_prev_hex
        );
        let (_, exp_ok_hex) = craft_golden_entry("craft.RecipeItemMakeInfo.success");
        assert_ne!(
            super::super::tests::canonicalize_packet_hex(
                "RecipeItemMakeInfo",
                &encode_recipe_item_make_info(1, true, 76, 106, 0),
            ),
            exp_ok_hex
        );
    }

    #[test]
    fn live_craft_manufacture_flow_matches_golden_over_tcp() {
        use super::super::tests::{
            send_auth_login, send_char_selected, send_create_char, send_enter_world, send_logout,
            send_protocol_version, RawClient, TempDirGuard,
        };
        use l2_c4_protocol::wire::PacketWriter;

        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data =
            Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir"));
        let temp = TempDirGuard::new("craft_tcp");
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

        // Create base dwarven fighter (`headless_2`).
        let mut c2 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c2, 656);
        assert_eq!(c2.recv_packet()[0], 0x00);
        send_auth_login(&mut c2, "headless_2", 0, 0);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_create_char(&mut c2, "WireDwarfC", 4, 0, 53);
        assert_eq!(c2.recv_packet()[0], 0x19);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_logout(&mut c2);
        assert_eq!(c2.recv_until_opcode(0x7e)[0], 0x7e);

        // Seed level=10, mp=200, Create Item (172) lv1, Recipe: Wooden Arrow (1666), Stem (1864 x 4), Iron Ore (1869 x 2).
        let dwarf_id = {
            let mut st = store.lock().unwrap();
            let d = st.character_by_name("WireDwarfC").unwrap();
            st.record_experience(d.id, 10, 0, 0, true).unwrap();
            st.record_vitals(d.id, 200.0, 200.0, 200.0, 200.0, 200.0, true)
                .unwrap();
            st.upsert_skills(
                d.id,
                &[NewSkillSpec {
                    self_id: 172,
                    name: "Create Item".to_string(),
                    passive: true,
                    level: 1,
                }],
            )
            .unwrap();
            st.add_item(
                d.id,
                AddItemSpec {
                    self_id: 1666,
                    name: "Recipe: Wooden Arrow".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            st.add_item(
                d.id,
                AddItemSpec {
                    self_id: 1864,
                    name: "Stem".to_string(),
                    amount: 4,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            st.add_item(
                d.id,
                AddItemSpec {
                    self_id: 1869,
                    name: "Iron Ore".to_string(),
                    amount: 2,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            d.id
        };

        let parse_items = |pkt: &[u8]| -> Vec<(i32, i32, i32)> {
            let mut ir = PacketReader::new(pkt);
            let _popup = ir.read_h().unwrap();
            let count = ir.read_h().unwrap() as usize;
            let mut out = Vec::with_capacity(count);
            for _ in 0..count {
                let _c1 = ir.read_h().unwrap();
                let obj_id = ir.read_d().unwrap();
                let self_id = ir.read_d().unwrap();
                let amount = ir.read_d().unwrap();
                let _c2 = ir.read_h().unwrap();
                let _unk1 = ir.read_h().unwrap();
                let _equipped = ir.read_h().unwrap();
                let _body_part = ir.read_d().unwrap();
                let _enchant = ir.read_h().unwrap();
                let _unk2 = ir.read_h().unwrap();
                out.push((obj_id, self_id, amount));
            }
            out
        };

        let mut c2 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c2, 656);
        assert_eq!(c2.recv_packet()[0], 0x00);
        send_auth_login(&mut c2, "headless_2", 0, 0);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_char_selected(&mut c2, 0);
        assert_eq!(c2.recv_packet()[0], 0x15);
        send_enter_world(&mut c2);
        assert_eq!(c2.recv_packet()[0], 0x04);
        let il_pkt = c2.recv_packet();
        assert_eq!(il_pkt[0], 0x1b);
        let items0 = parse_items(&il_pkt);
        let arrows_before: i32 = items0.iter().filter(|it| it.1 == 17).map(|it| it.2).sum();
        let rec_item = items0
            .iter()
            .find(|it| it.1 == 1666)
            .copied()
            .expect("Recipe: Wooden Arrow (1666)");

        // 1. Register recipe via UseItem (0x14) and wait for ItemsList refresh.
        let mut use_w = PacketWriter::new(0x14);
        use_w.write_d(rec_item.0).write_d(0);
        c2.send_packet(use_w.finish(false));
        let _ = c2.recv_until_opcode(0x1b);

        // 2. Open Dwarven Recipe Book (0xac, 0) -> RecipeBookItemList (0xd6) matching golden.
        let mut book_w = PacketWriter::new(0xac);
        book_w.write_d(0);
        c2.send_packet(book_w.finish(false));
        let book_pkt = c2.recv_until_opcode(0xd6);
        assert_matches_craft_golden("craft.RecipeBookItemList", "RecipeBookItemList", &book_pkt);

        // 3. Request RecipeItemMakeInfo (0xae, 1) -> RecipeItemMakeInfo (0xd7) preview matching golden.
        let mut info_w = PacketWriter::new(0xae);
        info_w.write_d(1);
        c2.send_packet(info_w.finish(false));
        let info_pkt = c2.recv_until_opcode(0xd7);
        assert_matches_craft_golden("craft.RecipeItemMakeInfo.preview", "RecipeItemMakeInfo", &info_pkt);

        // 4. Craft Wooden Arrow (0xaf, 1) -> RecipeItemMakeInfo (0xd7) success matching golden.
        let mut craft_w = PacketWriter::new(0xaf);
        craft_w.write_d(1);
        c2.send_packet(craft_w.finish(false));
        let done_pkt = c2.recv_until_opcode(0xd7);
        assert_matches_craft_golden("craft.RecipeItemMakeInfo.success", "RecipeItemMakeInfo", &done_pkt);

        c2.send_packet(PacketWriter::new(0x0f).finish(false));
        let items_after = parse_items(&c2.recv_until_opcode(0x1b));
        let arrows_after: i32 = items_after
            .iter()
            .filter(|it| it.1 == 17)
            .map(|it| it.2)
            .sum();
        assert_eq!(arrows_after, arrows_before + 500);
        assert_eq!(
            items_after
                .iter()
                .filter(|it| it.1 == 1864 || it.1 == 1869)
                .count(),
            0
        );

        // 5. Negative guard: 2nd craft with 0 materials must fail cleanly and produce no extra arrows.
        let mut no_mats_w = PacketWriter::new(0xaf);
        no_mats_w.write_d(1);
        c2.send_packet(no_mats_w.finish(false));
        assert_eq!(c2.recv_until_opcode(0x25)[0], 0x25);

        c2.send_packet(PacketWriter::new(0x0f).finish(false));
        let items_after2 = parse_items(&c2.recv_until_opcode(0x1b));
        let arrows_after2: i32 = items_after2
            .iter()
            .filter(|it| it.1 == 17)
            .map(|it| it.2)
            .sum();
        assert_eq!(arrows_after2, arrows_before + 500);
        assert_eq!(
            store
                .lock()
                .unwrap()
                .character_by_id(dwarf_id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.self_id == 17)
                .unwrap()
                .amount,
            500
        );

        send_logout(&mut c2);
        let _ = c2.recv_until_opcode(0x7e);
        server.close();
    }

    #[test]
    fn manufacture_shop_conserves_fee_on_success_and_failure_with_guards() {
        let (_dir, wd, store, rt, mut state, crafter_id) = setup_crafter("mfg_shop", 10, true);
        let buyer_id = {
            let mut st = store.lock().unwrap();
            st.ensure_account("headless_1", "").unwrap();
            let sp = wd.default_spawn_for_class(0);
            let ch = st
                .create_character(NewCharacterSpec {
                    username: "headless_1".to_string(),
                    name: "ShopBuyer".to_string(),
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
                    cp: 50.0,
                    max_cp: 50.0,
                    loc_x: sp.loc_x,
                    loc_y: sp.loc_y,
                    loc_z: sp.loc_z,
                    starter_items: Vec::new(),
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .unwrap();
            for (sid, name, amt) in [
                (57u32, "Adena", 1000i64),
                (1864u32, "Stem", 8i64),
                (1869u32, "Iron Ore", 4i64),
            ] {
                st.add_item(
                    ch.id,
                    AddItemSpec {
                        self_id: sid,
                        name: name.to_string(),
                        amount: amt,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
            }
            ch.id
        };

        let crafter_pos = {
            let st = store.lock().unwrap();
            let c = st.character_by_id(crafter_id).unwrap();
            (c.loc_x, c.loc_y, c.loc_z)
        };
        let buyer_ch = store.lock().unwrap().character_by_id(buyer_id).unwrap();
        let mut bs = ConnSession::new([0u8; 8]);
        bs.phase = ConnPhase::InWorld;
        bs.username = Some("headless_1".to_string());
        bs.selected_char_id = Some(buyer_id);
        let (_, bview) = build_user_info_and_view_with_stats(&buyer_ch, &wd, 0, true);
        bs.actor = Some(bview);
        state.sessions.insert(2, bs);
        state.char_to_conn.insert(buyer_id, 2);
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: buyer_id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 200.0,
            max_hp: 200.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 50.0,
            max_cp: 50.0,
            hp_regen: 2.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: crafter_pos.0 as f32 + 10.0,
            y: crafter_pos.1 as f32,
            z: crafter_pos.2 as f32,
            move_speed: 115.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });

        // Register recipe 1 (Wooden Arrow, 100% success, 30 MP, 4 Stem + 2 Iron Ore) on crafter.
        let rec_item_id = store
            .lock()
            .unwrap()
            .character_by_id(crafter_id)
            .unwrap()
            .items
            .iter()
            .find(|i| i.self_id == 1666)
            .unwrap()
            .id;
        let mut out = Vec::new();
        rt.on_use_item(&mut state, 1, rec_item_id as i32, &mut out);
        assert_eq!(state.sessions[&1].dwarven_recipes, vec![1]);

        // Fishing must block opening manufacture manage mode.
        state.sessions.get_mut(&1).unwrap().fishing = Some(super::fishing::ActiveFishingSession {
            fight: l2_items_core::fishing::FishingFightState::new_waiting(10, false, 0.5),
            rod_grade: l2_items_core::fishing::FishingGrade::D,
            lure_item_id: 6519,
            is_beginner_lure: false,
            next_tick_ms: 1_000,
        });
        out.clear();
        rt.on_recipe_shop_manage_list(&mut state, 1, Some(true), &mut out);
        assert_eq!(unframe_opcodes(&out)[0].1, 0x25, "fishing must block manage list");
        state.sessions.get_mut(&1).unwrap().fishing = None;

        // Manage cancel (0xb4) exits PRIVATE_STORE_MANUFACTURE_MANAGE without leaving stale state.
        out.clear();
        rt.on_recipe_shop_manage_list(&mut state, 1, Some(true), &mut out);
        assert_eq!(
            state.sessions[&1].actor.as_ref().unwrap().private_store_type,
            PRIVATE_STORE_MANUFACTURE_MANAGE
        );
        rt.on_recipe_shop_manage_cancel(&mut state, 1, &mut out);
        assert_eq!(
            state.sessions[&1].actor.as_ref().unwrap().private_store_type,
            PRIVATE_STORE_NONE
        );
        assert!(state.sessions[&1].manufacture_shop.is_none());

        // Open manufacture manage list, set title, list recipe 1 for 250 Adena.
        // Also verify explicit common-mode selection (ActionUse 0x33) stays common
        // even when Create Item (172) is known, and dwarven mode (0x25) switches back.
        out.clear();
        rt.on_recipe_shop_manage_list(&mut state, 1, Some(false), &mut out);
        assert_eq!(
            state.sessions[&1].manufacture_shop.as_ref().map(|s| s.dwarven),
            Some(false),
            "requested common mode (0x33) must stay common even when Create Item (172) is known"
        );
        out.clear();
        rt.on_recipe_shop_manage_list(&mut state, 1, Some(true), &mut out);
        assert_eq!(
            state.sessions[&1].manufacture_shop.as_ref().map(|s| s.dwarven),
            Some(true),
            "requested dwarven mode (0x25) must switch to dwarven manufacture"
        );
        assert!(unframe_opcodes(&out).iter().any(|(_, op, _)| *op == 0xd8));

        out.clear();
        rt.on_recipe_shop_message_set(&mut state, 1, "CheapArrows", &mut out);
        out.clear();
        rt.on_recipe_shop_list_set(&mut state, 1, Some(vec![1, 250]), &mut out);
        let frames = unframe_opcodes(&out);
        assert!(frames.iter().any(|(_, op, _)| *op == 0xdb));
        assert_eq!(
            state.sessions[&1].actor.as_ref().unwrap().private_store_type,
            PRIVATE_STORE_MANUFACTURE
        );

        // Buyer interacts with crafter -> receives RecipeShopMsg (0xdb) + RecipeShopSellList (0xd9).
        out.clear();
        rt.on_interact_with_private_store(&mut state, 2, 1, &mut out);
        let frames = unframe_opcodes(&out);
        assert!(frames.iter().any(|(_, op, _)| *op == 0xdb));
        assert!(frames.iter().any(|(_, op, _)| *op == 0xd9));
        assert_eq!(state.sessions[&2].viewed_manufacture_crafter, Some(crafter_id));

        // Preview RecipeShopMakeInfo (0xb5 -> 0xda, status=-1).
        out.clear();
        rt.on_recipe_shop_make_info(&mut state, 2, crafter_id as i32, 1, &mut out);
        let frames = unframe_opcodes(&out);
        let info = frames.iter().find(|(_, op, _)| *op == 0xda).unwrap();
        let mut ir = PacketReader::new(&info.2);
        assert_eq!(ir.read_d().unwrap(), crafter_id as i32);
        assert_eq!(ir.read_d().unwrap(), 1);
        assert_eq!(ir.read_d().unwrap(), 106);
        assert_eq!(ir.read_d().unwrap(), 106);
        assert_eq!(ir.read_d().unwrap(), -1);
        assert_eq!(ir.read_d().unwrap(), 250);

        // Self-preview guard on 0xb5 must emit ActionFailed (0x25).
        out.clear();
        rt.on_recipe_shop_make_info(&mut state, 1, crafter_id as i32, 1, &mut out);
        assert!(unframe_opcodes(&out).iter().any(|(_, op, _)| *op == 0x25));

        // Buyer 0xb4 cancel clears viewed window without closing the open workshop.
        rt.on_recipe_shop_manage_cancel(&mut state, 2, &mut out);
        assert_eq!(state.sessions[&2].viewed_manufacture_crafter, None);
        assert_eq!(
            state.sessions[&1].actor.as_ref().unwrap().private_store_type,
            PRIVATE_STORE_MANUFACTURE
        );
        rt.on_interact_with_private_store(&mut state, 2, 1, &mut out);
        assert_eq!(state.sessions[&2].viewed_manufacture_crafter, Some(crafter_id));

        // Positive control: buyer crafts recipe 1 -> fee 250 Adena conserved, 500 arrows added, crafter MP 106 -> 76.
        out.clear();
        rt.on_recipe_shop_make_item(&mut state, 2, crafter_id as i32, 1, 0, &mut out);
        let frames = unframe_opcodes(&out);
        let done = frames.iter().find(|(_, op, _)| *op == 0xda).unwrap();
        let mut dr = PacketReader::new(&done.2);
        assert_eq!(dr.read_d().unwrap(), crafter_id as i32);
        assert_eq!(dr.read_d().unwrap(), 1);
        assert_eq!(dr.read_d().unwrap(), 76);
        assert_eq!(dr.read_d().unwrap(), 106);
        assert_eq!(dr.read_d().unwrap(), 1);
        assert_eq!(dr.read_d().unwrap(), 250);
        {
            let st = store.lock().unwrap();
            let b = st.character_by_id(buyer_id).unwrap();
            let c = st.character_by_id(crafter_id).unwrap();
            assert_eq!(total_adena_of(&b.items), 750);
            assert_eq!(total_adena_of(&c.items), 250);
            assert_eq!(
                b.items.iter().find(|i| i.self_id == 17).unwrap().amount,
                500
            );
            assert_eq!(
                b.items.iter().find(|i| i.self_id == 1864).unwrap().amount,
                4
            );
        }

        // Negative guard: force insufficient fee (raise price to 900), re-interact,
        // then confirm RecipeShopItemInfo(status=0) + ActionFailed and no adena/mats moved.
        out.clear();
        rt.on_recipe_shop_manage_quit(&mut state, 1, &mut out);
        assert_eq!(state.sessions[&2].viewed_manufacture_crafter, None);
        rt.on_recipe_shop_manage_list(&mut state, 1, None, &mut out);
        rt.on_recipe_shop_list_set(&mut state, 1, Some(vec![1, 900]), &mut out);
        rt.on_interact_with_private_store(&mut state, 2, 1, &mut out);
        assert_eq!(state.sessions[&2].viewed_manufacture_crafter, Some(crafter_id));
        out.clear();
        rt.on_recipe_shop_make_item(&mut state, 2, crafter_id as i32, 1, 0, &mut out);
        let fail_frames = unframe_opcodes(&out);
        let fail_info = fail_frames
            .iter()
            .find(|(_, op, _)| *op == 0xda)
            .expect("insufficient fee must emit RecipeShopItemInfo(status=0)");
        let mut fir = PacketReader::new(&fail_info.2);
        assert_eq!(fir.read_d().unwrap(), crafter_id as i32);
        assert_eq!(fir.read_d().unwrap(), 1);
        assert_eq!(fir.read_d().unwrap(), 76);
        assert_eq!(fir.read_d().unwrap(), 106);
        assert_eq!(fir.read_d().unwrap(), 0);
        assert_eq!(fir.read_d().unwrap(), 900);
        assert!(fail_frames.iter().any(|(_, op, _)| *op == 0x25));
        {
            let st = store.lock().unwrap();
            let b = st.character_by_id(buyer_id).unwrap();
            let c = st.character_by_id(crafter_id).unwrap();
            assert_eq!(total_adena_of(&b.items), 750);
            assert_eq!(total_adena_of(&c.items), 250);
        }

        // Direct atomic check: failure (product=None) STILL conserves fee and deducts MP & materials.
        {
            let mut st = store.lock().unwrap();
            let b = st.character_by_id(buyer_id).unwrap();
            let stem_id = b.items.iter().find(|i| i.self_id == 1864).unwrap().id;
            let ore_id = b.items.iter().find(|i| i.self_id == 1869).unwrap().id;
            st.craft_from_manufacture_shop_atomic(
                buyer_id,
                crafter_id,
                250,
                &[(stem_id, 1864, 4), (ore_id, 1869, 2)],
                None,
                46.0,
                80,
            )
            .unwrap();
            let b2 = st.character_by_id(buyer_id).unwrap();
            let c2 = st.character_by_id(crafter_id).unwrap();
            assert_eq!(total_adena_of(&b2.items), 500);
            assert_eq!(total_adena_of(&c2.items), 500);
            assert!((c2.mp - 46.0).abs() < 1e-6);
            assert_eq!(
                b2.items.iter().find(|i| i.self_id == 17).unwrap().amount,
                500
            );
            assert!(b2
                .items
                .iter()
                .all(|i| i.self_id != 1864 && i.self_id != 1869));
        }
    }

    #[test]
    fn recipe_book_item_delete_removes_recipe_shortcut_and_guards_states() {
        let (_dir, _wd, store, rt, mut state, char_id) = setup_crafter("recipe_delete", 20, true);
        {
            let mut st = store.lock().unwrap();
            st.set_character_recipe(char_id, 1, "dwarven").unwrap();
            st.set_shortcut(
                char_id,
                &crate::persistence::NewShortcutSpec {
                    id: 1,
                    kind: 5,
                    slot: 3,
                    unknown: 0,
                },
            )
            .unwrap();
        }
        state.sessions.get_mut(&1).unwrap().dwarven_recipes.push(1);

        // Negative control: unknown recipe emits ActionFailed (0x25).
        let mut out = Vec::new();
        rt.on_request_recipe_book_item_delete(&mut state, 1, 999, &mut out);
        assert!(unframe_opcodes(&out).iter().any(|(_, op, _)| *op == 0x25));
        assert!(state.sessions[&1].dwarven_recipes.contains(&1));

        // Negative control: active trade blocks deletion.
        state.sessions.get_mut(&1).unwrap().active_trade = Some(Default::default());
        out.clear();
        rt.on_request_recipe_book_item_delete(&mut state, 1, 1, &mut out);
        assert!(unframe_opcodes(&out).iter().any(|(_, op, _)| *op == 0x25));
        assert!(state.sessions[&1].dwarven_recipes.contains(&1));
        state.sessions.get_mut(&1).unwrap().active_trade = None;

        // Positive control: deletes recipe from SQLite + session + shortcut bar, emits decoded 0xd6 + 0x45.
        out.clear();
        rt.on_request_recipe_book_item_delete(&mut state, 1, 1, &mut out);
        let frames = unframe_opcodes(&out);
        let d6 = frames.iter().find(|(_, op, _)| *op == 0xd6).expect("RecipeBookItemList (0xd6)");
        let mut r_d6 = l2_c4_protocol::PacketReader::new(&d6.2);
        assert_eq!(r_d6.read_d().unwrap(), 0, "dwarven book flag is 0 (common=1)");
        let _max_mp = r_d6.read_d().unwrap();
        assert_eq!(r_d6.read_d().unwrap(), 0, "recipe list must be empty after delete");
        let s45 = frames.iter().find(|(_, op, _)| *op == 0x45).expect("ShortCutInit (0x45)");
        let mut r_45 = l2_c4_protocol::PacketReader::new(&s45.2);
        assert_eq!(r_45.read_d().unwrap(), 0, "recipe shortcut slot 3 must be removed");
        assert!(!state.sessions[&1].dwarven_recipes.contains(&1));
        let st = store.lock().unwrap();
        assert!(st.fetch_character_recipes(char_id).iter().all(|(rid, _)| *rid != 1), "character_recipes row must be deleted in SQLite");
        assert!(st.shortcuts_for_character(char_id).iter().all(|sc| !(sc.kind == 5 && sc.id == 1)));
    }

    #[test]
    fn recipe_book_item_delete_skips_shortcut_init_without_shortcut_and_handles_missing_or_db_error() {
        let (_dir, _wd, store, rt, mut state, char_id) = setup_crafter("recipe_delete_edges", 20, true);
        {
            let mut st = store.lock().unwrap();
            st.set_character_recipe(char_id, 2, "dwarven").unwrap();
        }
        // Recipe 3 only exists in session, not SQLite -> must fail cleanly with no session mutation.
        state.sessions.get_mut(&1).unwrap().dwarven_recipes.extend([2, 3]);

        let mut out = Vec::new();
        rt.on_request_recipe_book_item_delete(&mut state, 1, 3, &mut out);
        let frames_missing = unframe_opcodes(&out);
        assert!(frames_missing.iter().any(|(_, op, _)| *op == 0x25));
        assert!(!frames_missing.iter().any(|(_, op, _)| *op == 0xd6 || *op == 0x45));
        assert!(state.sessions[&1].dwarven_recipes.contains(&3));

        // DB error path must emit ActionFailed and leave both SQLite and session intact.
        store.lock().unwrap().conn_execute_for_test(
            "CREATE TRIGGER fail_recipe_del_test BEFORE DELETE ON character_recipes \
             WHEN OLD.recipeId = 2 \
             BEGIN SELECT RAISE(ABORT, 'injected recipe delete error'); END;",
        );
        out.clear();
        rt.on_request_recipe_book_item_delete(&mut state, 1, 2, &mut out);
        let frames_err = unframe_opcodes(&out);
        assert!(frames_err.iter().any(|(_, op, _)| *op == 0x25));
        assert!(!frames_err.iter().any(|(_, op, _)| *op == 0xd6 || *op == 0x45));
        assert!(state.sessions[&1].dwarven_recipes.contains(&2));
        assert!(store.lock().unwrap().fetch_character_recipes(char_id).iter().any(|(rid, _)| *rid == 2));
        store.lock().unwrap().conn_execute_for_test("DROP TRIGGER fail_recipe_del_test;");

        // Positive control without any matching shortcut: emits 0xd6 but must NOT emit 0x45.
        out.clear();
        rt.on_request_recipe_book_item_delete(&mut state, 1, 2, &mut out);
        let frames_no_sc = unframe_opcodes(&out);
        assert!(frames_no_sc.iter().any(|(_, op, _)| *op == 0xd6));
        assert!(!frames_no_sc.iter().any(|(_, op, _)| *op == 0x45), "ShortCutInit must only be sent when removed_shortcuts > 0");
        assert!(!state.sessions[&1].dwarven_recipes.contains(&2));
        assert!(store.lock().unwrap().fetch_character_recipes(char_id).iter().all(|(rid, _)| *rid != 2));
    }
}
