//! Player Multi-Sell / Luxury Shop / Dual-Sword Forging handler
//! (`bypass -h multisell <listId>` + `MultiSellChoose` opcode `0xa7`).

use std::collections::BTreeSet;

use l2_c4_protocol::economy_responses::{
    encode_multi_sell_list_with_products, MULTISELL_MULTI_ENTRY_I32_STRIDE,
    MULTISELL_PROD_I32_STRIDE,
};
use l2_c4_protocol::game_responses::{encode_action_failed, encode_speak};
use l2_items_core::multisell;
use l2_siege_core::tax::{display_price_at_rate, quote_changed, ShopTaxQuote, MAX_ADENA};

use super::items::refresh_actor_equipment_and_stats;
use super::shop::{
    apply_castle_finance_updates, npc_shop_tax_quote, plan_castle_tax_distribution,
    plan_castle_tax_settlement,
};
use super::*;

const MULTISELL_PAGE_SIZE: usize = 40;
const MULTISELL_MAX_AMOUNT: i32 = 5000;
const MULTISELL_INTERACT_RANGE: f64 = 200.0;
const MULTISELL_QUOTE_CHANGED: &str = "The shop quote has changed. Reopen the exchange list.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ActiveMultiSell {
    pub list_id: u32,
    pub npc_object_id: u32,
    pub char_id: i64,
    pub duty_free: bool,
    pub keep_enchanted: bool,
    pub castle_tax: Option<ShopTaxQuote>,
}

pub(super) fn is_blacksmith_npc(kind: &str, title: &str) -> bool {
    kind == "Blacksmith" || title.to_ascii_lowercase().contains("blacksmith")
}

fn resolve_multisell_list(
    list_id: u32,
    npc_self_id: u32,
    kind: &str,
    title: &str,
) -> Option<multisell::MultiSellListDef> {
    let is_bs = is_blacksmith_npc(kind, title);
    if !multisell::npc_allows_list(npc_self_id, is_bs, list_id) {
        return None;
    }
    if let Some(def) = multisell::fetch_list(list_id) {
        return Some(def);
    }
    if list_id == npc_self_id && is_bs {
        let entries = multisell::town_blacksmith_dual_swords();
        if !entries.is_empty() {
            return Some(multisell::MultiSellListDef {
                list_id,
                duty_free: false,
                keep_enchanted: false,
                entries,
            });
        }
    }
    None
}

fn nearby_multisell_npc(state: &WorldState, conn_id: u64) -> Option<(u32, u32, i64, String, String)> {
    let (player_id, char_id, active_talk) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld
            || s.active_enchant_item.is_some()
            || s.active_trade.is_some()
        {
            return None;
        }
        let actor = s.actor.as_ref()?;
        if actor.private_store_type != 0 {
            return None;
        }
        Some((actor.char_id as u32, actor.char_id, s.active_npc_talk.as_ref()?))
    })?;
    let psnap = state.hot_world.get_entity(player_id)?;
    if (psnap.flags & FLAG_ALIVE) == 0 {
        return None;
    }
    let npc = state.npc_world.npcs.get(&active_talk.object_id)?;
    if npc.dead || npc.template.self_id != active_talk.self_id {
        return None;
    }
    if resolve_multisell_list(
        npc.template.self_id,
        npc.template.self_id,
        &npc.template.kind,
        &npc.template.title,
    )
    .is_none()
    {
        return None;
    }
    let nsnap = state.hot_world.get_entity(active_talk.object_id)?;
    let dx = f64::from(psnap.x) - f64::from(nsnap.x);
    let dy = f64::from(psnap.y) - f64::from(nsnap.y);
    let dz = (f64::from(psnap.z) - f64::from(nsnap.z)).abs();
    if dx * dx + dy * dy > MULTISELL_INTERACT_RANGE * MULTISELL_INTERACT_RANGE
        || dz > MULTISELL_INTERACT_RANGE
    {
        return None;
    }
    Some((
        active_talk.object_id,
        active_talk.self_id,
        char_id,
        npc.template.kind.clone(),
        npc.template.title.clone(),
    ))
}

fn item_class2(world_data: &LoadedWorldData, self_id: u32) -> i32 {
    world_data
        .item_wire
        .get(&self_id)
        .map_or(0, |w| i32::from(w.class2))
}

fn item_stackable(world_data: &LoadedWorldData, self_id: u32) -> bool {
    world_data
        .item_wire
        .get(&self_id)
        .is_some_and(|w| w.stackable)
}

fn item_body_part_wire(world_data: &LoadedWorldData, self_id: u32) -> i32 {
    world_data.item_wire.get(&self_id).map_or(0, |w| {
        let wearable = w.class1 == 0 || w.class1 == 1;
        if !wearable || w.slot >= 31 {
            0
        } else {
            (1u32 << w.slot) as i32
        }
    })
}

/// Sums `ref_price * amount` in `i128` across taxable non-Adena ingredients
/// (`amount > 0`) so non-Adena valuations above `MAX_ADENA` never fail prematurely.
fn non_adena_tax_ref_base(
    world_data: &LoadedWorldData,
    required: &[multisell::MultiSellItem],
    duty_free: bool,
) -> Option<i128> {
    let mut total = 0i128;
    for req in required {
        if req.amount <= 0
            || req.self_id == multisell::ADENA_ITEM_ID
            || !multisell::is_taxable_ingredient(duty_free, req.self_id)
        {
            continue;
        }
        let ref_price = world_data
            .static_world
            .get_item(req.self_id)
            .map(|t| t.price)
            .filter(|p| p.is_finite() && *p > 0.0 && *p <= i64::MAX as f64)
            .map_or(0i128, |p| i128::from(p.floor() as i64));
        let line = ref_price.checked_mul(i128::from(req.amount))?;
        total = total.checked_add(line)?;
    }
    Some(total)
}

/// Computes the Adena tax due on a non-Adena reference valuation in `i128` and
/// validates only the resulting Adena tax against `MAX_ADENA`.
fn compute_non_adena_adena_tax(ref_base_total: i128, rate_pct: i64) -> Option<i64> {
    if ref_base_total <= 0 {
        return Some(0);
    }
    let rate = i128::from(rate_pct.clamp(0, 100));
    let tax = ref_base_total.checked_mul(rate)? / 100;
    if tax < 0 || tax > i128::from(MAX_ADENA) {
        return None;
    }
    Some(tax as i64)
}

fn encode_multisell_entry_ingredients(
    world_data: &LoadedWorldData,
    row: &multisell::MultiSellEntry,
    duty_free: bool,
    keep_enchanted: bool,
    enchant: i16,
    castle_tax: Option<ShopTaxQuote>,
) -> Option<(i32, Vec<i32>, Vec<i16>)> {
    let has_adena = row.required.iter().any(|r| r.self_id == multisell::ADENA_ITEM_ID);
    let extra_adena_tax = if !has_adena && !duty_free {
        if let Some(quote) = castle_tax {
            let ref_base = non_adena_tax_ref_base(world_data, &row.required, duty_free)?;
            let tax = compute_non_adena_adena_tax(ref_base, quote.rate)?;
            (tax > 0).then_some(tax)
        } else {
            None
        }
    } else {
        None
    };
    let ing_count = row.required.len() + usize::from(extra_adena_tax.is_some());
    let mut ingredients = Vec::with_capacity(ing_count * 3);
    let mut ing_enchants = Vec::with_capacity(ing_count);
    for req in &row.required {
        let display_amount = if req.self_id == multisell::ADENA_ITEM_ID
            && multisell::is_taxable_ingredient(duty_free, req.self_id)
        {
            match castle_tax {
                Some(quote) => display_price_at_rate(req.amount, quote.rate),
                None => req.amount,
            }
        } else {
            req.amount
        };
        ingredients.extend_from_slice(&[
            req.self_id as i32,
            item_class2(world_data, req.self_id),
            display_amount.clamp(1, i64::from(i32::MAX)) as i32,
        ]);
        let ing_ench = if keep_enchanted && !item_stackable(world_data, req.self_id) {
            enchant
        } else {
            0
        };
        ing_enchants.push(ing_ench);
    }
    if let Some(tax) = extra_adena_tax {
        ingredients.extend_from_slice(&[
            multisell::ADENA_ITEM_ID as i32,
            item_class2(world_data, multisell::ADENA_ITEM_ID),
            tax.clamp(1, i64::from(i32::MAX)) as i32,
        ]);
        ing_enchants.push(0);
    }
    Some((ing_count as i32, ingredients, ing_enchants))
}

