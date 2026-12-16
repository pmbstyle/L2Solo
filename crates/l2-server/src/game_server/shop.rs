//! NPC Shop handlers: `buy-shop`, `sell-shop`, `Purchase` (0x1f), and `Sell` (0x1e).

use std::collections::{HashMap, HashSet};

use l2_c4_protocol::economy_responses::{
    encode_purchase_list, encode_sell_list, PURCHASE_LIST_F64_STRIDE, SELL_LIST_F64_STRIDE,
};
use l2_c4_protocol::game_requests::PurchaseRequest;
use l2_c4_protocol::game_responses::{encode_action_failed, encode_speak};
use l2_c4_rules_core::npc_buy_price;
use l2_items_core::npc_shop_buy_lists;
use l2_items_core::paperdoll::is_castle_regalia;
use l2_world_data::ADENA_ITEM_ID;

use crate::data_loader::{ItemWireMeta, LoadedWorldData};
use crate::persistence::{AddItemSpec, ItemRecord, SellLineSpec};

use super::items::refresh_actor_equipment_and_stats;
use super::npc_dialog::ActiveNpcTalk;
use super::*;

const MERCHANT_INTERACTION_RADIUS: f64 = 300.0;
const MAX_INVENTORY_CAPACITY: usize = 250;
const BEGINNER_SOULSHOT_ID: u32 = 5789;
const BEGINNER_SPIRITSHOT_ID: u32 = 5790;

#[derive(Clone, Debug)]
pub(super) struct ActiveNpcShop {
    pub list_id: u32,
    pub npc_self_id: u32,
    pub npc_object_id: u32,
    pub prices: HashMap<u32, i64>,
    pub is_admin: bool,
}

#[derive(Clone, Debug)]
pub(super) struct ActiveNpcSellShop {
    pub npc_self_id: u32,
    pub npc_object_id: u32,
    pub items: HashMap<i64, (u32, i64)>,
}

/// Mirrors `NpcShopPriceScale.price(basePrice, rate)` (x1 at every preset).
#[inline]
fn scale_npc_price(base_price: f64) -> i64 {
    if !base_price.is_finite() || base_price <= 0.0 {
        return 0;
    }
    base_price.round().max(1.0).min(f64::from(i32::MAX)) as i64
}

#[inline]
pub(super) fn wire_body_part(wire: &ItemWireMeta) -> f64 {
    if (wire.class1 == 0 || wire.class1 == 1) && wire.slot < 31 {
        f64::from(1u32 << wire.slot)
    } else {
        0.0
    }
}

#[inline]
fn is_merchant_npc_self_id(self_id: u32) -> bool {
    !npc_shop_buy_lists::fetch_for_npc(self_id as i32).is_empty()
}

pub(super) fn total_adena_of(items: &[ItemRecord]) -> (i64, bool) {
    let mut sum: i64 = 0;
    let mut has_row = false;
    for it in items {
        if it.self_id == ADENA_ITEM_ID && !it.equipped && it.amount > 0 {
            has_row = true;
            sum = sum.saturating_add(it.amount);
        }
    }
    (sum, has_row)
}

/// Mirrors `NpcSellRules.canSell(item)` + `NpcSellRules.npcBuyPrice`.
pub(super) fn can_sell_item(world_data: &LoadedWorldData, item: &ItemRecord) -> bool {
    if item.amount <= 0 || item.equipped || item.self_id == ADENA_ITEM_ID {
        return false;
    }
    if item.self_id == BEGINNER_SOULSHOT_ID || item.self_id == BEGINNER_SPIRITSHOT_ID {
        return false;
    }
    if is_castle_regalia(item.self_id) || item.class2 == 3 {
        return false;
    }
    let is_quest = world_data
        .static_world
        .get_item_meta(item.self_id)
        .is_some_and(|m| m.kind == "Other.Quest");
    !is_quest
}

fn sell_unit_price(world_data: &LoadedWorldData, self_id: u32) -> i64 {
    let base = world_data
        .item_wire
        .get(&self_id)
        .map(|w| w.price)
        .unwrap_or(0.0);
    if !base.is_finite() || base <= 0.0 {
        return 0;
    }
    npc_buy_price(base.round() as i64)
}

fn is_nearby_npc_talk(
    state: &WorldState,
    conn_id: u64,
    expected_self_id: u32,
    expected_obj_id: u32,
    require_merchant: bool,
) -> bool {
    let Some((player_id, active_talk)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        Some((actor.char_id as u32, s.active_npc_talk.as_ref()?))
    }) else {
        return false;
    };
    if active_talk.self_id != expected_self_id || active_talk.object_id != expected_obj_id {
        return false;
    }
    if require_merchant && !is_merchant_npc_self_id(expected_self_id) {
        return false;
    }
    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return false;
    };
    if (psnap.flags & FLAG_ALIVE) == 0 {
        return false;
    }
    let Some(npc) = state.npc_world.npcs.get(&expected_obj_id) else {
        return false;
    };
    if npc.dead || npc.template.self_id != expected_self_id {
        return false;
    }
    let Some(nsnap) = state.hot_world.get_entity(expected_obj_id) else {
        return false;
    };
    let dx = f64::from(psnap.x) - f64::from(nsnap.x);
    let dy = f64::from(psnap.y) - f64::from(nsnap.y);
    let dz = (f64::from(psnap.z) - f64::from(nsnap.z)).abs();
    (dx * dx + dy * dy) <= (MERCHANT_INTERACTION_RADIUS * MERCHANT_INTERACTION_RADIUS)
        && dz <= MERCHANT_INTERACTION_RADIUS
}

fn build_sell_rows_and_map(
    world_data: &LoadedWorldData,
    items: &[ItemRecord],
    login_max_item_id: i64,
) -> (Vec<f64>, HashMap<i64, (u32, i64)>) {
    let mut sellable: Vec<&ItemRecord> = items
        .iter()
        .filter(|it| can_sell_item(world_data, it))
        .collect();
    sellable.sort_by_key(|it| {
        if it.id <= login_max_item_id {
            (0u8, it.self_id, it.id)
        } else {
            (1u8, 0u32, it.id)
        }
    });

    let mut rows = Vec::new();
    let mut map = HashMap::new();
    for it in sellable {
        let price = sell_unit_price(world_data, it.self_id);
        map.insert(it.id, (it.self_id, price));
        rows.reserve(SELL_LIST_F64_STRIDE);
        rows.push(f64::from(it.class1));
        rows.push(it.id as f64);
        rows.push(f64::from(it.self_id));
        rows.push(it.amount as f64);
        rows.push(f64::from(it.class2));
        rows.push(item_body_part(it));
        rows.push(price as f64);
    }
    (rows, map)
}

/// Handles `bypass -h buy-shop <npc|fallback>` (`BuyShop.js`).
pub(super) fn handle_bypass_buy_shop(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, active_talk)) = state.sessions.get_mut(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        s.active_npc_shop = None;
        s.active_npc_sell_shop = None;
        Some((actor.char_id, s.active_npc_talk.clone()))
    }) else {
        return;
    };

    let key = parts.get(1).copied().unwrap_or("");
    let mut entries = if key == "npc" {
        active_talk
            .as_ref()
            .map(|t| npc_shop_buy_lists::fetch_for_npc(t.self_id as i32))
            .unwrap_or_default()
    } else {
        npc_shop_buy_lists::fetch_fallback(key)
    };
    if entries.is_empty() {
        entries = npc_shop_buy_lists::fetch_fallback("grocer");
    }

    let adena = {
        let Ok(st) = runtime.store.lock() else {
            return;
        };
        let Some(ch) = st.character_by_id(char_id) else {
            return;
        };
        total_adena_of(&ch.items).0
    };

    let Some(session) = state.sessions.get_mut(&conn_id) else {
        return;
    };

    let mut prices = HashMap::with_capacity(entries.len());
    let mut rows = Vec::with_capacity(entries.len() * PURCHASE_LIST_F64_STRIDE);
    for entry in entries {
        let Ok(self_id) = u32::try_from(entry.self_id) else {
            continue;
        };
        let Some(wire) = runtime.world_data.item_wire.get(&self_id) else {
            continue;
        };
        let price = scale_npc_price(entry.base_price.unwrap_or(wire.price));
        prices.insert(self_id, price);

        let temp_id = session.next_shop_item_id;
        session.next_shop_item_id = session.next_shop_item_id.saturating_add(1);
        rows.push(f64::from(wire.class1));
        rows.push(f64::from(temp_id));
        rows.push(f64::from(wire.self_id));
        rows.push(0.0);
        rows.push(f64::from(wire.class2));
        rows.push(wire_body_part(wire));
        rows.push(0.0);
        rows.push(price as f64);
    }

    let list_id = (session.next_purchase_list_id % 0x7fff_ffff) + 1;
    session.next_purchase_list_id = list_id;
    let talk_ref: ActiveNpcTalk = active_talk.unwrap_or(ActiveNpcTalk {
        self_id: 0,
        object_id: 0,
        name: String::new(),
        title: String::new(),
    });
    session.active_npc_shop = Some(ActiveNpcShop {
        list_id,
        npc_self_id: talk_ref.self_id,
        npc_object_id: talk_ref.object_id,
        prices,
        is_admin: false,
    });

    let list_pkt = encode_purchase_list(adena as f64, f64::from(list_id), &rows);
    let fail_pkt = encode_action_failed();
    queue_send(&mut state.sessions, conn_id, &list_pkt, outbound);
    queue_send(&mut state.sessions, conn_id, &fail_pkt, outbound);
}