fn plan_multisell_requirements_and_tax(
    world_data: &LoadedWorldData,
    state: &WorldState,
    recipe: &multisell::MultiSellEntry,
    amount: i32,
    duty_free: bool,
    castle_tax: Option<ShopTaxQuote>,
) -> Option<(
    Vec<(u32, i64)>,
    Vec<(u32, i64)>,
    Vec<crate::persistence::CastleFinanceUpdate>,
    Vec<crate::persistence::CastleTaxIncomeEntry>,
)> {
    let mut required: Vec<(u32, i64)> = Vec::with_capacity(recipe.required.len() + 1);
    let mut base_adena_total = 0i64;
    let mut adena_idx: Option<usize> = None;
    for r in &recipe.required {
        let tot = r.amount.checked_mul(i64::from(amount))?;
        if r.self_id == multisell::ADENA_ITEM_ID {
            base_adena_total = base_adena_total.checked_add(tot)?;
            if adena_idx.is_none() {
                adena_idx = Some(required.len());
                required.push((r.self_id, tot));
            } else if let Some(slot) = adena_idx {
                required[slot].1 = base_adena_total;
            }
        } else {
            required.push((r.self_id, tot));
        }
    }
    let mut products = Vec::with_capacity(1 + recipe.extra_results.len());
    products.push((
        recipe.result.self_id,
        recipe.result.amount.checked_mul(i64::from(amount))?,
    ));
    for extra in &recipe.extra_results {
        products.push((
            extra.self_id,
            extra.amount.checked_mul(i64::from(amount))?,
        ));
    }
    let (finance_updates, income_entries) = if let Some(quote) = castle_tax {
        if !duty_free {
            if let Some(slot) = adena_idx {
                if base_adena_total > 0 {
                    let (charged, updates, income) =
                        plan_castle_tax_settlement(state, quote, base_adena_total)?;
                    required[slot].1 = charged;
                    (updates, income)
                } else {
                    (Vec::new(), Vec::new())
                }
            } else {
                let unit_ref_base = non_adena_tax_ref_base(world_data, &recipe.required, duty_free)?;
                let ref_base_total = unit_ref_base.checked_mul(i128::from(amount))?;
                let tax = compute_non_adena_adena_tax(ref_base_total, quote.rate)?;
                if tax > 0 {
                    let (updates, income) = plan_castle_tax_distribution(state, quote, tax)?;
                    required.push((multisell::ADENA_ITEM_ID, tax));
                    (updates, income)
                } else {
                    (Vec::new(), Vec::new())
                }
            }
        } else {
            (Vec::new(), Vec::new())
        }
    } else {
        (Vec::new(), Vec::new())
    };
    Some((required, products, finance_updates, income_entries))
}