/// Handles `bypass -h sell-shop` (`SellShop.js`).
pub(super) fn handle_bypass_sell_shop(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    _parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, active_talk, login_max_item_id)) = state.sessions.get_mut(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        s.active_npc_shop = None;
        s.active_npc_sell_shop = None;
        Some((actor.char_id, s.active_npc_talk.clone(), s.login_max_item_id))
    }) else {
        return;
    };

    let (adena, items) = {
        let Ok(st) = runtime.store.lock() else {
            return;
        };
        let Some(ch) = st.character_by_id(char_id) else {
            return;
        };
        (total_adena_of(&ch.items).0, ch.items)
    };

    let (rows, item_map) = build_sell_rows_and_map(&runtime.world_data, &items, login_max_item_id);
    let talk_ref = active_talk.unwrap_or(ActiveNpcTalk {
        self_id: 0,
        object_id: 0,
        name: String::new(),
        title: String::new(),
    });
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.active_npc_sell_shop = Some(ActiveNpcSellShop {
            npc_self_id: talk_ref.self_id,
            npc_object_id: talk_ref.object_id,
            items: item_map,
        });
    }

    let sell_pkt = encode_sell_list(adena as f64, &rows);
    let fail_pkt = encode_action_failed();
    queue_send(&mut state.sessions, conn_id, &sell_pkt, outbound);
    queue_send(&mut state.sessions, conn_id, &fail_pkt, outbound);
}