/// Handles `bypass -h multisell <listId>`.
pub(super) fn handle_bypass_multisell(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(list_id) = parts.get(1).and_then(|s| s.parse::<u32>().ok()) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let Some((npc_obj_id, npc_self_id, char_id, npc_kind, npc_title)) =
        nearby_multisell_npc(state, conn_id)
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if super::teleport::refuse_karma_town_service(
        &runtime.world_data,
        state,
        conn_id,
        npc_obj_id,
        outbound,
    ) {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.active_multisell = None;
        }
        return;
    }
    let Some(list_def) = resolve_multisell_list(list_id, npc_self_id, &npc_kind, &npc_title) else {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.active_multisell = None;
        }
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let castle_tax = if !list_def.duty_free {
        npc_shop_tax_quote(state, npc_obj_id)
    } else {
        None
    };
    send_multisell_list_def(
        runtime,
        state,
        conn_id,
        char_id,
        npc_obj_id,
        &list_def,
        castle_tax,
        outbound,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn send_multisell_list_def(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    npc_obj_id: u32,
    list_def: &multisell::MultiSellListDef,
    castle_tax: Option<ShopTaxQuote>,
    outbound: &mut Vec<OutboundCmd>,
) {
    let list_id = list_def.list_id;

    // For `keep_enchanted` lists, snapshot unequipped non-pet-locked enchant levels per item selfId.
    let owned_enchants: HashMap<u32, BTreeSet<i16>> = if list_def.keep_enchanted {
        let Ok(st) = runtime.store.lock() else {
            return;
        };
        let mut map: HashMap<u32, BTreeSet<i16>> = HashMap::new();
        if let Some(ch) = st.character_by_id(char_id) {
            for it in &ch.items {
                if it.equipped
                    || it.amount <= 0
                    || super::summon::is_pet_control_item_locked(state, &st, char_id, it.id)
                    || item_stackable(&runtime.world_data, it.self_id)
                {
                    continue;
                }
                map.entry(it.self_id).or_default().insert(it.enchant.max(0));
            }
        }
        map
    } else {
        HashMap::new()
    };

    if let Some(s) = state.sessions.get_mut(&conn_id) {
        s.active_npc_shop = None;
        s.active_npc_sell_shop = None;
        s.active_warehouse = None;
        s.active_multisell = Some(ActiveMultiSell {
            list_id,
            npc_object_id: npc_obj_id,
            char_id,
            duty_free: list_def.duty_free,
            keep_enchanted: list_def.keep_enchanted,
            castle_tax,
        });
    }

    // Expand entries: `keep_enchanted` lists emit one wire row per owned enchant level
    // (falling back to +0 preview when the player owns none of the primary non-stackable item).
    let mut expanded: Vec<(usize, i16, &multisell::MultiSellEntry)> = Vec::new();
    for (idx, row) in list_def.entries.iter().enumerate() {
        if list_def.keep_enchanted {
            let mut enchants = BTreeSet::new();
            for req in &row.required {
                if !item_stackable(&runtime.world_data, req.self_id) {
                    if let Some(found) = owned_enchants.get(&req.self_id) {
                        enchants.extend(found.iter().copied());
                    }
                }
            }
            if enchants.is_empty() {
                enchants.insert(0);
            }
            for e in enchants {
                expanded.push((idx, e, row));
            }
        } else {
            expanded.push((idx, 0, row));
        }
    }

    let chunks = expanded.chunks(MULTISELL_PAGE_SIZE);
    let total_pages = chunks.len();
    for (page_idx, page_rows) in chunks.enumerate() {
        let mut headers = Vec::with_capacity(page_rows.len() * MULTISELL_MULTI_ENTRY_I32_STRIDE);
        let mut products = Vec::with_capacity(page_rows.len() * MULTISELL_PROD_I32_STRIDE);
        let mut prod_enchants = Vec::with_capacity(page_rows.len());
        let mut ingredients = Vec::new();
        let mut ing_enchants = Vec::new();
        for &(entry_idx, enchant, row) in page_rows {
            let Some(entry_id) = multisell::encode_entry_id(entry_idx, i32::from(enchant)) else {
                continue;
            };
            let Some((ing_count, row_ings, row_ing_enchants)) = encode_multisell_entry_ingredients(
                &runtime.world_data,
                row,
                list_def.duty_free,
                list_def.keep_enchanted,
                enchant,
                castle_tax,
            ) else {
                continue;
            };
            let prod_count = 1 + row.extra_results.len();
            headers.extend_from_slice(&[entry_id, prod_count as i32, ing_count]);
            for (prod_idx, prod) in std::iter::once(&row.result)
                .chain(row.extra_results.iter())
                .enumerate()
            {
                products.extend_from_slice(&[
                    prod.self_id as i32,
                    item_body_part_wire(&runtime.world_data, prod.self_id),
                    item_class2(&runtime.world_data, prod.self_id),
                    prod.amount.clamp(1, i64::from(i32::MAX)) as i32,
                ]);
                prod_enchants.push(if prod_idx == 0 { enchant } else { 0 });
            }
            ingredients.extend_from_slice(&row_ings);
            ing_enchants.extend_from_slice(&row_ing_enchants);
        }
        let finished = page_idx + 1 >= total_pages;
        let pkt = encode_multi_sell_list_with_products(
            list_id as i32,
            (page_idx + 1) as i32,
            finished,
            MULTISELL_PAGE_SIZE as i32,
            &headers,
            &products,
            &prod_enchants,
            &ingredients,
            &ing_enchants,
        );
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }
    let fail = encode_action_failed();
    queue_send(&mut state.sessions, conn_id, &fail, outbound);
}

impl GameRuntime {
    /// Handles `MultiSellChoose` (`0xa7`).
    pub(super) fn on_multi_sell_choose(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        list_id: i32,
        entry_id: i32,
        amount: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(ctx) = state.sessions.get(&conn_id).and_then(|s| s.active_multisell) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        if super::teleport::refuse_karma_town_service(
            &self.world_data,
            state,
            conn_id,
            ctx.npc_object_id,
            outbound,
        ) {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.active_multisell = None;
            }
            return;
        }
        let Some((npc_obj_id, npc_self_id, char_id, npc_kind, npc_title)) =
            nearby_multisell_npc(state, conn_id)
        else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        if amount < 1
            || amount > MULTISELL_MAX_AMOUNT
            || list_id <= 0
            || list_id as u32 != ctx.list_id
            || ctx.npc_object_id != npc_obj_id
            || ctx.char_id != char_id
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if resolve_multisell_list(ctx.list_id, npc_self_id, &npc_kind, &npc_title).is_none() {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let Some((recipe, requested_enchant_i16)) = (if multisell::fetch_list(ctx.list_id).is_some()
        {
            multisell::resolve_entry(ctx.list_id, entry_id)
        } else if !ctx.keep_enchanted
            && ctx.list_id == npc_self_id
            && is_blacksmith_npc(&npc_kind, &npc_title)
        {
            multisell::decode_entry_id(entry_id, false).and_then(|(idx, ench)| {
                let ench_i16 = i16::try_from(ench).ok()?;
                let entry = multisell::town_blacksmith_dual_swords()
                    .into_iter()
                    .nth(idx)?;
                Some((entry, ench_i16))
            })
        } else {
            None
        }) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        if ctx.keep_enchanted && amount != 1 {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let keep_enchant = if ctx.keep_enchanted {
            Some(requested_enchant_i16)
        } else {
            None
        };
        if !ctx.duty_free {
            let current_quote = npc_shop_tax_quote(state, npc_obj_id);
            if quote_changed(ctx.castle_tax.as_ref(), current_quote.as_ref()) {
                let name = state
                    .sessions
                    .get(&conn_id)
                    .and_then(|s| s.actor.as_ref())
                    .map(|a| a.name.clone())
                    .unwrap_or_default();
                let speak = encode_speak(char_id as i32, CHAT_ALL, &name, MULTISELL_QUOTE_CHANGED);
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &speak, outbound);
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
        }
        let max_load = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref())
            .map_or(0.0, |a| a.max_load);
        let require_zero_enchant = !ctx.keep_enchanted
            && (multisell::is_dual_sword_smith(ctx.list_id)
                || (ctx.list_id == npc_self_id && is_blacksmith_npc(&npc_kind, &npc_title)));

        self.execute_multisell_choose_entry(
            state,
            conn_id,
            char_id,
            &recipe,
            amount,
            ctx.duty_free,
            ctx.castle_tax,
            max_load,
            require_zero_enchant,
            keep_enchant,
            outbound,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn execute_multisell_choose_entry(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        recipe: &multisell::MultiSellEntry,
        amount: i32,
        duty_free: bool,
        castle_tax: Option<ShopTaxQuote>,
        max_load: f64,
        require_zero_enchant: bool,
        keep_enchant: Option<i16>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((required, products, finance_updates, income_entries)) =
            plan_multisell_requirements_and_tax(
                &self.world_data,
                state,
                recipe,
                amount,
                duty_free,
                castle_tax,
            )
        else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        let locked_ids: std::collections::HashSet<i64> = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            st.character_by_id(char_id)
                .map(|ch| {
                    ch.items
                        .iter()
                        .filter(|it| {
                            super::summon::is_pet_control_item_locked(state, &st, char_id, it.id)
                        })
                        .map(|it| it.id)
                        .collect()
                })
                .unwrap_or_default()
        };

        let result = {
            let Ok(mut st) = self.store.lock() else {
                return;
            };
            st.exchange_multisell_atomic_multi_product(
                char_id,
                &required,
                &products,
                max_load,
                require_zero_enchant,
                keep_enchant,
                &locked_ids,
                &finance_updates,
                &income_entries,
            )
        };

        match result {
            Ok(()) => {
                if !finance_updates.is_empty() {
                    let applied: Vec<(u32, i64)> = finance_updates
                        .iter()
                        .map(|u| (u.castle_id as u32, u.treasury))
                        .collect();
                    apply_castle_finance_updates(state, &applied);
                }
                refresh_actor_equipment_and_stats(
                    &self.world_data,
                    &self.store,
                    state,
                    conn_id,
                    false,
                    false,
                    true,
                    outbound,
                );
            }
            Err(_) => {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::{AddItemSpec, NewCharacterSpec};
    use l2_c4_protocol::wire::PacketReader;
    use std::sync::atomic::{AtomicU64, Ordering};

    static MS_SEQ: AtomicU64 = AtomicU64::new(1);

    #[test]
    fn galladucci_luxury_exchange_conserves_crystals_and_rejects_shortfall() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let seq = MS_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("l2_ms_test_{}_{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (mut store, _) = WorldStore::open(&dir.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "test").unwrap();
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "LuxuryBuyer".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 40,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 200.0,
                max_cp: 200.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap();
        store
            .add_item(
                ch.id,
                AddItemSpec {
                    self_id: multisell::CRYSTAL_C_ID,
                    name: "Crystal: C-Grade".to_string(),
                    amount: 573,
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
                    self_id: multisell::CRYSTAL_D_ID,
                    name: "Crystal: D-Grade".to_string(),
                    amount: 2865,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let state = WorldState {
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
            world_data: Arc::clone(&world_data),
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        let mut state = runtime.state.lock().unwrap();
        let npc_oid = state.npc_world.allocate_id();
        let tmpl = Arc::clone(world_data.npc_templates.get(&7097).expect("7097"));
        state.hot_world.upsert_entity(EntitySpec {
            entity_id: ch.id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 500.0,
            max_hp: 500.0,
            mp: 200.0,
            max_mp: 200.0,
            cp: 200.0,
            max_cp: 200.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        }).unwrap();
        state.hot_world.upsert_entity(EntitySpec {
            entity_id: npc_oid,
            flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: 100.0,
            max_hp: 100.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: 10.0,
            y: 0.0,
            z: 0.0,
            move_speed: 80.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        }).unwrap();
        state.npc_world.npcs.insert(
            npc_oid,
            NpcInstance {
                id: npc_oid,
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
                home_x: 10,
                home_y: 0,
                home_z: 0,
            },
        );
        let (_, view) = {
            let st = store.lock().unwrap();
            let ch_now = st.character_by_id(ch.id).unwrap();
            build_user_info_and_view_with_stats(&ch_now, &world_data, 0, true)
        };
        let mut s = ConnSession::new([0u8; 8]);
        s.phase = ConnPhase::InWorld;
        s.username = Some("headless_1".to_string());
        s.selected_char_id = Some(ch.id);
        s.actor = Some(view);
        s.active_npc_talk = Some(ActiveNpcTalk {
            self_id: 7097,
            object_id: npc_oid,
            name: "Galladucci".to_string(),
            title: String::new(),
        });
        state.char_to_conn.insert(ch.id, 1);
        state.sessions.insert(1, s);

        let mut out = Vec::new();
        handle_bypass_multisell(&runtime, &mut state, 1, &["multisell", "7097"], &mut out);
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0xd0)));

        // Positive control: exact crystals buy Flamberge (71).
        out.clear();
        runtime.on_multi_sell_choose(&mut state, 1, 7097, 100_000, 1, &mut out);
        {
            let st = store.lock().unwrap();
            let after = st.character_by_id(ch.id).unwrap();
            assert!(after.items.iter().any(|i| i.self_id == 71), "Flamberge granted");
            assert!(!after.items.iter().any(|i| i.self_id == multisell::CRYSTAL_C_ID), "C crystals consumed");
            assert!(!after.items.iter().any(|i| i.self_id == multisell::CRYSTAL_D_ID), "D crystals consumed");
        }

        // Negative control: second purchase fails cleanly with ActionFailed (0x25) and zero crystal balance.
        out.clear();
        runtime.on_multi_sell_choose(&mut state, 1, 7097, 100_000, 1, &mut out);
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)));
        assert_eq!(
            store.lock().unwrap().character_by_id(ch.id).unwrap().items.iter().filter(|i| i.self_id == 71).count(),
            1,
            "second purchase without crystals must fail"
        );

        // Cross-NPC allowlist: Galladucci (7097) refuses Alexandria's list (7098) and blacksmith list (1001).
        for denied in ["7098", "1001"] {
            out.clear();
            handle_bypass_multisell(&runtime, &mut state, 1, &["multisell", denied], &mut out);
            assert!(
                out.iter().all(|c| !matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0xd0)),
                "7097 must not serve unauthorized list {denied}"
            );
            assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)));
        }

        // Mismatched list_id choose (7098 while active is 7097) must fail cleanly.
        out.clear();
        handle_bypass_multisell(&runtime, &mut state, 1, &["multisell", "7097"], &mut out);
        out.clear();
        runtime.on_multi_sell_choose(&mut state, 1, 7098, 100_000, 1, &mut out);
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)));

        // Karma > 0 refuses both opening and choosing multisell.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 240;
        out.clear();
        handle_bypass_multisell(&runtime, &mut state, 1, &["multisell", "7097"], &mut out);
        assert!(out.iter().all(|c| !matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0xd0)));
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x4a)));
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)));
        state.sessions.get_mut(&1).unwrap().active_multisell = Some(ActiveMultiSell {
            list_id: 7097,
            npc_object_id: npc_oid,
            char_id: ch.id,
            duty_free: true,
            keep_enchanted: false,
            castle_tax: None,
        });
        out.clear();
        runtime.on_multi_sell_choose(&mut state, 1, 7097, 100_000, 1, &mut out);
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x4a)));
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)));
        assert!(state.sessions[&1].active_multisell.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn multisell_keep_enchanted_and_positive_castle_tax_settle_atomically() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let seq = MS_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("l2_ms_tax_test_{}_{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (mut store, _) = WorldStore::open(&dir.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "test").unwrap();
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "TaxTester".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 40,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 200.0,
                max_cp: 200.0,
                loc_x: 77_458,
                loc_y: 148_169,
                loc_z: -3_595,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap();
        store
            .add_item(
                ch.id,
                AddItemSpec {
                    self_id: 123,
                    name: "Saber".to_string(),
                    amount: 1,
                    enchant: 3,
                    slot: 0,
                    stackable: false,
                },
            )
            .unwrap();
        store
            .add_item(
                ch.id,
                AddItemSpec {
                    self_id: multisell::ADENA_ITEM_ID,
                    name: "Adena".to_string(),
                    amount: 2_000,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut sim = WorldSim::default();
        sim.sieges = super::super::siege::build_castles(&sim.config, start_ms as i64);
        let giran_castle_id = l2_siege_core::rules::territory_castle_id(77_458, 148_169).unwrap() as u32;
        if let Some(c) = sim.sieges.iter_mut().find(|c| c.id == giran_castle_id) {
            c.owner_clan_id = Some(42);
            c.tax_percent = 15;
            c.treasury = 0;
        }
        let state = WorldState {
            sim,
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
            world_data: Arc::clone(&world_data),
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        let mut state = runtime.state.lock().unwrap();
        let npc_oid = state.npc_world.allocate_id();
        let tmpl = Arc::clone(world_data.npc_templates.get(&7300).expect("7300"));
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: ch.id as u32,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 200.0,
                max_cp: 200.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: 77_458.0,
                y: 148_169.0,
                z: -3_595.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: npc_oid,
                flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
                hp: 100.0,
                max_hp: 100.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 0.0,
                x: 77_468.0,
                y: 148_169.0,
                z: -3_595.0,
                move_speed: 80.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.npc_world.npcs.insert(
            npc_oid,
            NpcInstance {
                id: npc_oid,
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
                home_x: 77_468,
                home_y: 148_169,
                home_z: -3_595,
            },
        );
        let (_, view) = {
            let st = store.lock().unwrap();
            let ch_now = st.character_by_id(ch.id).unwrap();
            build_user_info_and_view_with_stats(&ch_now, &world_data, 0, true)
        };
        let mut s = ConnSession::new([0u8; 8]);
        s.phase = ConnPhase::InWorld;
        s.username = Some("headless_1".to_string());
        s.selected_char_id = Some(ch.id);
        s.actor = Some(view);
        s.active_npc_talk = Some(ActiveNpcTalk {
            self_id: 7300,
            object_id: npc_oid,
            name: "Pushkin".to_string(),
            title: "Blacksmith".to_string(),
        });
        state.char_to_conn.insert(ch.id, 1);
        state.sessions.insert(1, s);

        // Open list 1001 (`duty_free=false`, `keep_enchanted=true`) under 15% castle tax.
        let mut out = Vec::new();
        handle_bypass_multisell(&runtime, &mut state, 1, &["multisell", "1001"], &mut out);
        let ms_frame = out
            .iter()
            .find_map(|c| match c {
                OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0xd0 => Some(f),
                _ => None,
            })
            .expect("list 1001 0xd0");
        let mut r = PacketReader::new(&ms_frame[2..]);
        assert_eq!(r.read_d().unwrap(), 1001);
        let _ = r.read_d().unwrap();
        let _ = r.read_d().unwrap();
        let _ = r.read_d().unwrap();
        let count = r.read_d().unwrap();
        assert!(count >= 7);
        assert_eq!(r.read_d().unwrap(), 100_003); // Saber +3 -> Hand Axe +3
        let _ = r.read_c().unwrap();
        assert_eq!(r.read_h().unwrap(), 1);
        assert_eq!(r.read_h().unwrap(), 2);
        assert_eq!(r.read_h().unwrap(), 156);
        let _ = r.read_d().unwrap();
        let _ = r.read_h().unwrap();
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_h().unwrap(), 3); // product enchant +3
        assert_eq!(r.read_h().unwrap(), 123);
        let _ = r.read_h().unwrap();
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_h().unwrap(), 3); // ingredient enchant +3
        assert_eq!(r.read_h().unwrap(), 57);
        let _ = r.read_h().unwrap();
        assert_eq!(r.read_d().unwrap(), 1_150); // 1000 + 15% tax
        assert_eq!(r.read_h().unwrap(), 0);

        // Negative control: mismatched enchant (+0 instead of +3) fails without mutation.
        out.clear();
        runtime.on_multi_sell_choose(&mut state, 1, 1001, 100_000, 1, &mut out);
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)));
        // Negative control: amount > 1 rejected on keep_enchanted list.
        out.clear();
        runtime.on_multi_sell_choose(&mut state, 1, 1001, 100_003, 2, &mut out);
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)));

        // Negative control: tax quote changed mid-window rejects cleanly with Speak + ActionFailed.
        if let Some(c) = state.sim.sieges.iter_mut().find(|c| c.id == giran_castle_id) {
            c.tax_percent = 10;
        }
        out.clear();
        runtime.on_multi_sell_choose(&mut state, 1, 1001, 100_003, 1, &mut out);
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x4a)));
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)));
        if let Some(c) = state.sim.sieges.iter_mut().find(|c| c.id == giran_castle_id) {
            c.tax_percent = 15;
        }

        // Positive control: exchange Saber +3 + 1150 Adena -> Hand Axe +3.
        // Giran sysget_rate = 75% (Aden unowned): credited gross = trunc(150 * 25 / 100) = 37.
        out.clear();
        runtime.on_multi_sell_choose(&mut state, 1, 1001, 100_003, 1, &mut out);
        let st = store.lock().unwrap();
        let after = st.character_by_id(ch.id).unwrap();
        let hand_axe = after.items.iter().find(|i| i.self_id == 156).expect("Hand Axe delivered");
        assert_eq!(hand_axe.enchant, 3, "keep_enchanted must preserve +3");
        assert!(!after.items.iter().any(|i| i.self_id == 123), "Saber +3 consumed");
        let adena_left: i64 = after.items.iter().filter(|i| i.self_id == 57).map(|i| i.amount).sum();
        assert_eq!(adena_left, 850, "2000 - (1000 + 150 tax) = 850");
        let castle = state.sim.sieges.iter().find(|c| c.id == giran_castle_id).unwrap();
        assert_eq!(castle.treasury, 37, "Giran treasury credited trunc(150 * 25 / 100) = 37");
        let income_24h = st.castle_tax_income_24h(state.epoch_now_ms()).unwrap();
        assert_eq!(income_24h.get(&giran_castle_id).copied(), Some(37));
        drop(st);

        // Cross-NPC allowlist: Pushkin (7300) refuses Galladucci (7097) and another smith's station (7846).
        for denied in ["7097", "7846"] {
            out.clear();
            handle_bypass_multisell(&runtime, &mut state, 1, &["multisell", denied], &mut out);
            assert!(
                out.iter().all(|c| !matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0xd0)),
                "7300 must not serve unauthorized list {denied}"
            );
            assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)));
        }

        // Non-vacuous negative control: hold 2x Saber +3 so dual-sword smith 7300
        // (keep_enchanted=false, require_zero_enchant=true) MUST reject purely due to enchant.
        {
            let mut st = store.lock().unwrap();
            for _ in 0..2 {
                st.add_item(
                    ch.id,
                    AddItemSpec {
                        self_id: 123,
                        name: "Saber".to_string(),
                        amount: 1,
                        enchant: 3,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap();
            }
        }
        out.clear();
        handle_bypass_multisell(&runtime, &mut state, 1, &["multisell", "7300"], &mut out);
        for eid in [100_000, 100_003] {
            out.clear();
            runtime.on_multi_sell_choose(&mut state, 1, 7300, eid, 1, &mut out);
            assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)));
        }
        {
            let st = store.lock().unwrap();
            let check = st.character_by_id(ch.id).unwrap();
            assert_eq!(
                check.items.iter().filter(|i| i.self_id == 123 && i.enchant == 3).count(),
                2,
                "both +3 Sabers must remain intact"
            );
            assert!(!check.items.iter().any(|i| i.self_id == 2516), "no Saber*Saber crafted from +3 Sabers");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn floran_sanctuary_exempts_karma_while_giran_and_diamond_exchange_refuse() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut state = WorldState {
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
        let floran_npc = state.npc_world.allocate_id();
        let giran_npc = state.npc_world.allocate_id();
        for (oid, x, y, z) in [
            (floran_npc, 16_970.0, 170_391.0, -3_496.0), // Grocer Pano in Floran Village
            (giran_npc, 80_518.0, 147_922.0, -3_506.0),  // Merchant Helvetia in Giran
        ] {
            state
                .hot_world
                .upsert_entity(EntitySpec {
                    entity_id: oid,
                    flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 100.0,
                    max_mp: 100.0,
                    cp: 0.0,
                    max_cp: 0.0,
                    hp_regen: 1.0,
                    mp_regen: 1.0,
                    cp_regen: 0.0,
                    x,
                    y,
                    z,
                    move_speed: 80.0,
                    aggro_radius: 0.0,
                    aggro_eligible_at_ms: 0,
                    lod_tier: 0,
                })
                .unwrap();
        }
        let seq = MS_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("l2_floran_test_{}_{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (mut store, _) = WorldStore::open(&dir.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "test").unwrap();
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "ChaoticTest".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 40,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 200.0,
                max_cp: 200.0,
                loc_x: 83_396,
                loc_y: 147_904,
                loc_z: -3_404,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap();
        store.update_character_pvp_pk_karma(ch.id, 0, 1, 240).unwrap();
        let (_, mut view) = {
            let ch_now = store.character_by_id(ch.id).unwrap();
            build_user_info_and_view_with_stats(&ch_now, &world_data, 0, true)
        };
        view.karma = 240;
        let store = Arc::new(Mutex::new(store));
        let runtime = GameRuntime {
            opts: GameServerOptions::default(),
            world_data: Arc::clone(&world_data),
            store,
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        let mut state = runtime.state.lock().unwrap();
        let gk_oid = state.npc_world.allocate_id();
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: ch.id as u32,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 200.0,
                max_cp: 200.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: 83_396.0,
                y: 147_904.0,
                z: -3_404.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: gk_oid,
                flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
                hp: 100.0,
                max_hp: 100.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 0.0,
                x: 83_396.0,
                y: 147_904.0,
                z: -3_404.0,
                move_speed: 80.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        let gk_tmpl = Arc::clone(world_data.npc_templates.get(&7080).expect("7080"));
        state.npc_world.npcs.insert(
            gk_oid,
            NpcInstance {
                id: gk_oid,
                template: gk_tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 83_396,
                home_y: 147_904,
                home_z: -3_404,
            },
        );
        let mut s = ConnSession::new([0u8; 8]);
        s.phase = ConnPhase::InWorld;
        s.username = Some("headless_1".to_string());
        s.selected_char_id = Some(ch.id);
        s.actor = Some(view);
        s.active_npc_talk = Some(ActiveNpcTalk {
            self_id: 7080,
            object_id: gk_oid,
            name: "Clarissa".to_string(),
            title: "Gatekeeper".to_string(),
        });
        state.sessions.insert(1, s);

        let mut out = Vec::new();
        assert!(!super::super::teleport::refuse_karma_town_service(
            &world_data,
            &mut state,
            1,
            floran_npc,
            &mut out,
        ));
        assert!(out.is_empty());
        assert!(super::super::teleport::refuse_karma_town_service(
            &world_data,
            &mut state,
            1,
            giran_npc,
            &mut out,
        ));
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x4a)));
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)));

        // Gatekeeper Clarissa (7080) diamond-exchange also refuses karma > 0.
        out.clear();
        super::super::teleport::handle_bypass_diamond_exchange(
            &runtime,
            &mut state,
            1,
            &["diamond-exchange"],
            &mut out,
        );
        assert!(out.iter().all(|c| !matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x0f)));
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x4a)));
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wilbert_7846_rejects_out_of_bounds_pushkin_entries_even_with_materials() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let seq = MS_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("l2_ms_wilbert_{}_{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (mut store, _) = WorldStore::open(&dir.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "test").unwrap();
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "WilbertTester".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 65,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 200.0,
                max_cp: 200.0,
                loc_x: 150_608,
                loc_y: 28_510,
                loc_z: -2_247,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap();
        // Hold exact ingredients for Pushkin-only entry #63 (6580 Tallum Blade*Dark Legion's Edge).
        for (sid, name) in [(80u32, "Tallum Blade"), (2500u32, "Dark Legion's Edge")] {
            store
                .add_item(
                    ch.id,
                    AddItemSpec {
                        self_id: sid,
                        name: name.to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap();
        }
        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let state = WorldState {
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
            world_data: Arc::clone(&world_data),
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        let mut state = runtime.state.lock().unwrap();
        let npc_oid = state.npc_world.allocate_id();
        let tmpl = Arc::clone(world_data.npc_templates.get(&7846).expect("7846 Wilbert"));
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: ch.id as u32,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 200.0,
                max_cp: 200.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: 150_608.0,
                y: 28_510.0,
                z: -2_247.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: npc_oid,
                flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
                hp: 100.0,
                max_hp: 100.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 0.0,
                x: 150_618.0,
                y: 28_510.0,
                z: -2_247.0,
                move_speed: 80.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.npc_world.npcs.insert(
            npc_oid,
            NpcInstance {
                id: npc_oid,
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
                home_x: 150_618,
                home_y: 28_510,
                home_z: -2_247,
            },
        );
        let (_, view) = {
            let st = store.lock().unwrap();
            let ch_now = st.character_by_id(ch.id).unwrap();
            build_user_info_and_view_with_stats(&ch_now, &world_data, 0, true)
        };
        let mut s = ConnSession::new([0u8; 8]);
        s.phase = ConnPhase::InWorld;
        s.username = Some("headless_1".to_string());
        s.selected_char_id = Some(ch.id);
        s.actor = Some(view);
        s.active_npc_talk = Some(ActiveNpcTalk {
            self_id: 7846,
            object_id: npc_oid,
            name: "Wilbert".to_string(),
            title: "Blacksmith".to_string(),
        });
        state.char_to_conn.insert(ch.id, 1);
        state.sessions.insert(1, s);

        let mut out = Vec::new();
        handle_bypass_multisell(&runtime, &mut state, 1, &["multisell", "7846"], &mut out);
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0xd0)));

        // Out-of-bounds indices (26 = first past Wilbert's 26 entries, 63 = Pushkin's 6580) MUST fail.
        for bad_entry_id in [2_700_000, 6_400_000] {
            out.clear();
            runtime.on_multi_sell_choose(&mut state, 1, 7846, bad_entry_id, 1, &mut out);
            assert!(
                out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)),
                "Wilbert 7846 must reject out-of-bounds Pushkin entry {bad_entry_id}"
            );
        }
        let st = store.lock().unwrap();
        let after = st.character_by_id(ch.id).unwrap();
        assert!(after.items.iter().any(|i| i.self_id == 80), "Tallum Blade retained");
        assert!(after.items.iter().any(|i| i.self_id == 2500), "Dark Legion's Edge retained");
        assert!(!after.items.iter().any(|i| i.self_id == 6580), "Pushkin-only 6580 must not be crafted at Wilbert");
        drop(st);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn non_adena_tax_ref_base_preview_and_settlement_handle_normal_and_over_max_adena_bases() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let stem_price = world_data
            .static_world
            .get_item(1864)
            .expect("stem 1864")
            .price
            .floor() as i64;
        assert!(stem_price > 0, "stem 1864 must have positive reference price");
        let req_mixed = vec![
            multisell::MultiSellItem { self_id: 1864, amount: 2 },
            multisell::MultiSellItem { self_id: multisell::ADENA_ITEM_ID, amount: 500 },
            multisell::MultiSellItem { self_id: 1864, amount: -3 },
        ];
        assert_eq!(
            non_adena_tax_ref_base(&world_data, &req_mixed, false),
            Some(i128::from(stem_price) * 2)
        );
        assert_eq!(non_adena_tax_ref_base(&world_data, &req_mixed, true), Some(0));

        // Build isolated runtime with Giran owned at 15% tax and a seeded player in SQLite.
        let seq = MS_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("l2_ms_non_adena_{}_{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (mut store, _) = WorldStore::open(&dir.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "test").unwrap();
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "NonAdenaTax".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 40,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 200.0,
                max_cp: 200.0,
                loc_x: 77_458,
                loc_y: 148_169,
                loc_z: -3_595,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap();
        let expected_tax = (i128::from(stem_price) * 100 * 15 / 100) as i64;
        assert!(expected_tax > 0);
        let huge_count = (MAX_ADENA / stem_price) + 1_000;
        let huge_ref_base = i128::from(stem_price) * i128::from(huge_count);
        assert!(huge_ref_base > i128::from(MAX_ADENA));
        let huge_expected_tax = (huge_ref_base * 15 / 100) as i64;
        assert!(huge_expected_tax <= MAX_ADENA);
        // Seed exact materials + Adena for normal, explicit-Adena, and over-MAX_ADENA exchanges.
        let total_stems = 100 + 10 + huge_count;
        let total_adena = expected_tax + 1_150 + huge_expected_tax;
        store
            .add_item(
                ch.id,
                AddItemSpec {
                    self_id: 1864,
                    name: "Stem".to_string(),
                    amount: total_stems,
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
                    self_id: multisell::ADENA_ITEM_ID,
                    name: "Adena".to_string(),
                    amount: total_adena,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut sim = WorldSim::default();
        sim.sieges = super::super::siege::build_castles(&sim.config, start_ms as i64);
        let giran_id = l2_siege_core::rules::territory_castle_id(77_458, 148_169).unwrap() as u32;
        if let Some(c) = sim.sieges.iter_mut().find(|c| c.id == giran_id) {
            c.owner_clan_id = Some(42);
            c.tax_percent = 15;
            c.treasury = 0;
        }
        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: ch.id as u32,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 200.0,
                max_cp: 200.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: 77_458.0,
                y: 148_169.0,
                z: -3_595.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        let (_, view) = {
            let st = store.lock().unwrap();
            let ch_now = st.character_by_id(ch.id).unwrap();
            build_user_info_and_view_with_stats(&ch_now, &world_data, 0, true)
        };
        let mut s = ConnSession::new([0u8; 8]);
        s.phase = ConnPhase::InWorld;
        s.username = Some("headless_1".to_string());
        s.selected_char_id = Some(ch.id);
        s.actor = Some(view);
        let state = WorldState {
            sim,
            sessions: HashMap::from([(1, s)]),
            char_to_conn: HashMap::from([(ch.id, 1)]),
            hot_world,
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
            world_data: Arc::clone(&world_data),
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        let mut state = runtime.state.lock().unwrap();
        let quote = l2_siege_core::tax::shop_tax_quote(giran_id, Some(42), 15, 15).expect("quote");

        let non_adena_entry = multisell::MultiSellEntry {
            result: multisell::MultiSellItem { self_id: 156, amount: 1 },
            extra_results: Vec::new(),
            required: vec![multisell::MultiSellItem { self_id: 1864, amount: 100 }],
        };
        let explicit_adena_entry = multisell::MultiSellEntry {
            result: multisell::MultiSellItem { self_id: 156, amount: 1 },
            extra_results: Vec::new(),
            required: vec![
                multisell::MultiSellItem { self_id: 1864, amount: 10 },
                multisell::MultiSellItem { self_id: multisell::ADENA_ITEM_ID, amount: 1_000 },
            ],
        };
        let huge_entry = multisell::MultiSellEntry {
            result: multisell::MultiSellItem { self_id: 156, amount: 1 },
            extra_results: Vec::new(),
            required: vec![multisell::MultiSellItem { self_id: 1864, amount: huge_count }],
        };
        let overflow_entry = multisell::MultiSellEntry {
            result: multisell::MultiSellItem { self_id: 156, amount: 1 },
            extra_results: Vec::new(),
            required: vec![multisell::MultiSellItem { self_id: 1864, amount: MAX_ADENA }],
        };

        // (a) `send_multisell_list_def` wire encoding (0xd0): non-Adena extra Adena tax line,
        // explicit-Adena single tax line, over-MAX_ADENA included, overflow entry omitted.
        let list_def = multisell::MultiSellListDef {
            list_id: 900_001,
            duty_free: false,
            keep_enchanted: false,
            entries: vec![
                non_adena_entry.clone(),
                explicit_adena_entry.clone(),
                huge_entry.clone(),
                overflow_entry.clone(),
            ],
        };
        let mut out = Vec::new();
        send_multisell_list_def(&runtime, &mut state, 1, ch.id, 999, &list_def, Some(quote), &mut out);
        let ms_frame = out
            .iter()
            .find_map(|c| match c {
                OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0xd0 => Some(f),
                _ => None,
            })
            .expect("0xd0 multisell wire frame");
        let mut r = PacketReader::new(&ms_frame[2..]);
        assert_eq!(r.read_d().unwrap(), 900_001);
        let _ = r.read_d().unwrap(); // page
        let _ = r.read_d().unwrap(); // finished
        let _ = r.read_d().unwrap(); // pageSize
        assert_eq!(r.read_d().unwrap(), 3, "overflow entry must be omitted from 0xd0");

        // Entry 1: non-Adena 100 Stem + extra Adena tax line.
        assert_eq!(r.read_d().unwrap(), 100_000);
        let _ = r.read_c().unwrap();
        assert_eq!(r.read_h().unwrap(), 1); // prod count
        assert_eq!(r.read_h().unwrap(), 2); // ing count (100 Stem + extra Adena tax)
        assert_eq!(r.read_h().unwrap(), 156);
        let _ = r.read_d().unwrap();
        let _ = r.read_h().unwrap();
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_h().unwrap(), 0);
        assert_eq!(r.read_h().unwrap(), 1864);
        let _ = r.read_h().unwrap();
        assert_eq!(r.read_d().unwrap(), 100, "Stem count must not be inflated");
        assert_eq!(r.read_h().unwrap(), 0);
        assert_eq!(r.read_h().unwrap(), 57);
        let _ = r.read_h().unwrap();
        assert_eq!(r.read_d().unwrap(), expected_tax as i32);
        assert_eq!(r.read_h().unwrap(), 0);

        // Entry 2: explicit Adena ingredient -> no double-tax.
        assert_eq!(r.read_d().unwrap(), 200_000);
        let _ = r.read_c().unwrap();
        assert_eq!(r.read_h().unwrap(), 1);
        assert_eq!(r.read_h().unwrap(), 2);
        assert_eq!(r.read_h().unwrap(), 156);
        let _ = r.read_d().unwrap();
        let _ = r.read_h().unwrap();
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_h().unwrap(), 0);
        assert_eq!(r.read_h().unwrap(), 1864);
        let _ = r.read_h().unwrap();
        assert_eq!(r.read_d().unwrap(), 10);
        assert_eq!(r.read_h().unwrap(), 0);
        assert_eq!(r.read_h().unwrap(), 57);
        let _ = r.read_h().unwrap();
        assert_eq!(r.read_d().unwrap(), 1_150);
        assert_eq!(r.read_h().unwrap(), 0);

        // Entry 3: ref_base_total > MAX_ADENA whose resulting tax fits in MAX_ADENA.
        assert_eq!(r.read_d().unwrap(), 300_000);
        let _ = r.read_c().unwrap();
        assert_eq!(r.read_h().unwrap(), 1);
        assert_eq!(r.read_h().unwrap(), 2);
        assert_eq!(r.read_h().unwrap(), 156);
        let _ = r.read_d().unwrap();
        let _ = r.read_h().unwrap();
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_h().unwrap(), 0);
        assert_eq!(r.read_h().unwrap(), 1864);
        let _ = r.read_h().unwrap();
        assert_eq!(r.read_d().unwrap(), huge_count.clamp(1, i64::from(i32::MAX)) as i32);
        assert_eq!(r.read_h().unwrap(), 0);
        assert_eq!(r.read_h().unwrap(), 57);
        let _ = r.read_h().unwrap();
        assert_eq!(r.read_d().unwrap(), huge_expected_tax as i32);
        assert_eq!(r.read_h().unwrap(), 0);

        // (b) Real SQLite settlement for non-Adena entry (debit Stem + Adena tax + treasury/income).
        // Giran sysget_rate = 75% (Aden unowned): credited gross = trunc(tax * 25 / 100).
        let expected_credit = (expected_tax * 25) / 100;
        let explicit_credit = (150 * 25) / 100;
        let huge_credit = (huge_expected_tax * 25) / 100;
        out.clear();
        runtime.execute_multisell_choose_entry(
            &mut state, 1, ch.id, &non_adena_entry, 1, false, Some(quote), f64::MAX, false, None, &mut out,
        );
        {
            let st = store.lock().unwrap();
            let after = st.character_by_id(ch.id).unwrap();
            assert_eq!(after.items.iter().filter(|i| i.self_id == 1864).map(|i| i.amount).sum::<i64>(), total_stems - 100);
            assert_eq!(after.items.iter().filter(|i| i.self_id == 57).map(|i| i.amount).sum::<i64>(), total_adena - expected_tax);
            assert_eq!(after.items.iter().filter(|i| i.self_id == 156).count(), 1);
            assert_eq!(st.castle_tax_income_24h(state.epoch_now_ms()).unwrap().get(&giran_id).copied(), Some(expected_credit));
            assert_eq!(state.sim.sieges.iter().find(|c| c.id == giran_id).unwrap().treasury, expected_credit);
        }

        // (c) Real SQLite settlement for explicit Adena entry (no double-tax: +37 credit on 150 tax).
        out.clear();
        runtime.execute_multisell_choose_entry(
            &mut state, 1, ch.id, &explicit_adena_entry, 1, false, Some(quote), f64::MAX, false, None, &mut out,
        );
        {
            let st = store.lock().unwrap();
            let after = st.character_by_id(ch.id).unwrap();
            assert_eq!(after.items.iter().filter(|i| i.self_id == 1864).map(|i| i.amount).sum::<i64>(), total_stems - 110);
            assert_eq!(after.items.iter().filter(|i| i.self_id == 57).map(|i| i.amount).sum::<i64>(), total_adena - expected_tax - 1_150);
            assert_eq!(st.castle_tax_income_24h(state.epoch_now_ms()).unwrap().get(&giran_id).copied(), Some(expected_credit + explicit_credit));
        }

        // (d) Real SQLite settlement for ref_base_total > MAX_ADENA whose tax fits in MAX_ADENA.
        out.clear();
        runtime.execute_multisell_choose_entry(
            &mut state, 1, ch.id, &huge_entry, 1, false, Some(quote), f64::MAX, false, None, &mut out,
        );
        let expected_treasury = expected_credit + explicit_credit + huge_credit;
        {
            let st = store.lock().unwrap();
            let after = st.character_by_id(ch.id).unwrap();
            assert_eq!(after.items.iter().filter(|i| i.self_id == 1864).map(|i| i.amount).sum::<i64>(), 0);
            assert_eq!(after.items.iter().filter(|i| i.self_id == 57).map(|i| i.amount).sum::<i64>(), 0);
            assert_eq!(after.items.iter().filter(|i| i.self_id == 156).count(), 3);
            assert_eq!(st.castle_tax_income_24h(state.epoch_now_ms()).unwrap().get(&giran_id).copied(), Some(expected_treasury));
            assert_eq!(state.sim.sieges.iter().find(|c| c.id == giran_id).unwrap().treasury, expected_treasury);
        }

        // (e) Tax overflow (> MAX_ADENA) emits 0x25 ActionFailed with no state mutation.
        out.clear();
        runtime.execute_multisell_choose_entry(
            &mut state, 1, ch.id, &overflow_entry, 1, false, Some(quote), f64::MAX, false, None, &mut out,
        );
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)));
        {
            let st = store.lock().unwrap();
            assert_eq!(st.castle_tax_income_24h(state.epoch_now_ms()).unwrap().get(&giran_id).copied(), Some(expected_treasury));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn list_511_multi_product_exchange_grants_bonus_adena_and_enforces_capacity() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let seq = MS_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("l2_ms_511_{}_{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (mut store, _) = WorldStore::open(&dir.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "test").unwrap();
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "VergaraTester".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 40,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 200.0,
                max_cp: 200.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap();
        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let state = WorldState {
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
            world_data: Arc::clone(&world_data),
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        let mut state = runtime.state.lock().unwrap();
        let (_, view) = {
            let st = store.lock().unwrap();
            let ch_now = st.character_by_id(ch.id).unwrap();
            build_user_info_and_view_with_stats(&ch_now, &world_data, 0, true)
        };
        let mut sess = ConnSession::new([0u8; 8]);
        sess.phase = ConnPhase::InWorld;
        sess.username = Some("headless_1".to_string());
        sess.selected_char_id = Some(ch.id);
        sess.actor = Some(view);
        state.char_to_conn.insert(ch.id, 1);
        state.sessions.insert(1, sess);

        let list_511 = multisell::fetch_list(511).expect("list 511");
        assert_eq!(list_511.entries.len(), 14);
        let mut out = Vec::new();
        send_multisell_list_def(&runtime, &mut state, 1, ch.id, 999, &list_511, None, &mut out);
        let ms_frame = out
            .iter()
            .find_map(|c| match c {
                OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0xd0 => Some(f.as_slice()),
                _ => None,
            })
            .expect("0xd0 MultiSellList");
        let mut r = PacketReader::new(&ms_frame[2..]);
        assert_eq!(r.opcode(), Some(0xd0));
        assert_eq!(r.read_d().unwrap(), 511);
        let _page = r.read_d().unwrap();
        let _finished = r.read_d().unwrap();
        let _page_size = r.read_d().unwrap();
        assert_eq!(r.read_d().unwrap(), 14);
        let mut saw_entry_10 = false;
        for _ in 0..14 {
            let eid = r.read_d().unwrap();
            assert_eq!(r.read_c().unwrap(), 1);
            let pcount = r.read_h().unwrap();
            let icount = r.read_h().unwrap();
            let mut prods = Vec::new();
            for _ in 0..pcount {
                let pid = r.read_h().unwrap() as u16;
                let _body = r.read_d().unwrap();
                let _c2 = r.read_h().unwrap();
                let amt = r.read_d().unwrap();
                let ench = r.read_h().unwrap();
                prods.push((pid, amt, ench));
            }
            for _ in 0..icount {
                let _iid = r.read_h().unwrap();
                let _c2 = r.read_h().unwrap();
                let _amt = r.read_d().unwrap();
                let _ench = r.read_h().unwrap();
            }
            if eid == 1_100_000 {
                saw_entry_10 = true;
                assert_eq!(prods, vec![(1894, 1, 0), (57, 210, 0)]);
            }
        }
        assert!(saw_entry_10, "expected entry 10 (1_100_000) in list 511 wire frame");

        // Seed 18 Bills of Iason (4407) and 100 Adena (57) -> exchange 2x entry 10.
        {
            let mut st = store.lock().unwrap();
            st.add_item(
                ch.id,
                AddItemSpec {
                    self_id: 4407,
                    name: "Bill of Iason Heine".to_string(),
                    amount: 18,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            st.add_item(
                ch.id,
                AddItemSpec {
                    self_id: 57,
                    name: "Adena".to_string(),
                    amount: 100,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        }
        let recipe_10 = &list_511.entries[10];
        out.clear();
        runtime.execute_multisell_choose_entry(
            &mut state, 1, ch.id, recipe_10, 2, true, None, f64::MAX, false, None, &mut out,
        );
        {
            let st = store.lock().unwrap();
            let after = st.character_by_id(ch.id).unwrap();
            assert_eq!(after.items.iter().filter(|i| i.self_id == 4407).map(|i| i.amount).sum::<i64>(), 6);
            assert_eq!(after.items.iter().filter(|i| i.self_id == 1894).map(|i| i.amount).sum::<i64>(), 2);
            assert_eq!(after.items.iter().filter(|i| i.self_id == 57).map(|i| i.amount).sum::<i64>(), 520);
        }

        // Fill remaining inventory slots (human slot limit = 80; currently 3 stack rows: 4407, 1894, 57)
        // with 77 unstackable items so adding a brand-new product (1888) rejects atomically.
        {
            let mut st = store.lock().unwrap();
            for _ in 0..77 {
                st.add_item(
                    ch.id,
                    AddItemSpec {
                        self_id: 156,
                        name: "Hand Axe".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap();
            }
        }
        let recipe_11 = &list_511.entries[11];
        out.clear();
        // Add 2 more Bills (6 -> 8 total) to test full-slot guards cleanly.
        {
            let mut st = store.lock().unwrap();
            st.add_item(
                ch.id,
                AddItemSpec {
                    self_id: 4407,
                    name: "Bill of Iason Heine".to_string(),
                    amount: 2,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        }
        // 80/80 slots used; consuming 7 of 8 Bills keeps the 4407 stack alive (0 freed slots),
        // so adding new stackable 1888 must fail atomically without touching 4407 or 57.
        runtime.execute_multisell_choose_entry(
            &mut state, 1, ch.id, recipe_11, 1, true, None, f64::MAX, false, None, &mut out,
        );
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)));
        {
            let st = store.lock().unwrap();
            let after = st.character_by_id(ch.id).unwrap();
            assert_eq!(after.items.iter().filter(|i| i.self_id == 4407).map(|i| i.amount).sum::<i64>(), 8);
            assert_eq!(after.items.iter().filter(|i| i.self_id == 1888).map(|i| i.amount).sum::<i64>(), 0);
            assert_eq!(after.items.iter().filter(|i| i.self_id == 57).map(|i| i.amount).sum::<i64>(), 520);
        }
        // Consuming the entire 4407 stack frees 1 slot while bonus Adena merges into existing 57,
        // so even a 2-new-product exchange (1888 + 1887) rejects while 1888 + existing 57 succeeds.
        let two_new_products = multisell::MultiSellEntry {
            result: multisell::MultiSellItem { self_id: 1888, amount: 1 },
            extra_results: vec![multisell::MultiSellItem { self_id: 1887, amount: 1 }],
            required: vec![multisell::MultiSellItem { self_id: 4407, amount: 8 }],
        };
        out.clear();
        runtime.execute_multisell_choose_entry(
            &mut state, 1, ch.id, &two_new_products, 1, true, None, f64::MAX, false, None, &mut out,
        );
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)));
        {
            let st = store.lock().unwrap();
            let after = st.character_by_id(ch.id).unwrap();
            assert_eq!(after.items.iter().filter(|i| i.self_id == 4407).map(|i| i.amount).sum::<i64>(), 8);
            assert_eq!(after.items.iter().filter(|i| i.self_id == 1888).map(|i| i.amount).sum::<i64>(), 0);
            assert_eq!(after.items.iter().filter(|i| i.self_id == 1887).map(|i| i.amount).sum::<i64>(), 0);
        }
        // Entry 10 (amount 1: consumes 6 of 8 Bills, merges into existing 1894 and 57 -> 0 added slots) succeeds.
        out.clear();
        runtime.execute_multisell_choose_entry(
            &mut state, 1, ch.id, recipe_10, 1, true, None, f64::MAX, false, None, &mut out,
        );
        {
            let st = store.lock().unwrap();
            let after = st.character_by_id(ch.id).unwrap();
            assert_eq!(after.items.iter().filter(|i| i.self_id == 4407).map(|i| i.amount).sum::<i64>(), 2);
            assert_eq!(after.items.iter().filter(|i| i.self_id == 1894).map(|i| i.amount).sum::<i64>(), 3);
            assert_eq!(after.items.iter().filter(|i| i.self_id == 57).map(|i| i.amount).sum::<i64>(), 730);
        }
        // Weight-limit rejection and duplicate stackable product aggregation.
        {
            let mut st = store.lock().unwrap();
            st.add_item(
                ch.id,
                AddItemSpec {
                    self_id: 4407,
                    name: "Bill of Iason Heine".to_string(),
                    amount: 10,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        }
        let dup_stack = multisell::MultiSellEntry {
            result: multisell::MultiSellItem { self_id: 1894, amount: 1 },
            extra_results: vec![
                multisell::MultiSellItem { self_id: 57, amount: 50 },
                multisell::MultiSellItem { self_id: 57, amount: 25 },
            ],
            required: vec![multisell::MultiSellItem { self_id: 4407, amount: 6 }],
        };
        out.clear();
        runtime.execute_multisell_choose_entry(
            &mut state, 1, ch.id, &dup_stack, 1, true, None, 1.0, false, None, &mut out,
        );
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)));
        {
            let st = store.lock().unwrap();
            let after = st.character_by_id(ch.id).unwrap();
            assert_eq!(after.items.iter().filter(|i| i.self_id == 4407).map(|i| i.amount).sum::<i64>(), 12);
            assert_eq!(after.items.iter().filter(|i| i.self_id == 1894).map(|i| i.amount).sum::<i64>(), 3);
            assert_eq!(after.items.iter().filter(|i| i.self_id == 57).map(|i| i.amount).sum::<i64>(), 730);
        }
        out.clear();
        runtime.execute_multisell_choose_entry(
            &mut state, 1, ch.id, &dup_stack, 1, true, None, f64::MAX, false, None, &mut out,
        );
        {
            let st = store.lock().unwrap();
            let after = st.character_by_id(ch.id).unwrap();
            assert_eq!(after.items.iter().filter(|i| i.self_id == 4407).map(|i| i.amount).sum::<i64>(), 6);
            assert_eq!(after.items.iter().filter(|i| i.self_id == 1894).map(|i| i.amount).sum::<i64>(), 4);
            assert_eq!(after.items.iter().filter(|i| i.self_id == 57).map(|i| i.amount).sum::<i64>(), 805);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