impl GameRuntime {
    /// Handles `Purchase` (opcode `0x1f`, `Purchase.js` + `PurchaseItems.js`).
    pub(super) fn on_purchase(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        req_opt: Option<PurchaseRequest>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, actor_name, expand_inv_level, max_load, shop)) =
            state.sessions.get(&conn_id).and_then(|s| {
                if s.phase != ConnPhase::InWorld {
                    return None;
                }
                let actor = s.actor.as_ref()?;
                let expand_inv = s
                    .known_skills
                    .get(&1372)
                    .map_or(0, |&(lv, _)| lv);
                Some((
                    actor.char_id,
                    actor.name.clone(),
                    expand_inv,
                    actor.max_load,
                    s.active_npc_shop.clone(),
                ))
            })
        else {
            return;
        };

        let Some(req) = req_opt else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let Some(shop) = shop else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        if req.list_id <= 0 || (req.list_id as u32) != shop.list_id {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if !shop.is_admin
            && !is_nearby_npc_talk(state, conn_id, shop.npc_self_id, shop.npc_object_id, true)
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if req.items_flat.is_empty() || req.items_flat.len() % 2 != 0 {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let mut basket: Vec<(u32, i64)> = Vec::with_capacity(req.items_flat.len() / 2);
        for pair in req.items_flat.chunks_exact(2) {
            let Ok(self_id) = u32::try_from(pair[0]) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let amount = i64::from(pair[1]);
            if self_id == 0 || amount < 1 {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            if !shop.prices.contains_key(&self_id) {
                if let Some(s) = state.sessions.get_mut(&conn_id) {
                    s.active_npc_shop = None;
                }
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            basket.push((self_id, amount));
        }

        enum RejectKind {
            ActionFailed,
            NoAdena,
            InsufficientAdena { required: i64, available: i64 },
        }

        let outcome: Result<(), RejectKind> = {
            let Ok(mut st) = self.store.lock() else {
                return;
            };
            let Some(ch) = st.character_by_id(char_id) else {
                return;
            };

            let (total_adena, has_adena_row) = total_adena_of(&ch.items);
            let slot_limit = inventory_limit(ch.race, expand_inv_level).max(0) as usize;

            let mut stack_totals: HashMap<u32, i64> = HashMap::new();
            let mut slots: usize = 0;
            let mut current_load = 0.0f64;
            for item in &ch.items {
                if item.amount <= 0 {
                    continue;
                }
                let wire = self.world_data.item_wire.get(&item.self_id);
                let stackable = wire.is_some_and(|w| w.stackable);
                if let Some(w) = wire {
                    if w.mass.is_finite() && w.mass > 0.0 {
                        current_load += (item.amount as f64) * w.mass;
                    }
                }
                if stackable {
                    let prev = stack_totals.get(&item.self_id).copied().unwrap_or(0);
                    if prev == 0 {
                        slots += 1;
                    }
                    stack_totals.insert(item.self_id, prev.saturating_add(item.amount));
                } else {
                    slots = slots.saturating_add(item.amount as usize);
                }
            }

            let mut added_mass = 0.0f64;
            let mut total_cost: i64 = 0;
            let mut add_specs = Vec::with_capacity(basket.len());

            for &(self_id, amount) in &basket {
                let Some(wire) = self.world_data.item_wire.get(&self_id) else {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                };
                let Some(&unit_price) = shop.prices.get(&self_id) else {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                };
                let min_price = if shop.is_admin { 0 } else { 1 };
                if unit_price < min_price || unit_price > i64::from(i32::MAX) {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
                let Some(line_cost) = unit_price
                    .checked_mul(amount)
                    .filter(|&v| v <= i64::from(i32::MAX))
                else {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                };
                let Some(next_cost) = total_cost
                    .checked_add(line_cost)
                    .filter(|&v| v <= i64::from(i32::MAX))
                else {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                };
                total_cost = next_cost;

                if wire.stackable {
                    let prev = stack_totals.get(&self_id).copied().unwrap_or(0);
                    let Some(next_amt) = prev
                        .checked_add(amount)
                        .filter(|&v| v <= i64::from(i32::MAX))
                    else {
                        let fail = encode_action_failed();
                        queue_send(&mut state.sessions, conn_id, &fail, outbound);
                        return;
                    };
                    if prev == 0 {
                        slots = slots.saturating_add(1);
                    }
                    stack_totals.insert(self_id, next_amt);
                } else {
                    slots = slots.saturating_add(amount as usize);
                }
                if slots > slot_limit {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
                if wire.mass.is_finite() && wire.mass > 0.0 {
                    added_mass += wire.mass * (amount as f64);
                }
                add_specs.push(AddItemSpec {
                    self_id,
                    name: wire.name.clone(),
                    amount,
                    enchant: 0,
                    slot: wire.slot as i32,
                    stackable: wire.stackable,
                });
            }

            if added_mass > 0.0 && max_load > 0.0 && current_load + added_mass > max_load {
                Err(RejectKind::ActionFailed)
            } else if !shop.is_admin && total_cost <= 0 {
                Err(RejectKind::ActionFailed)
            } else if !shop.is_admin && !has_adena_row {
                Err(RejectKind::NoAdena)
            } else if !shop.is_admin && total_adena < total_cost {
                Err(RejectKind::InsufficientAdena {
                    required: total_cost,
                    available: total_adena,
                })
            } else {
                match st.purchase_from_npc(char_id, total_cost, &add_specs) {
                    Ok(_) => Ok(()),
                    Err(_) => Err(RejectKind::ActionFailed),
                }
            }
        };

        match outcome {
            Ok(()) => {
                refresh_actor_equipment_and_stats(
                    &self.world_data,
                    &self.store,
                    state,
                    conn_id,
                    true,
                    false,
                    true,
                    outbound,
                );
            }
            Err(RejectKind::NoAdena) => {
                let pkt = encode_speak(
                    char_id as i32,
                    CHAT_ALL,
                    &actor_name,
                    "You do not have any Adena.",
                );
                queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            }
            Err(RejectKind::InsufficientAdena {
                required,
                available,
            }) => {
                let msg = format!(
                    "You do not have enough Adena. Required: {required}, available: {available}"
                );
                let pkt = encode_speak(char_id as i32, CHAT_ALL, &actor_name, &msg);
                queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            }
            Err(RejectKind::ActionFailed) => {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
        }
    }

    /// Handles `Sell` (opcode `0x1e`, `Sell.js` -> `sellToNpcShop`).
    pub(super) fn on_sell(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        items_flat_opt: Option<Vec<i32>>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, shop)) = state.sessions.get(&conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = s.actor.as_ref()?;
            Some((actor.char_id, s.active_npc_sell_shop.clone()))
        }) else {
            return;
        };

        let Some(shop) = shop else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        if !is_nearby_npc_talk(state, conn_id, shop.npc_self_id, shop.npc_object_id, true) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let Some(items_flat) = items_flat_opt else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let line_count = items_flat.len() / 3;
        if line_count == 0
            || items_flat.len() % 3 != 0
            || line_count > MAX_INVENTORY_CAPACITY
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let sold_ok: Option<(i64, Vec<ItemRecord>)> = {
            let Ok(mut st) = self.store.lock() else {
                return;
            };
            let Some(ch) = st.character_by_id(char_id) else {
                return;
            };

            let mut seen = HashSet::with_capacity(line_count);
            let mut sell_lines = Vec::with_capacity(line_count);
            for triple in items_flat.chunks_exact(3) {
                let object_id = i64::from(triple[0]);
                let Ok(self_id) = u32::try_from(triple[1]) else {
                    break;
                };
                let amount = i64::from(triple[2]);
                if object_id < 1 || !seen.insert(object_id) || amount < 1 {
                    break;
                }
                let Some(item) = ch.items.iter().find(|it| it.id == object_id) else {
                    break;
                };
                let Some(&(offered_self_id, unit_price)) = shop.items.get(&object_id) else {
                    break;
                };
                if !can_sell_item(&self.world_data, item)
                    || item.self_id != self_id
                    || offered_self_id != self_id
                    || amount > item.amount
                    || unit_price < 0
                {
                    break;
                }
                sell_lines.push(SellLineSpec {
                    object_id,
                    self_id,
                    amount,
                    expected_amount: item.amount,
                    unit_price,
                });
            }

            if sell_lines.len() != line_count {
                None
            } else if let Ok(new_adena) = st.sell_to_npc(char_id, &sell_lines) {
                st.character_by_id(char_id)
                    .map(|updated| (new_adena, updated.items))
            } else {
                None
            }
        };

        let Some((new_adena, updated_items)) = sold_ok else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        if !is_nearby_npc_talk(state, conn_id, shop.npc_self_id, shop.npc_object_id, true) {
            return;
        }

        let login_max_item_id = state
            .sessions
            .get(&conn_id)
            .map_or(0, |s| s.login_max_item_id);
        let (rows, new_map) =
            build_sell_rows_and_map(&self.world_data, &updated_items, login_max_item_id);
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            if let Some(s) = session.active_npc_sell_shop.as_mut() {
                s.items = new_map;
            }
        }

        refresh_actor_equipment_and_stats(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            true,
            false,
            true,
            outbound,
        );
        let sell_pkt = encode_sell_list(new_adena as f64, &rows);
        queue_send(&mut state.sessions, conn_id, &sell_pkt, outbound);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use l2_c4_protocol::PacketReader;

    static SHOP_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    struct LocalTempDir {
        path: PathBuf,
    }

    impl LocalTempDir {
        fn new(tag: &str) -> Self {
            let seq = SHOP_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "l2_shop_test_{tag}_{}_{}",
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

    fn setup_lector_shop_runtime() -> (LocalTempDir, GameRuntime, u64, i64, u32) {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let temp = LocalTempDir::new("shop");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "test").unwrap();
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
            state: Mutex::new(state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
        };

        let mut st_lock = runtime.state.lock().unwrap();
        let lector_tmpl = Arc::clone(runtime.world_data.npc_templates.get(&7001).expect("Lector"));
        let lector_id = st_lock.npc_world.allocate_id();
        let lx = -86385;
        let ly = 243267;
        let lz = -3717;
        let _ = st_lock.hot_world.upsert_entity(EntitySpec {
            entity_id: lector_id,
            flags: l2_hot_world_core::FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: lector_tmpl.max_hp as f32,
            max_hp: lector_tmpl.max_hp as f32,
            mp: lector_tmpl.max_mp as f32,
            max_mp: lector_tmpl.max_mp as f32,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: lx as f32,
            y: ly as f32,
            z: lz as f32,
            move_speed: 80.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        st_lock.npc_world.npcs.insert(
            lector_id,
            NpcInstance {
                id: lector_id,
                template: lector_tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
            show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
            },
        );

        let char_id = {
            let mut db = runtime.store.lock().unwrap();
            let ch = db
                .create_character(NewCharacterSpec {
                    username: "headless_1".to_string(),
                    name: "ShopHero".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 5,
                    hp: 80.0,
                    max_hp: 80.0,
                    mp: 30.0,
                    max_mp: 30.0,
                    cp: 32.0,
                    max_cp: 32.0,
                    loc_x: lx + 25,
                    loc_y: ly,
                    loc_z: lz,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap();
            db.add_item(
                ch.id,
                AddItemSpec {
                    self_id: 57,
                    name: "Adena".to_string(),
                    amount: 5000,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            // Restricted beginner shot (5789) must never appear in SellList.
            db.add_item(
                ch.id,
                AddItemSpec {
                    self_id: 5789,
                    name: "Soulshot: No Grade for Beginners".to_string(),
                    amount: 100,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            ch.id
        };

        let (_, view) = {
            let db = runtime.store.lock().unwrap();
            let ch = db.character_by_id(char_id).unwrap();
            build_user_info_and_view(&ch, &runtime.world_data, 0)
        };
        let _ = st_lock.hot_world.upsert_entity(EntitySpec {
            entity_id: char_id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 80.0,
            max_hp: 80.0,
            mp: 30.0,
            max_mp: 30.0,
            cp: 32.0,
            max_cp: 32.0,
            hp_regen: 2.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: (lx + 25) as f32,
            y: ly as f32,
            z: lz as f32,
            move_speed: 115.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        let conn_id = 1u64;
        let mut sess = ConnSession::new([0u8; 8]);
        sess.phase = ConnPhase::InWorld;
        sess.username = Some("headless_1".to_string());
        sess.selected_char_id = Some(char_id);
        sess.known_npcs.insert(lector_id);
        sess.actor = Some(view);
        sess.active_npc_talk = Some(ActiveNpcTalk {
            self_id: 7001,
            object_id: lector_id,
            name: "Lector".to_string(),
            title: "Weapons Trader".to_string(),
        });
        st_lock.sessions.insert(conn_id, sess);
        st_lock.char_to_conn.insert(char_id, conn_id);
        drop(st_lock);
        (temp, runtime, conn_id, char_id, lector_id)
    }

    fn packets_from(outbound: &[OutboundCmd]) -> Vec<Vec<u8>> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => unframe_body(frame).ok().map(|b| b.to_vec()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn buy_and_sell_shop_roundtrip_persists_and_enforces_guards() {
        let (_temp, runtime, conn_id, char_id, _lector_id) = setup_lector_shop_runtime();
        let mut state = runtime.state.lock().unwrap();

        // 1. Open BuyShop -> PurchaseList (0x11) + ActionFailed (0x25)
        let mut out_buy_open = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "buy-shop npc", &mut out_buy_open);
        let pkts = packets_from(&out_buy_open);
        assert_eq!(pkts.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x11, 0x25]);

        let mut pr = PacketReader::new(&pkts[0]);
        assert_eq!(pr.read_d().unwrap(), 5000);
        let list_id = pr.read_d().unwrap();
        let item_count = pr.read_h().unwrap();
        assert_eq!(item_count, 29);

        // 2. Negative guard: wrong listId -> ActionFailed
        let mut out_bad = Vec::new();
        runtime.on_purchase(
            &mut state,
            conn_id,
            Some(PurchaseRequest {
                list_id: 999_999,
                items_flat: vec![1, 1],
            }),
            &mut out_bad,
        );
        assert_eq!(packets_from(&out_bad).iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x25]);

        // 3. Negative guard: insufficient Adena (item 2 costs 156400 > 5000) -> Speak (0x4a)
        let mut out_poor = Vec::new();
        runtime.on_purchase(
            &mut state,
            conn_id,
            Some(PurchaseRequest {
                list_id,
                items_flat: vec![2, 1],
            }),
            &mut out_poor,
        );
        assert_eq!(packets_from(&out_poor).iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x4a]);

        // 4. Positive buy: Short Sword (1) costs 883 -> UserInfo (0x04) + ItemsList (0x1b)
        let mut out_buy = Vec::new();
        runtime.on_purchase(
            &mut state,
            conn_id,
            Some(PurchaseRequest {
                list_id,
                items_flat: vec![1, 1],
            }),
            &mut out_buy,
        );
        assert_eq!(
            packets_from(&out_buy).iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x04, 0x1b]
        );
        let sword_obj_id = {
            let db = runtime.store.lock().unwrap();
            let ch = db.character_by_id(char_id).unwrap();
            assert_eq!(total_adena_of(&ch.items).0, 5000 - 883);
            ch.items.iter().find(|it| it.self_id == 1).unwrap().id
        };

        // 5. Open SellShop -> SellList (0x10) + ActionFailed (0x25); only Short Sword (not 5789 or 57)
        let mut out_sell_open = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "sell-shop", &mut out_sell_open);
        let spkts = packets_from(&out_sell_open);
        assert_eq!(
            spkts.iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x10, 0x25]
        );
        let mut sr = PacketReader::new(&spkts[0]);
        assert_eq!(sr.read_d().unwrap(), 5000 - 883);
        let _ = sr.read_d().unwrap();
        assert_eq!(sr.read_h().unwrap(), 1);

        // 6. Sell Short Sword -> UserInfo (0x04) + ItemsList (0x1b) + SellList (0x10)
        let mut out_sell = Vec::new();
        runtime.on_sell(
            &mut state,
            conn_id,
            Some(vec![sword_obj_id as i32, 1, 1]),
            &mut out_sell,
        );
        assert_eq!(
            packets_from(&out_sell).iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x04, 0x1b, 0x10]
        );
        {
            let db = runtime.store.lock().unwrap();
            let ch = db.character_by_id(char_id).unwrap();
            // Short Sword base price = 768 -> npc_buy_price = 384.
            assert_eq!(total_adena_of(&ch.items).0, 5000 - 883 + 384);
            assert!(ch.items.iter().all(|it| it.self_id != 1));
        }

        // 7. Distance guard: move player > 300 units away -> Purchase rejected with ActionFailed
        let _ = state.hot_world.set_position(char_id as u32, -85000.0, 243267.0, -3717.0);
        let mut out_far = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "buy-shop npc", &mut out_far);
        let far_list_id = {
            let p = &packets_from(&out_far)[0];
            let mut r = PacketReader::new(p);
            let _ = r.read_d().unwrap();
            r.read_d().unwrap()
        };
        let mut out_far_buy = Vec::new();
        runtime.on_purchase(
            &mut state,
            conn_id,
            Some(PurchaseRequest {
                list_id: far_list_id,
                items_flat: vec![1, 1],
            }),
            &mut out_far_buy,
        );
        assert_eq!(
            packets_from(&out_far_buy).iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x25]
        );

        // 8. Missing item_wire lookup on a shop entry emits ActionFailed (0x25) instead of silent drop.
        let _ = state.hot_world.set_position(char_id as u32, -86360.0, 243267.0, -3717.0);
        let mut out_reopen = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "buy-shop npc", &mut out_reopen);
        let reopen_list_id = {
            let p = &packets_from(&out_reopen)[0];
            let mut r = PacketReader::new(p);
            let _ = r.read_d().unwrap();
            r.read_d().unwrap()
        };
        if let Some(shop) = state.sessions.get_mut(&conn_id).and_then(|s| s.active_npc_shop.as_mut()) {
            shop.prices.insert(999_999, 100);
        }
        let mut out_missing_wire = Vec::new();
        runtime.on_purchase(
            &mut state,
            conn_id,
            Some(PurchaseRequest {
                list_id: reopen_list_id,
                items_flat: vec![999_999, 1],
            }),
            &mut out_missing_wire,
        );
        assert_eq!(
            packets_from(&out_missing_wire)
                .iter()
                .map(|p| p[0])
                .collect::<Vec<_>>(),
            vec![0x25]
        );
    }
}
