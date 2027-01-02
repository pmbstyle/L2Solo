//! Player Private Store Sell flow (`PrivateStore.js`, `PrivateStoreTrade.js`,
//! `PrivateStoreManageSell`, `PrivateStoreTitle`, `PrivateStoreListSell`,
//! `PrivateStoreBuy`, `PrivateStoreQuit`).

use std::collections::{HashMap, HashSet};

use l2_c4_protocol::economy_responses::{
    encode_private_store_list_buy, encode_private_store_list_sell,
    encode_private_store_manage_list_buy, encode_private_store_manage_list_sell,
    PS_LIST_BUY_F64_STRIDE, PS_LIST_SELL_F64_STRIDE, PS_MANAGE_BUY_CAND_STRIDE,
    PS_MANAGE_BUY_ROW_STRIDE, PS_MANAGE_SELL_AVAIL_STRIDE, PS_MANAGE_SELL_CUR_STRIDE,
};
use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_change_wait_type, encode_console_text, encode_ex_storage_max_count,
    encode_private_store_buy_msg, encode_private_store_msg, ConsoleParam,
};
use l2_items_core::store_craft::{
    is_restricted_store_item_with_pet, max_private_buy_limit, store_row_count_allowed,
    MAX_STORE_TITLE_CHARS,
};
use l2_world_data::ADENA_ITEM_ID;

use crate::data_loader::LoadedWorldData;
use crate::persistence::{ItemRecord, PrivateStoreBuyLineSpec};

use super::aoi::broadcast_to_player_and_viewers;
use super::items::refresh_actor_equipment_and_stats;
use super::*;

pub(super) const PRIVATE_STORE_NONE: u8 = 0;
pub(super) const PRIVATE_STORE_SELL: u8 = l2_trade_core::conservation::PRIVATE_STORE_TYPE_SELL;
pub(super) const PRIVATE_STORE_SELL_MANAGE: u8 = 2;
pub(super) const PRIVATE_STORE_BUY: u8 = 3;
pub(super) const PRIVATE_STORE_BUY_MANAGE: u8 = 4;
pub(super) const PRIVATE_STORE_MANUFACTURE: u8 = 5;
pub(super) const PRIVATE_STORE_MANUFACTURE_MANAGE: u8 = 6;
pub(super) const PRIVATE_STORE_PACKAGE_SELL: u8 =
    l2_trade_core::conservation::PRIVATE_STORE_TYPE_PACKAGE_SELL;

const EXPAND_TRADE_SKILL_ID: i32 = 1370;
const EXPAND_WAREHOUSE_SKILL_ID: i32 = 1371;
const EXPAND_DWARVEN_CRAFT_SKILL_ID: i32 = 1368;
const EXPAND_COMMON_CRAFT_SKILL_ID: i32 = 1369;

const MAX_SELL_LIMIT: usize = 12;
const PRIVATE_STORE_INTERACT_RANGE: f64 = 150.0;
const PRIVATE_STORE_TRADE_RANGE: f64 = 300.0;

const SYSMSG_S1_S2: i32 = 614;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PrivateStoreSellItem {
    pub object_id: i64,
    pub self_id: u32,
    pub count: i64,
    pub price: i64,
    pub enchant: i16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PrivateStoreBuyItem {
    pub self_id: u32,
    pub enchant: i16,
    pub count: i64,
    pub price: i64,
}

#[derive(Clone, Debug, Default)]
pub(super) struct PlayerPrivateStore {
    pub store_type: u8,
    pub title: String,
    pub package_sale: bool,
    pub revision: u64,
    pub items: Vec<PrivateStoreSellItem>,
    pub buy_items: Vec<PrivateStoreBuyItem>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ActiveMerchantTrade {
    pub merchant_char_id: i64,
    pub revision: u64,
    pub package_sale: bool,
}

#[inline]
fn skill_level(session: &ConnSession, skill_id: i32) -> i32 {
    session
        .known_skills
        .get(&skill_id)
        .map_or(0, |&(lv, _)| lv.clamp(0, 8))
}

#[inline]
pub(super) fn sell_limit(race: i32, expand_trade_level: i32) -> i32 {
    crate::warehouse_limits::private_sell_limit(race, expand_trade_level)
}

#[inline]
pub(super) fn buy_limit(race: i32, expand_trade_level: i32) -> i32 {
    crate::warehouse_limits::private_buy_limit(race, expand_trade_level)
}

#[inline]
fn total_adena_of(items: &[ItemRecord]) -> i64 {
    items
        .iter()
        .filter(|it| it.self_id == ADENA_ITEM_ID && !it.equipped && it.amount > 0)
        .map(|it| it.amount)
        .fold(0i64, i64::saturating_add)
}

#[inline]
fn item_ref_price(world_data: &LoadedWorldData, self_id: u32) -> f64 {
    world_data
        .item_wire
        .get(&self_id)
        .map(|w| w.price)
        .filter(|p| p.is_finite() && *p >= 0.0)
        .unwrap_or(0.0)
}

pub(super) fn send_ex_storage_max_count(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let legacy_warehouse_slots = state.sim.config.player_warehouse_slots;
    let Some(pkt) = state.sessions.get(&conn_id).and_then(|s| {
        let actor = s.actor.as_ref()?;
        let caps = crate::warehouse_limits::ex_storage_max_count(
            actor.race,
            actor.expand_inventory_level,
            crate::warehouse_limits::effective_expand_trade_level(
                skill_level(s, EXPAND_TRADE_SKILL_ID),
                skill_level(s, crate::warehouse_limits::EXTRA_SALES_SLOT_SKILL_ID),
            ),
            skill_level(s, EXPAND_WAREHOUSE_SKILL_ID),
            skill_level(s, EXPAND_DWARVEN_CRAFT_SKILL_ID),
            skill_level(s, EXPAND_COMMON_CRAFT_SKILL_ID),
            legacy_warehouse_slots,
        );
        Some(encode_ex_storage_max_count(
            caps.inventory,
            caps.warehouse,
            caps.clan_warehouse,
            caps.private_sell,
            caps.private_buy,
            caps.dwarf_recipe,
            caps.common_recipe,
        ))
    }) else {
        return;
    };
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

/// Changes a player's posture: updates the actor view and the hot-world
/// `FLAG_SEATED` flag (so the C4 seated 1.5x regen and seated passives apply),
/// then broadcasts `ChangeWaitType`. Returns `true` when posture changed so
/// callers that do not already refresh stats can rebuild UserInfo/CharInfo.
pub(super) fn set_posture(
    state: &mut WorldState,
    conn_id: u64,
    seated: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((char_id, changed)) = state.sessions.get_mut(&conn_id).and_then(|s| {
        let actor = s.actor.as_mut()?;
        let changed = actor.seated != seated;
        actor.seated = seated;
        Some((actor.char_id, changed))
    }) else {
        return false;
    };
    if !changed {
        return false;
    }
    if let Some(snap) = state.hot_world.get_entity(char_id as u32) {
        let flags = if seated {
            snap.flags | FLAG_SEATED
        } else {
            snap.flags & !FLAG_SEATED
        };
        let _ = state.hot_world.set_flags(char_id as u32, flags);
    }
    let (x, y, z) = state
        .hot_world
        .get_entity(char_id as u32)
        .map(|snap| {
            (
                f64_to_i32(f64::from(snap.x)),
                f64_to_i32(f64::from(snap.y)),
                f64_to_i32(f64::from(snap.z)),
            )
        })
        .unwrap_or((0, 0, 0));
    let wait_type = if seated { 0 } else { 1 };
    let pkt = encode_change_wait_type(char_id as i32, wait_type, x, y, z);
    broadcast_to_player_and_viewers(state, conn_id, &pkt, outbound);
    true
}

fn broadcast_store_state(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    title_pkt: Option<&[u8]>,
    outbound: &mut Vec<OutboundCmd>,
) {
    refresh_actor_equipment_and_stats(
        world_data,
        store,
        state,
        conn_id,
        true,
        true,
        false,
        outbound,
    );
    if let Some(pkt) = title_pkt {
        broadcast_to_player_and_viewers(state, conn_id, pkt, outbound);
    }
}

pub(super) fn clear_viewer_windows(state: &mut WorldState, seller_char_id: i64) {
    for session in state.sessions.values_mut() {
        if session
            .active_merchant_trade
            .is_some_and(|t| t.merchant_char_id == seller_char_id)
        {
            session.active_merchant_trade = None;
        }
        if session.viewed_manufacture_crafter == Some(seller_char_id) {
            session.viewed_manufacture_crafter = None;
        }
    }
}

pub(super) fn can_manage_store(state: &WorldState, conn_id: u64) -> bool {
    let Some(session) = state.sessions.get(&conn_id) else {
        return false;
    };
    if session.phase != ConnPhase::InWorld
        || session.active_enchant_item.is_some()
        || session.active_trade.is_some()
        || session.fishing.is_some()
    {
        return false;
    }
    let Some(actor) = session.actor.as_ref() else {
        return false;
    };
    let Some(snap) = state.hot_world.get_entity(actor.char_id as u32) else {
        return false;
    };
    if (snap.flags & FLAG_ALIVE) == 0 {
        return false;
    }
    let now_ms = state.wall_clock.now_ms();
    session.combat.active_cast.is_none() && session.combat.swing_end_ms <= now_ms
}

fn sorted_backpack_items<'a>(
    items: &'a [ItemRecord],
    login_max_item_id: i64,
) -> Vec<&'a ItemRecord> {
    let mut out: Vec<&'a ItemRecord> = items.iter().filter(|it| it.amount > 0).collect();
    out.sort_by_key(|it| {
        if it.id <= login_max_item_id {
            (0u8, it.self_id, it.id)
        } else {
            (1u8, 0u32, it.id)
        }
    });
    out
}

fn send_system_text(
    sessions: &mut HashMap<u64, ConnSession>,
    conn_id: u64,
    text: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let params = [ConsoleParam::Text(text), ConsoleParam::Text("")];
    let pkt = encode_console_text(SYSMSG_S1_S2, &params);
    queue_send(sessions, conn_id, &pkt, outbound);
}

fn apply_sold_lines(
    state: &mut WorldState,
    seller_conn_id: u64,
    buy_specs: &[PrivateStoreBuyLineSpec],
) -> bool {
    let Some(session) = state.sessions.get_mut(&seller_conn_id) else {return false};
    let Some(store) = session.private_store.as_mut() else {
        return false;
    };
    for line in &mut store.items {
        if let Some(spec) = buy_specs.iter().find(|b| b.object_id == line.object_id) {
            line.count = line.count.saturating_sub(spec.amount);
        }
    }
    store.revision = next_store_revision(&mut session.private_store_revision, store.revision);
    store.items.retain(|it| it.count > 0);
    store.items.is_empty()
}

#[cfg(feature = "bots")]
pub(super) fn publish_companion_purchase(
    world: &LoadedWorldData,
    db: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    seller: u64,
    buyer: &str,
    sale: PrivateStoreBuyLineSpec,
    outbound: &mut Vec<OutboundCmd>,
) {
    let sold_out = apply_sold_lines(state, seller, &[sale]);
    refresh_actor_equipment_and_stats(world, db, state, seller, true, false, true, outbound);
    let name = &world.item_wire[&sale.self_id].name;
    let msg = format!("Sold 1x {name} to {buyer} for {} Adena.", sale.price);
    send_system_text(&mut state.sessions, seller, &msg, outbound);
    if sold_out {
        quit_sell_store(world, db, state, seller, outbound);
    }
}

fn next_store_revision(session_rev: &mut u64, current_store_rev: u64) -> u64 {
    let next = (*session_rev).max(current_store_rev).saturating_add(1).max(1);
    *session_rev = next;
    next
}

fn quit_sell_store(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(char_id) = state.sessions.get_mut(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_mut()?;
        if !l2_trade_core::conservation::is_sell_store_wire_type(actor.private_store_type)
            && actor.private_store_type != PRIVATE_STORE_SELL_MANAGE
        {
            return None;
        }
        actor.private_store_type = PRIVATE_STORE_NONE;
        s.private_store = None;
        Some(actor.char_id)
    }) else {
        return false;
    };

    set_posture(state, conn_id, false, outbound);
    broadcast_store_state(world_data, store, state, conn_id, None, outbound);
    clear_viewer_windows(state, char_id);
    true
}

impl GameRuntime {
    /// Handles `RequestPrivateStoreManageSell` (`0x73`).
    pub(super) fn on_private_store_manage_sell(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if !can_manage_store(state, conn_id) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let Some((char_id, login_max_item_id)) = state.sessions.get_mut(&conn_id).and_then(|s| {
            s.active_warehouse = None;
            s.active_enchant_item = None;
            s.active_multisell = None;
            s.manufacture_shop = None;
            let actor = s.actor.as_mut()?;
            actor.private_store_type = PRIVATE_STORE_SELL_MANAGE;
            Some((actor.char_id, s.login_max_item_id))
        }) else {
            return;
        };

        clear_viewer_windows(state, char_id);

        set_posture(state, conn_id, false, outbound);
        broadcast_store_state(&self.world_data, &self.store, state, conn_id, None, outbound);

        let (package_sale, store_items) = {
            let Some(session) = state.sessions.get_mut(&conn_id) else {
                return;
            };
            let seed_rev = session.private_store_revision;
            let st = session.private_store.get_or_insert_with(|| PlayerPrivateStore {
                store_type: PRIVATE_STORE_SELL,
                title: String::new(),
                package_sale: false,
                revision: seed_rev,
                items: Vec::new(),
                buy_items: Vec::new(),
            });
            if st.store_type != PRIVATE_STORE_SELL {
                let rev = next_store_revision(&mut session.private_store_revision, st.revision);
                *st = PlayerPrivateStore {
                    store_type: PRIVATE_STORE_SELL,
                    title: String::new(),
                    package_sale: false,
                    revision: rev,
                    items: Vec::new(),
                    buy_items: Vec::new(),
                };
            }
            (st.package_sale, st.items.clone())
        };

        send_ex_storage_max_count(state, conn_id, outbound);

        let items = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            let Some(ch) = st.character_by_id(char_id) else {
                return;
            };
            ch.items
        };

        let adena = total_adena_of(&items);
        let listed_prices: HashMap<i64, i64> = store_items
            .iter()
            .map(|r| (r.object_id, r.price))
            .collect();
        let ordered = sorted_backpack_items(&items, login_max_item_id);
        let mut available = Vec::new();
        for it in ordered {
            if it.equipped || it.self_id == ADENA_ITEM_ID {
                continue;
            }
            let ref_price = item_ref_price(&self.world_data, it.self_id);
            let price = listed_prices
                .get(&it.id)
                .copied()
                .filter(|&p| p > 0)
                .map(|p| p as f64)
                .unwrap_or(ref_price);
            available.reserve(PS_MANAGE_SELL_AVAIL_STRIDE);
            available.push(f64::from(it.class2));
            available.push(it.id as f64);
            available.push(f64::from(it.self_id));
            available.push(it.amount as f64);
            available.push(f64::from(it.enchant));
            available.push(item_body_part(it));
            available.push(price);
        }

        let mut current = Vec::new();
        for row in &store_items {
            let Some(it) = items.iter().find(|it| it.id == row.object_id && it.amount > 0) else {
                continue;
            };
            current.reserve(PS_MANAGE_SELL_CUR_STRIDE);
            current.push(f64::from(it.class2));
            current.push(it.id as f64);
            current.push(f64::from(it.self_id));
            current.push(row.count as f64);
            current.push(f64::from(it.enchant));
            current.push(item_body_part(it));
            current.push(row.price as f64);
            current.push(item_ref_price(&self.world_data, it.self_id));
        }

        let pkt = encode_private_store_manage_list_sell(
            char_id as i32,
            package_sale,
            adena as f64,
            &available,
            &current,
        );
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    /// Handles `SetPrivateStoreMsgSell` (`0x77`) and `SetPrivateStoreMsgBuy` (`0x94`).
    pub(super) fn on_private_store_title(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        store_type: u8,
        title: String,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let expected_manage = match store_type {
            PRIVATE_STORE_SELL => PRIVATE_STORE_SELL_MANAGE,
            PRIVATE_STORE_BUY => PRIVATE_STORE_BUY_MANAGE,
            _ => {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
        };
        let Some((char_id, truncated)) = state.sessions.get_mut(&conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = s.actor.as_ref()?;
            if actor.private_store_type != expected_manage {
                return None;
            }
            let seed_rev = s.private_store_revision;
            let st = s.private_store.get_or_insert_with(|| PlayerPrivateStore {
                store_type,
                title: String::new(),
                package_sale: false,
                revision: seed_rev,
                items: Vec::new(),
                buy_items: Vec::new(),
            });
            if st.store_type != store_type {
                let rev = next_store_revision(&mut s.private_store_revision, st.revision);
                *st = PlayerPrivateStore {
                    store_type,
                    title: String::new(),
                    package_sale: false,
                    revision: rev,
                    items: Vec::new(),
                    buy_items: Vec::new(),
                };
            }
            st.title = title.chars().take(MAX_STORE_TITLE_CHARS).collect();
            Some((actor.char_id, st.title.clone()))
        }) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        let pkt = if store_type == PRIVATE_STORE_BUY {
            encode_private_store_buy_msg(char_id as i32, &truncated)
        } else {
            encode_private_store_msg(char_id as i32, &truncated)
        };
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    /// Handles `SetPrivateStoreListSell` (`0x74`).
    pub(super) fn on_private_store_list_sell(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        parsed: Option<(bool, Vec<i32>)>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if !can_manage_store(state, conn_id) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let Some((char_id, race, expand_trade, store_type)) =
            state.sessions.get(&conn_id).and_then(|s| {
                let actor = s.actor.as_ref()?;
                Some((
                    actor.char_id,
                    actor.race,
                    crate::warehouse_limits::effective_expand_trade_level(
                        skill_level(s, EXPAND_TRADE_SKILL_ID),
                        skill_level(s, crate::warehouse_limits::EXTRA_SALES_SLOT_SKILL_ID),
                    ),
                    actor.private_store_type,
                ))
            })
        else {
            return;
        };
        if store_type != PRIVATE_STORE_SELL_MANAGE {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let Some((package_sale, rows_flat)) = parsed else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        if rows_flat.len() % 3 != 0 {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let count = rows_flat.len() / 3;
        let limit = sell_limit(race, expand_trade) as usize;
        if count < 1 || count > limit {
            send_ex_storage_max_count(state, conn_id, outbound);
            send_system_text(
                &mut state.sessions,
                conn_id,
                &format!("Private sell store allows 1 to {limit} item slots."),
                outbound,
            );
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let items_opt: Option<Vec<PrivateStoreSellItem>> = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            let Some(ch) = st.character_by_id(char_id) else {
                return;
            };
            let mut seen = HashSet::with_capacity(count);
            let mut list = Vec::with_capacity(count);
            for triple in rows_flat.chunks_exact(3) {
                let object_id = i64::from(triple[0]);
                let qty = i64::from(triple[1]);
                let price = i64::from(triple[2]);
                if object_id < 1 || !seen.insert(object_id) || qty < 1 || price < 0 {
                    break;
                }
                let Some(item) = ch.items.iter().find(|it| it.id == object_id) else {
                    break;
                };
                let pet_locked =
                    super::summon::is_pet_control_item_locked(state, &st, char_id, object_id);
                let kind = self
                    .world_data
                    .static_world
                    .get_item_meta(item.self_id)
                    .map(|m| m.kind.as_str());
                if is_restricted_store_item_with_pet(
                    item.self_id,
                    item.amount,
                    item.equipped,
                    i32::from(item.class2),
                    kind,
                    pet_locked,
                ) || qty > item.amount
                    || super::olympiad::is_hero_weapon_untradeable(item.self_id)
                    || super::olympiad::is_hero_circlet(item.self_id)
                {
                    break;
                }
                list.push(PrivateStoreSellItem {
                    object_id,
                    self_id: item.self_id,
                    count: qty,
                    price,
                    enchant: item.enchant.max(0),
                });
            }
            if list.len() == count {
                Some(list)
            } else {
                None
            }
        };

        let Some(store_items) = items_opt else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        let title = {
            let Some(session) = state.sessions.get_mut(&conn_id) else {
                return;
            };
            let seed_rev = session.private_store_revision;
            let st = session.private_store.get_or_insert_with(|| PlayerPrivateStore {
                store_type: PRIVATE_STORE_SELL,
                title: String::new(),
                package_sale: false,
                revision: seed_rev,
                items: Vec::new(),
                buy_items: Vec::new(),
            });
            st.store_type = PRIVATE_STORE_SELL;
            st.items = store_items;
            st.package_sale = package_sale;
            st.revision = next_store_revision(&mut session.private_store_revision, st.revision);
            if let Some(actor) = session.actor.as_mut() {
                actor.private_store_type =
                    l2_trade_core::conservation::sell_store_wire_type(package_sale);
            }
            st.title.clone()
        };

        set_posture(state, conn_id, true, outbound);
        let msg_pkt = encode_private_store_msg(char_id as i32, &title);
        broadcast_store_state(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            Some(&msg_pkt),
            outbound,
        );
    }

    /// Handles `RequestPrivateStoreQuitSell` (`0x76`).
    pub(super) fn on_private_store_quit_sell(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if !quit_sell_store(&self.world_data, &self.store, state, conn_id, outbound) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        }
    }

    /// Opens a seller's `PrivateStoreListSell` window when a customer double-clicks them (`Select.js`).
    pub(super) fn on_interact_with_private_store(
        &self,
        state: &mut WorldState,
        buyer_conn_id: u64,
        seller_conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((buyer_id, buyer_store_type, buyer_name)) =
            state.sessions.get(&buyer_conn_id).and_then(|s| {
                if s.phase != ConnPhase::InWorld {
                    return None;
                }
                let a = s.actor.as_ref()?;
                Some((a.char_id, a.private_store_type, a.name.clone()))
            })
        else {
            return;
        };
        let Some(bsnap) = state.hot_world.get_entity(buyer_id as u32) else {
            return;
        };
        if (bsnap.flags & FLAG_ALIVE) == 0 || buyer_store_type != PRIVATE_STORE_NONE {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, buyer_conn_id, &fail, outbound);
            return;
        }

        let Some((seller_id, seller_store_type, store_opt)) =
            state.sessions.get(&seller_conn_id).and_then(|s| {
                if s.phase != ConnPhase::InWorld {
                    return None;
                }
                let a = s.actor.as_ref()?;
                Some((a.char_id, a.private_store_type, s.private_store.clone()))
            })
        else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, buyer_conn_id, &fail, outbound);
            return;
        };
        let Some(ssnap) = state.hot_world.get_entity(seller_id as u32) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, buyer_conn_id, &fail, outbound);
            return;
        };

        let dx = f64::from(bsnap.x) - f64::from(ssnap.x);
        let dy = f64::from(bsnap.y) - f64::from(ssnap.y);
        if (dx * dx + dy * dy) > (PRIVATE_STORE_INTERACT_RANGE * PRIVATE_STORE_INTERACT_RANGE) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, buyer_conn_id, &fail, outbound);
            return;
        }

        if seller_store_type == PRIVATE_STORE_MANUFACTURE {
            self.on_interact_with_manufacture_shop(state, buyer_conn_id, seller_conn_id, outbound);
            return;
        }

        let Some(store) = store_opt.filter(|st| {
            (ssnap.flags & FLAG_ALIVE) != 0
                && ((l2_trade_core::conservation::is_sell_store_wire_type(seller_store_type)
                    && st.store_type == PRIVATE_STORE_SELL
                    && st.package_sale == (seller_store_type == PRIVATE_STORE_PACKAGE_SELL)
                    && !st.items.is_empty())
                    || (seller_store_type == PRIVATE_STORE_BUY
                        && st.store_type == PRIVATE_STORE_BUY
                        && !st.buy_items.is_empty()))
        }) else {
            let speak = encode_speak(
                buyer_id as i32,
                CHAT_ALL,
                &buyer_name,
                "This merchant is not trading right now.",
            );
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, buyer_conn_id, &speak, outbound);
            queue_send(&mut state.sessions, buyer_conn_id, &fail, outbound);
            return;
        };

        let mut revision = store.revision.max(1);
        if let Some(seller_session) = state.sessions.get_mut(&seller_conn_id) {
            revision = seller_session.private_store_revision.max(revision).max(1);
            seller_session.private_store_revision = revision;
            if let Some(st) = seller_session.private_store.as_mut() {
                st.revision = revision;
            }
        }
        if let Some(buyer_session) = state.sessions.get_mut(&buyer_conn_id) {
            buyer_session.active_npc_shop = None;
            buyer_session.active_npc_sell_shop = None;
            buyer_session.active_merchant_trade = Some(ActiveMerchantTrade {
                merchant_char_id: seller_id,
                revision,
                package_sale: store.package_sale,
            });
        }

        if store.store_type == PRIVATE_STORE_BUY {
            let (visitor_items, merchant_adena) = {
                let Ok(st) = self.store.lock() else {
                    return;
                };
                let Some(merchant_ch) = st.character_by_id(seller_id) else {
                    return;
                };
                let Some(visitor_ch) = st.character_by_id(buyer_id) else {
                    return;
                };
                (visitor_ch.items, total_adena_of(&merchant_ch.items))
            };
            let mut rows = Vec::with_capacity(store.buy_items.len() * PS_LIST_BUY_F64_STRIDE);
            for wanted in &store.buy_items {
                if wanted.count <= 0 {
                    continue;
                }
                let matched = visitor_items.iter().find(|it| {
                    it.self_id == wanted.self_id
                        && !it.equipped
                        && it.amount > 0
                        && it.enchant.max(0) == wanted.enchant.max(0)
                });
                let obj_id = matched.map_or(0i64, |it| it.id);
                let wire = self.world_data.item_wire.get(&wanted.self_id);
                let body_part = wire.map_or(0.0, |w| {
                    if (w.class1 == 0 || w.class1 == 1) && w.slot < 31 {
                        f64::from(1u32 << w.slot)
                    } else {
                        0.0
                    }
                });
                let class2 = wire.map_or(0.0, |w| f64::from(w.class2));
                rows.push(obj_id as f64);
                rows.push(f64::from(wanted.self_id));
                rows.push(f64::from(wanted.enchant));
                rows.push(wanted.count as f64);
                rows.push(item_ref_price(&self.world_data, wanted.self_id));
                rows.push(body_part);
                rows.push(class2);
                rows.push(wanted.price as f64);
            }
            let msg_pkt = encode_private_store_buy_msg(seller_id as i32, &store.title);
            let list_pkt =
                encode_private_store_list_buy(seller_id as f64, merchant_adena as f64, &rows);
            let fail_pkt = encode_action_failed();
            queue_send(&mut state.sessions, buyer_conn_id, &msg_pkt, outbound);
            queue_send(&mut state.sessions, buyer_conn_id, &list_pkt, outbound);
            queue_send(&mut state.sessions, buyer_conn_id, &fail_pkt, outbound);
            return;
        }

        let (seller_items, buyer_adena) = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            let Some(seller_ch) = st.character_by_id(seller_id) else {
                return;
            };
            let Some(buyer_ch) = st.character_by_id(buyer_id) else {
                return;
            };
            (seller_ch.items, total_adena_of(&buyer_ch.items))
        };

        let mut rows = Vec::with_capacity(store.items.len() * PS_LIST_SELL_F64_STRIDE);
        for line in &store.items {
            let Some(item) = seller_items
                .iter()
                .find(|it| it.id == line.object_id && !it.equipped && it.amount >= line.count)
            else {
                continue;
            };
            rows.push(f64::from(item.class2));
            rows.push(item.id as f64);
            rows.push(f64::from(item.self_id));
            rows.push(line.count as f64);
            rows.push(f64::from(item.enchant));
            rows.push(item_body_part(item));
            rows.push(line.price as f64);
            rows.push(item_ref_price(&self.world_data, item.self_id));
        }

        let msg_pkt = encode_private_store_msg(seller_id as i32, &store.title);
        let list_pkt = encode_private_store_list_sell(
            seller_id as i32,
            store.package_sale,
            buyer_adena as f64,
            &rows,
        );
        let fail_pkt = encode_action_failed();
        queue_send(&mut state.sessions, buyer_conn_id, &msg_pkt, outbound);
        queue_send(&mut state.sessions, buyer_conn_id, &list_pkt, outbound);
        queue_send(&mut state.sessions, buyer_conn_id, &fail_pkt, outbound);
    }

    /// Handles `RequestPrivateStoreManageBuy` (`0x90`).
    pub(super) fn on_private_store_manage_buy(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if !can_manage_store(state, conn_id) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let Some((char_id, login_max_item_id)) = state.sessions.get_mut(&conn_id).and_then(|s| {
            s.active_warehouse = None;
            s.active_enchant_item = None;
            s.active_multisell = None;
            s.manufacture_shop = None;
            let actor = s.actor.as_mut()?;
            actor.private_store_type = PRIVATE_STORE_BUY_MANAGE;
            Some((actor.char_id, s.login_max_item_id))
        }) else {
            return;
        };

        clear_viewer_windows(state, char_id);

        set_posture(state, conn_id, false, outbound);
        broadcast_store_state(&self.world_data, &self.store, state, conn_id, None, outbound);

        let cur_buy_items = {
            let Some(session) = state.sessions.get_mut(&conn_id) else {
                return;
            };
            let seed_rev = session.private_store_revision;
            let st = session.private_store.get_or_insert_with(|| PlayerPrivateStore {
                store_type: PRIVATE_STORE_BUY,
                title: String::new(),
                package_sale: false,
                revision: seed_rev,
                items: Vec::new(),
                buy_items: Vec::new(),
            });
            if st.store_type != PRIVATE_STORE_BUY {
                let rev = next_store_revision(&mut session.private_store_revision, st.revision);
                *st = PlayerPrivateStore {
                    store_type: PRIVATE_STORE_BUY,
                    title: String::new(),
                    package_sale: false,
                    revision: rev,
                    items: Vec::new(),
                    buy_items: Vec::new(),
                };
            }
            st.buy_items.clone()
        };

        send_ex_storage_max_count(state, conn_id, outbound);

        let items = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            let Some(ch) = st.character_by_id(char_id) else {
                return;
            };
            ch.items
        };
        let adena = total_adena_of(&items);
        let mut candidates = Vec::new();
        for item in sorted_backpack_items(&items, login_max_item_id) {
            if item.self_id == ADENA_ITEM_ID || item.equipped {
                continue;
            }
            let kind = self
                .world_data
                .static_world
                .get_item_meta(item.self_id)
                .map(|m| m.kind.as_str());
            if is_restricted_store_item_with_pet(
                item.self_id,
                item.amount,
                item.equipped,
                i32::from(item.class2),
                kind,
                false,
            ) {
                continue;
            }
            candidates.push(f64::from(item.self_id));
            candidates.push(item.amount as f64);
            candidates.push(item_ref_price(&self.world_data, item.self_id));
            candidates.push(item_body_part(item));
            candidates.push(f64::from(item.class2));
            let _ = PS_MANAGE_BUY_CAND_STRIDE;
        }
        let mut rows = Vec::with_capacity(cur_buy_items.len() * PS_MANAGE_BUY_ROW_STRIDE);
        for line in &cur_buy_items {
            let wire = self.world_data.item_wire.get(&line.self_id);
            let body_part = wire.map_or(0.0, |w| {
                if (w.class1 == 0 || w.class1 == 1) && w.slot < 31 {
                    f64::from(1u32 << w.slot)
                } else {
                    0.0
                }
            });
            let class2 = wire.map_or(0.0, |w| f64::from(w.class2));
            rows.push(f64::from(line.self_id));
            rows.push(f64::from(line.enchant));
            rows.push(line.count as f64);
            rows.push(item_ref_price(&self.world_data, line.self_id));
            rows.push(body_part);
            rows.push(class2);
            rows.push(line.price as f64);
        }
        let list_pkt =
            encode_private_store_manage_list_buy(char_id as i32, adena as f64, &candidates, &rows);
        queue_send(&mut state.sessions, conn_id, &list_pkt, outbound);
    }

    /// Handles `SetPrivateStoreListBuy` (`0x91`).
    pub(super) fn on_private_store_list_buy(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        rows_flat_opt: Option<Vec<i32>>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(rows_flat) = rows_flat_opt else {
            return;
        };
        if !can_manage_store(state, conn_id) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let Some((char_id, race, expand_trade, store_type)) =
            state.sessions.get(&conn_id).and_then(|s| {
                let actor = s.actor.as_ref()?;
                Some((
                    actor.char_id,
                    actor.race,
                    crate::warehouse_limits::effective_expand_trade_level(
                        skill_level(s, EXPAND_TRADE_SKILL_ID),
                        skill_level(s, crate::warehouse_limits::EXTRA_SALES_SLOT_SKILL_ID),
                    ),
                    actor.private_store_type,
                ))
            })
        else {
            return;
        };
        if store_type != PRIVATE_STORE_BUY_MANAGE || rows_flat.len() % 4 != 0 {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let count = rows_flat.len() / 4;
        let limit = buy_limit(race, expand_trade) as usize;
        if !store_row_count_allowed(limit as i64, count as i64) {
            send_ex_storage_max_count(state, conn_id, outbound);
            send_system_text(
                &mut state.sessions,
                conn_id,
                &format!("Private buy store allows 1 to {limit} item slots."),
                outbound,
            );
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let buyer_adena = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            let Some(ch) = st.character_by_id(char_id) else {
                return;
            };
            total_adena_of(&ch.items)
        };
        let mut total_budget: i64 = 0;
        let mut list = Vec::with_capacity(count);
        let mut seen = HashSet::with_capacity(count);
        for quad in rows_flat.chunks_exact(4) {
            let self_id = quad[0];
            let Some(enchant) = i16::try_from(quad[1]).ok().filter(|&v| v >= 0) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let qty = i64::from(quad[2]);
            let price = i64::from(quad[3]);
            let Some(wire) = (self_id > 0)
                .then(|| self.world_data.item_wire.get(&(self_id as u32)))
                .flatten()
            else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let kind = self
                .world_data
                .static_world
                .get_item_meta(self_id as u32)
                .map(|m| m.kind.as_str());
            if qty <= 0
                || price <= 0
                || !seen.insert((self_id as u32, enchant))
                || is_restricted_store_item_with_pet(
                    self_id as u32,
                    qty,
                    false,
                    i32::from(wire.class2),
                    kind,
                    false,
                )
                || super::olympiad::is_hero_weapon_untradeable(self_id as u32)
                || u32::try_from(self_id).is_ok_and(super::olympiad::is_hero_circlet)
            {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let Some(line_cost) = l2_trade_core::conservation::checked_line_total(qty, price)
            else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let Some(next_total) =
                l2_trade_core::conservation::checked_adena_sum(total_budget, line_cost)
            else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            total_budget = next_total;
            list.push(PrivateStoreBuyItem {
                self_id: self_id as u32,
                enchant,
                count: qty,
                price,
            });
        }
        if total_budget > buyer_adena {
            send_system_text(
                &mut state.sessions,
                conn_id,
                "You do not have enough Adena to open this buy store.",
                outbound,
            );
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let title = {
            let Some(session) = state.sessions.get_mut(&conn_id) else {
                return;
            };
            let seed_rev = session.private_store_revision;
            let st = session.private_store.get_or_insert_with(|| PlayerPrivateStore {
                store_type: PRIVATE_STORE_BUY,
                title: String::new(),
                package_sale: false,
                revision: seed_rev,
                items: Vec::new(),
                buy_items: Vec::new(),
            });
            st.store_type = PRIVATE_STORE_BUY;
            st.items.clear();
            st.buy_items = list;
            st.package_sale = false;
            st.revision = next_store_revision(&mut session.private_store_revision, st.revision);
            if let Some(actor) = session.actor.as_mut() {
                actor.private_store_type = PRIVATE_STORE_BUY;
            }
            st.title.clone()
        };
        set_posture(state, conn_id, true, outbound);
        let msg_pkt = encode_private_store_buy_msg(char_id as i32, &title);
        broadcast_store_state(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            Some(&msg_pkt),
            outbound,
        );
    }

    /// Handles `RequestPrivateStoreQuitBuy` (`0x93`).
    pub(super) fn on_private_store_quit_buy(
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
            if actor.private_store_type != PRIVATE_STORE_BUY
                && actor.private_store_type != PRIVATE_STORE_BUY_MANAGE
            {
                return None;
            }
            actor.private_store_type = PRIVATE_STORE_NONE;
            s.private_store = None;
            Some(actor.char_id)
        }) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        set_posture(state, conn_id, false, outbound);
        broadcast_store_state(&self.world_data, &self.store, state, conn_id, None, outbound);
        clear_viewer_windows(state, char_id);
    }

    /// Handles `RequestPrivateStoreSell` (`0x96`): selling items into a live player's buy store.
    pub(super) fn on_private_store_sell(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        parsed: Option<(i32, Vec<i32>)>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((seller_id, seller_store_type, trade_opt)) =
            state.sessions.get(&conn_id).and_then(|s| {
                if s.phase != ConnPhase::InWorld
                    || s.active_trade.is_some()
                    || s.active_enchant_item.is_some()
                {
                    return None;
                }
                let a = s.actor.as_ref()?;
                Some((a.char_id, a.private_store_type, s.active_merchant_trade))
            })
        else {
            return;
        };
        let Some((merchant_id, rows_flat)) = parsed else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let Some(trade) = trade_opt else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let buyer_id = i64::from(merchant_id);
        if buyer_id < 1
            || buyer_id == seller_id
            || trade.merchant_char_id != buyer_id
            || seller_store_type != PRIVATE_STORE_NONE
            || rows_flat.is_empty()
            || rows_flat.len() % 4 != 0
            || !store_row_count_allowed(
                i64::from(max_private_buy_limit()),
                (rows_flat.len() / 4) as i64,
            )
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        // A bot merchant (not a live player session) settles through the bot
        // buy-store path; real-player buyers keep the native escrow flow.
        if !state.char_to_conn.contains_key(&buyer_id)
            && super::bots::contains_bot_id(&state.sim.living, buyer_id)
        {
            super::bots::on_bot_private_store_sell(
                &self.world_data,
                &self.store,
                state,
                conn_id,
                seller_id,
                buyer_id,
                &trade,
                &rows_flat,
                outbound,
            );
            return;
        }
        let Some(&buyer_conn_id) = state.char_to_conn.get(&buyer_id) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let Some(ssnap) = state.hot_world.get_entity(seller_id as u32) else {
            return;
        };
        let Some(bsnap) = state.hot_world.get_entity(buyer_id as u32) else {
            return;
        };
        let dx = f64::from(ssnap.x) - f64::from(bsnap.x);
        let dy = f64::from(ssnap.y) - f64::from(bsnap.y);
        let dz = f64::from(ssnap.z) - f64::from(bsnap.z);
        if (ssnap.flags & FLAG_ALIVE) == 0
            || (bsnap.flags & FLAG_ALIVE) == 0
            || dx * dx + dy * dy + dz * dz > PRIVATE_STORE_TRADE_RANGE * PRIVATE_STORE_TRADE_RANGE
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let Some((buyer_max_load, store)) = state.sessions.get(&buyer_conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let a = s.actor.as_ref()?;
            let st = s.private_store.clone()?;
            (a.private_store_type == PRIVATE_STORE_BUY && st.store_type == PRIVATE_STORE_BUY)
                .then_some((a.max_load, st))
        }) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        if store.revision != trade.revision || store.buy_items.is_empty() {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let (seller_items, locked_ids): (Vec<ItemRecord>, HashSet<i64>) = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            let Some(ch) = st.character_by_id(seller_id) else {
                return;
            };
            let locked = ch
                .items
                .iter()
                .filter(|it| super::summon::is_pet_control_item_locked(state, &st, seller_id, it.id))
                .map(|it| it.id)
                .collect();
            (ch.items, locked)
        };
        let mut specs = Vec::with_capacity(rows_flat.len() / 4);
        let mut matched_indices: Vec<(usize, i64)> = Vec::with_capacity(rows_flat.len() / 4);
        let mut remaining_quotas: Vec<i64> = store.buy_items.iter().map(|w| w.count).collect();
        let mut seen_obj = HashSet::new();
        for quad in rows_flat.chunks_exact(4) {
            let object_id = i64::from(quad[0]);
            if quad[1] <= 0 {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let self_id = quad[1] as u32;
            let qty = i64::from(quad[2]);
            let price = i64::from(quad[3]);
            if object_id <= 0
                || qty <= 0
                || price <= 0
                || !seen_obj.insert(object_id)
            {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let Some(item) = seller_items.iter().find(|it| it.id == object_id) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let kind = self
                .world_data
                .static_world
                .get_item_meta(item.self_id)
                .map(|m| m.kind.as_str());
            if item.self_id != self_id
                || item.amount < qty
                || is_restricted_store_item_with_pet(
                    item.self_id,
                    item.amount,
                    item.equipped,
                    i32::from(item.class2),
                    kind,
                    locked_ids.contains(&object_id),
                )
                || super::olympiad::is_hero_weapon_untradeable(item.self_id)
                || super::olympiad::is_hero_circlet(item.self_id)
            {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let Some((idx, wanted)) = store.buy_items.iter().enumerate().find(|(i, w)| {
                w.self_id == self_id
                    && w.enchant.max(0) == item.enchant.max(0)
                    && w.price == price
                    && remaining_quotas[*i] >= qty
            }) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            remaining_quotas[idx] = remaining_quotas[idx].saturating_sub(qty);
            let wire = self.world_data.item_wire.get(&self_id);
            let stackable = wire.is_some_and(|w| w.stackable);
            specs.push(PrivateStoreBuyLineSpec {
                object_id,
                self_id,
                amount: qty,
                price: wanted.price,
                expected_enchant: item.enchant.max(0),
                stackable,
            });
            matched_indices.push((idx, qty));
        }

        let settled = {
            let Ok(mut st) = self.store.lock() else {
                return;
            };
            st.buy_items_from_live_private_store_with_cap(
                buyer_id,
                seller_id,
                &specs,
                buyer_max_load,
                max_private_buy_limit() as usize,
            )
        };
        if settled.is_err() {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let mut close_store = false;
        if let Some(buyer_sess) = state.sessions.get_mut(&buyer_conn_id) {
            if let Some(st) = buyer_sess.private_store.as_mut() {
                for (idx, qty) in matched_indices {
                    if let Some(w) = st.buy_items.get_mut(idx) {
                        w.count = w.count.saturating_sub(qty);
                    }
                }
                st.buy_items.retain(|w| w.count > 0);
                st.revision =
                    next_store_revision(&mut buyer_sess.private_store_revision, st.revision);
                close_store = st.buy_items.is_empty();
            }
            if close_store {
                buyer_sess.private_store = None;
                if let Some(actor) = buyer_sess.actor.as_mut() {
                    actor.private_store_type = PRIVATE_STORE_NONE;
                }
            }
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
        refresh_actor_equipment_and_stats(
            &self.world_data,
            &self.store,
            state,
            buyer_conn_id,
            false,
            false,
            true,
            outbound,
        );
        if close_store {
            set_posture(state, buyer_conn_id, false, outbound);
            broadcast_store_state(
                &self.world_data,
                &self.store,
                state,
                buyer_conn_id,
                None,
                outbound,
            );
            clear_viewer_windows(state, buyer_id);
        }
    }

    /// Handles `RequestPrivateStoreBuy` (`0x79`, `PrivateStoreBuy.js` + `PrivateStoreTrade.js`).
    pub(super) fn on_private_store_buy(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        parsed: Option<(i32, Vec<i32>)>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((buyer_id, buyer_name, buyer_max_load, buyer_store_type, trade_opt)) =
            state.sessions.get(&conn_id).and_then(|s| {
                if s.phase != ConnPhase::InWorld {
                    return None;
                }
                let a = s.actor.as_ref()?;
                Some((
                    a.char_id,
                    a.name.clone(),
                    a.max_load,
                    a.private_store_type,
                    s.active_merchant_trade,
                ))
            })
        else {
            return;
        };

        let Some((merchant_id, rows_flat)) = parsed else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let Some(trade) = trade_opt else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let seller_id = i64::from(merchant_id);
        if seller_id < 1
            || seller_id == buyer_id
            || trade.merchant_char_id != seller_id
            || buyer_store_type != PRIVATE_STORE_NONE
            || rows_flat.is_empty()
            || rows_flat.len() % 3 != 0
            || rows_flat.len() / 3 > MAX_SELL_LIMIT
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let Some(bsnap) = state.hot_world.get_entity(buyer_id as u32) else {
            return;
        };
        if (bsnap.flags & FLAG_ALIVE) == 0 {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        // A bot merchant (not a live player session) settles through the bot
        // store path; real-player sellers keep the native escrow flow.
        if !state.char_to_conn.contains_key(&seller_id)
            && super::bots::contains_bot_id(&state.sim.living, seller_id)
        {
            super::bots::on_bot_private_store_buy(
                &self.world_data,
                &self.store,
                state,
                conn_id,
                buyer_id,
                buyer_max_load,
                seller_id,
                &trade,
                &rows_flat,
                outbound,
            );
            return;
        }

        let Some(&seller_conn_id) = state.char_to_conn.get(&seller_id) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let Some((seller_name, seller_store_type, store)) =
            state.sessions.get(&seller_conn_id).and_then(|s| {
                if s.phase != ConnPhase::InWorld {
                    return None;
                }
                let a = s.actor.as_ref()?;
                let st = s.private_store.as_ref()?;
                Some((a.name.clone(), a.private_store_type, st.clone()))
            })
        else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let Some(ssnap) = state.hot_world.get_entity(seller_id as u32) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        if (ssnap.flags & FLAG_ALIVE) == 0
            || !l2_trade_core::conservation::is_sell_store_wire_type(seller_store_type)
            || store.store_type != PRIVATE_STORE_SELL
            || store.package_sale != (seller_store_type == PRIVATE_STORE_PACKAGE_SELL)
            || store.revision != trade.revision
            || store.package_sale != trade.package_sale
            || store.items.is_empty()
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let dx = f64::from(bsnap.x) - f64::from(ssnap.x);
        let dy = f64::from(bsnap.y) - f64::from(ssnap.y);
        let dz = f64::from(bsnap.z) - f64::from(ssnap.z);
        if (dx * dx + dy * dy + dz * dz) > (PRIVATE_STORE_TRADE_RANGE * PRIVATE_STORE_TRADE_RANGE) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let req_count = rows_flat.len() / 3;
        let package_sale = store.package_sale;
        let mut seen = HashSet::with_capacity(req_count);
        let mut grand_total: i64 = 0;
        let mut buy_specs = Vec::with_capacity(req_count);
        for triple in rows_flat.chunks_exact(3) {
            let object_id = i64::from(triple[0]);
            let amount = i64::from(triple[1]);
            let price = i64::from(triple[2]);
            if object_id < 1 || !seen.insert(object_id) || amount < 1 || price < 0 {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let Some(line) = store.items.iter().find(|it| it.object_id == object_id) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            if !l2_trade_core::conservation::package_sell_request_valid(
                package_sale,
                store.items.len(),
                req_count,
                line.count,
                amount,
            ) || price != line.price
            {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let Some(line_total) = l2_trade_core::conservation::checked_line_total(amount, price)
            else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let Some(next_total) =
                l2_trade_core::conservation::checked_adena_sum(grand_total, line_total)
            else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            grand_total = next_total;
            let stackable = self
                .world_data
                .item_wire
                .get(&line.self_id)
                .is_some_and(|w| w.stackable);
            buy_specs.push(PrivateStoreBuyLineSpec {
                object_id,
                self_id: line.self_id,
                amount,
                price,
                expected_enchant: line.enchant,
                stackable,
            });
        }
        if package_sale && seen.len() != store.items.len() {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let outcome = {
            let Ok(mut st) = self.store.lock() else {
                return;
            };
            if buy_specs.iter().any(|b| {
                super::summon::is_pet_control_item_locked(state, &st, seller_id, b.object_id)
            }) {
                drop(st);
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            st.buy_items_from_live_private_store(buyer_id, seller_id, &buy_specs, buyer_max_load)
        };
        let Ok(settled) = outcome else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        let sold_out = apply_sold_lines(state, seller_conn_id, &buy_specs);

        refresh_actor_equipment_and_stats(
            &self.world_data,
            &self.store,
            state,
            seller_conn_id,
            true,
            false,
            true,
            outbound,
        );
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

        for line in &settled.lines {
            let seller_msg = format!(
                "Sold {}x {} to {} for {} Adena.",
                line.amount, line.name, buyer_name, line.total_adena
            );
            let buyer_msg = format!(
                "Bought {}x {} from {} for {} Adena.",
                line.amount, line.name, seller_name, line.total_adena
            );
            send_system_text(&mut state.sessions, seller_conn_id, &seller_msg, outbound);
            send_system_text(&mut state.sessions, conn_id, &buyer_msg, outbound);
        }

        if sold_out {
            quit_sell_store(
                &self.world_data,
                &self.store,
                state,
                seller_conn_id,
                outbound,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::AddItemSpec;
    use l2_c4_protocol::PacketReader;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static PS_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    struct LocalTempDir {
        path: PathBuf,
    }

    impl LocalTempDir {
        fn new(tag: &str) -> Self {
            let seq = PS_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "l2_private_store_test_{tag}_{}_{}",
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

    fn setup_store_runtime() -> (LocalTempDir, GameRuntime, u64, u64, u64, i64, i64) {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let temp = LocalTempDir::new("store");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "pw").unwrap();
        store.ensure_account("headless_2", "pw").unwrap();
        store.ensure_account("headless_3", "pw").unwrap();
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
            world_data,
            store,
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };

        let add_player = |conn_id: u64, account: &str, name: &str, x: i32, y: i32| -> i64 {
            let (ch_id, view, max_item_id) = {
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
                        level: 5,
                        hp: 100.0,
                        max_hp: 100.0,
                        mp: 40.0,
                        max_mp: 40.0,
                        cp: 32.0,
                        max_cp: 32.0,
                        loc_x: x,
                        loc_y: y,
                        loc_z: -3727,
                        starter_items: vec![],
                        starter_skills: vec![],
                        starter_shortcuts: vec![],
                    })
                    .unwrap();
                st.add_item(
                    ch.id,
                    AddItemSpec {
                        self_id: 57,
                        name: "Adena".to_string(),
                        amount: 10_000,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
                st.add_item(
                    ch.id,
                    AddItemSpec {
                        self_id: 1060,
                        name: "Lesser Healing Potion".to_string(),
                        amount: 5,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
                let full = st.character_by_id(ch.id).unwrap();
                let max_id = full.items.iter().map(|i| i.id).max().unwrap_or(0);
                let (_, view) =
                    build_user_info_and_view_with_stats(&full, &runtime.world_data, 0, true);
                (full.id, view, max_id)
            };
            let mut st_lock = runtime.state.lock().unwrap();
            let _ = st_lock.hot_world.upsert_entity(EntitySpec {
                entity_id: ch_id as u32,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 100.0,
                max_hp: 100.0,
                mp: 40.0,
                max_mp: 40.0,
                cp: 32.0,
                max_cp: 32.0,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: x as f32,
                y: y as f32,
                z: -3727.0,
                move_speed: 115.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            });
            st_lock.char_to_conn.insert(ch_id, conn_id);
            let mut sess = ConnSession::new([0u8; 8]);
            sess.phase = ConnPhase::InWorld;
            sess.username = Some(account.to_string());
            sess.selected_char_id = Some(ch_id);
            sess.login_max_item_id = max_item_id;
            sess.actor = Some(view);
            st_lock.sessions.insert(conn_id, sess);
            ch_id
        };

        let seller_id = add_player(1, "headless_1", "Seller1", -82681, 244551);
        let buyer_id = add_player(2, "headless_2", "Buyer2", -82681, 244551);
        let _far_id = add_player(3, "headless_3", "Far3", -80000, 247000);
        {
            let mut st_lock = runtime.state.lock().unwrap();
            st_lock.sessions.get_mut(&1).unwrap().known_actors.insert(buyer_id);
            st_lock.sessions.get_mut(&2).unwrap().known_actors.insert(seller_id);
        }
        (temp, runtime, 1, 2, 3, seller_id, buyer_id)
    }

    fn extract_packets(outbound: &[OutboundCmd]) -> Vec<(u64, Vec<u8>)> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(cid, frame) => {
                    unframe_body(frame).ok().map(|b| (*cid, b.to_vec()))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn private_store_sell_lifecycle_and_negative_guards_work() {
        let (_temp, runtime, seller_conn, buyer_conn, far_conn, seller_id, buyer_id) =
            setup_store_runtime();
        let lot_id = {
            let st = runtime.store.lock().unwrap();
            st.character_by_id(seller_id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.self_id == 1060)
                .unwrap()
                .id
        };
        let mut state = runtime.state.lock().unwrap();

        // 1. ManageSell (0x73) -> UserInfo, CharInfo (to buyer), ExStorageMaxCount, PrivateStoreManageListSell
        let mut out_m = Vec::new();
        runtime.on_private_store_manage_sell(&mut state, seller_conn, &mut out_m);
        let pkts_m = extract_packets(&out_m);
        assert!(pkts_m.iter().any(|(c, p)| *c == seller_conn && p[0] == 0x9a));
        assert!(pkts_m
            .iter()
            .any(|(c, p)| *c == seller_conn && p[0] == 0xfe));

        // 2. Title (0x77) -> PrivateStoreMsg (0x9c)
        let mut out_t = Vec::new();
        runtime.on_private_store_title(
            &mut state,
            seller_conn,
            PRIVATE_STORE_SELL,
            "WireSuite Shop".to_string(),
            &mut out_t,
        );
        let pkts_t = extract_packets(&out_t);
        assert_eq!(pkts_t.len(), 1);
        assert_eq!(pkts_t[0].1[0], 0x9c);
        let mut r_msg = PacketReader::new(&pkts_t[0].1);
        assert_eq!(r_msg.read_d().unwrap(), seller_id as i32);
        assert_eq!(r_msg.read_s().unwrap(), "WireSuite Shop");

        // 3. Publish empty list -> ExStorageMaxCount + SystemMessage + ActionFailed
        let mut out_empty = Vec::new();
        runtime.on_private_store_list_sell(
            &mut state,
            seller_conn,
            Some((false, vec![])),
            &mut out_empty,
        );
        assert!(extract_packets(&out_empty)
            .iter()
            .any(|(c, p)| *c == seller_conn && p[0] == 0x25));

        // 4. Publish valid list (2 potions @ 777) -> ChangeWaitType + UserInfo + CharInfo + PrivateStoreMsg
        let mut out_pub = Vec::new();
        runtime.on_private_store_list_sell(
            &mut state,
            seller_conn,
            Some((false, vec![lot_id as i32, 2, 777])),
            &mut out_pub,
        );
        let pkts_pub = extract_packets(&out_pub);
        assert!(pkts_pub
            .iter()
            .any(|(c, p)| *c == seller_conn && p[0] == 0x9c));
        assert!(pkts_pub
            .iter()
            .any(|(c, p)| *c == buyer_conn && p[0] == 0x9c));
        assert_eq!(
            state
                .sessions
                .get(&seller_conn)
                .unwrap()
                .actor
                .as_ref()
                .unwrap()
                .private_store_type,
            PRIVATE_STORE_SELL
        );

        // 5. Far buyer rejected without active trade or range -> ActionFailed
        let mut out_far = Vec::new();
        runtime.on_private_store_buy(
            &mut state,
            far_conn,
            Some((seller_id as i32, vec![lot_id as i32, 1, 777])),
            &mut out_far,
        );
        assert_eq!(
            extract_packets(&out_far)
                .iter()
                .map(|(_, p)| p[0])
                .collect::<Vec<_>>(),
            vec![0x25]
        );

        // 6. In-range buyer 2-click opens PrivateStoreListSell (0x9b) + ActionFailed
        let mut out_c1 = Vec::new();
        runtime.on_action(&mut state, buyer_conn, seller_id as i32, &mut out_c1);
        assert!(!extract_packets(&out_c1).iter().any(|(_, p)| p[0] == 0x9b));
        let mut out_c2 = Vec::new();
        runtime.on_action(&mut state, buyer_conn, seller_id as i32, &mut out_c2);
        let pkts_c2 = extract_packets(&out_c2);
        assert_eq!(
            pkts_c2.iter().map(|(_, p)| p[0]).collect::<Vec<_>>(),
            vec![0x9c, 0x9b, 0x25]
        );

        // 7. Wrong price rejected -> ActionFailed
        let mut out_bad_p = Vec::new();
        runtime.on_private_store_buy(
            &mut state,
            buyer_conn,
            Some((seller_id as i32, vec![lot_id as i32, 1, 776])),
            &mut out_bad_p,
        );
        assert_eq!(
            extract_packets(&out_bad_p)
                .iter()
                .map(|(_, p)| p[0])
                .collect::<Vec<_>>(),
            vec![0x25]
        );

        // 8. Atomic buy 1x @ 777 -> ItemsList + UserInfo + SystemMessage on both
        let mut out_buy = Vec::new();
        runtime.on_private_store_buy(
            &mut state,
            buyer_conn,
            Some((seller_id as i32, vec![lot_id as i32, 1, 777])),
            &mut out_buy,
        );
        let pkts_buy = extract_packets(&out_buy);
        assert!(pkts_buy
            .iter()
            .any(|(c, p)| *c == buyer_conn && p[0] == 0x1b));
        assert!(pkts_buy
            .iter()
            .any(|(c, p)| *c == seller_conn && p[0] == 0x1b));
        {
            let st = runtime.store.lock().unwrap();
            let s_adena: i64 = st
                .character_by_id(seller_id)
                .unwrap()
                .items
                .iter()
                .filter(|i| i.self_id == 57)
                .map(|i| i.amount)
                .sum();
            let b_adena: i64 = st
                .character_by_id(buyer_id)
                .unwrap()
                .items
                .iter()
                .filter(|i| i.self_id == 57)
                .map(|i| i.amount)
                .sum();
            assert_eq!(s_adena, 10_777);
            assert_eq!(b_adena, 9_223);
        }

        // 9. Quit sell store -> private_store_type == 0, private_store == None, seated == false
        let mut out_q = Vec::new();
        runtime.on_private_store_quit_sell(&mut state, seller_conn, &mut out_q);
        let sess = state.sessions.get(&seller_conn).unwrap();
        let actor = sess.actor.as_ref().unwrap();
        assert_eq!(actor.private_store_type, PRIVATE_STORE_NONE);
        assert!(sess.private_store.is_none());
        assert!(!actor.seated);
    }

    #[test]
    fn package_sell_sets_store_type_8_rejects_partial_and_clears_on_quit() {
        let (_temp, runtime, seller_conn, buyer_conn, _far_conn, seller_id, buyer_id) =
            setup_store_runtime();
        let (potion_id, dagger_id) = {
            let mut st = runtime.store.lock().unwrap();
            let ch = st.character_by_id(seller_id).unwrap();
            let potion_id = ch.items.iter().find(|i| i.self_id == 1060).unwrap().id;
            let items = st
                .add_item(
                    seller_id,
                    AddItemSpec {
                        self_id: 1,
                        name: "Short Sword".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap();
            let dagger_id = items
                .iter()
                .rev()
                .find(|i| i.self_id == 1 && !i.equipped)
                .unwrap()
                .id;
            (potion_id, dagger_id)
        };
        let mut state = runtime.state.lock().unwrap();
        let mut out = Vec::new();

        runtime.on_private_store_manage_sell(&mut state, seller_conn, &mut out);
        out.clear();
        runtime.on_private_store_list_sell(
            &mut state,
            seller_conn,
            Some((true, vec![potion_id as i32, 2, 100, dagger_id as i32, 1, 300])),
            &mut out,
        );
        assert_eq!(
            state.sessions[&seller_conn]
                .actor
                .as_ref()
                .unwrap()
                .private_store_type,
            PRIVATE_STORE_PACKAGE_SELL
        );

        out.clear();
        runtime.on_interact_with_private_store(&mut state, buyer_conn, seller_conn, &mut out);
        assert!(extract_packets(&out).iter().any(|(c, p)| *c == buyer_conn && p[0] == 0x9b));

        // Partial item subset and partial qty both fail with ActionFailed (0x25).
        out.clear();
        runtime.on_private_store_buy(
            &mut state,
            buyer_conn,
            Some((seller_id as i32, vec![potion_id as i32, 2, 100])),
            &mut out,
        );
        assert!(extract_packets(&out).iter().any(|(c, p)| *c == buyer_conn && p[0] == 0x25));
        out.clear();
        runtime.on_private_store_buy(
            &mut state,
            buyer_conn,
            Some((seller_id as i32, vec![potion_id as i32, 1, 100, dagger_id as i32, 1, 300])),
            &mut out,
        );
        assert!(extract_packets(&out).iter().any(|(c, p)| *c == buyer_conn && p[0] == 0x25));

        // Full atomic bundle buy settles and clears private_store + private_store_type.
        out.clear();
        runtime.on_private_store_buy(
            &mut state,
            buyer_conn,
            Some((seller_id as i32, vec![potion_id as i32, 2, 100, dagger_id as i32, 1, 300])),
            &mut out,
        );
        assert_eq!(
            state.sessions[&seller_conn]
                .actor
                .as_ref()
                .unwrap()
                .private_store_type,
            PRIVATE_STORE_NONE
        );
        assert!(state.sessions[&seller_conn].private_store.is_none());
        let st = runtime.store.lock().unwrap();
        assert_eq!(total_adena_of(&st.character_by_id(seller_id).unwrap().items), 10_500);
        assert_eq!(total_adena_of(&st.character_by_id(buyer_id).unwrap().items), 9_500);
    }

    const GOLDEN_STORE_AND_WAREHOUSE_JSON: &str =
        include_str!("../../tests/fixtures/store_and_warehouse_golden.json");

    fn store_golden_entry(label: &str) -> (usize, String) {
        let root = crate::json::parse_json(GOLDEN_STORE_AND_WAREHOUSE_JSON)
            .expect("parse store-and-warehouse golden");
        let arr = root.as_array().expect("golden array");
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

    fn assert_matches_store_golden(label: &str, name: &str, raw: &[u8]) {
        let (exp_len, exp_hex) = store_golden_entry(label);
        assert_eq!(
            raw.len(),
            exp_len,
            "{label}: byte length mismatch (actual={}, expected={exp_len})",
            raw.len()
        );
        let actual_hex = super::super::tests::canonicalize_packet_hex(name, raw);
        assert_eq!(
            actual_hex, exp_hex,
            "{label}: canonicalHex mismatch\nactual:   {actual_hex}\nexpected: {exp_hex}"
        );
    }

    #[test]
    fn store_and_warehouse_packets_match_golden_byte_for_byte() {
        use l2_c4_protocol::economy_responses::{
            encode_private_store_list_sell, encode_ware_house_deposit_list,
            encode_ware_house_withdrawal_list,
        };
        use l2_c4_protocol::social_responses::encode_npc_html;

        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir");

        let msg = encode_private_store_msg(2_000_000, "WireSuite Shop");
        assert_matches_store_golden("store.PrivateStoreMsg", "PrivateStoreMsg", &msg);

        let fail = encode_action_failed();
        assert_matches_store_golden("store.farRejected.ActionFailed", "ActionFailed", &fail);

        let pot_wire = world_data.item_wire.get(&1060).expect("potion 1060");
        let list_sell = encode_private_store_list_sell(
            2_000_000,
            false,
            10_000.0,
            &[
                f64::from(pot_wire.class2),
                4_000_014.0,
                1060.0,
                2.0,
                0.0,
                0.0,
                777.0,
                pot_wire.price,
            ],
        );
        assert_matches_store_golden(
            "store.PrivateStoreListSell",
            "PrivateStoreListSell",
            &list_sell,
        );

        let wilford_html = concat!(
            "<html><body><center><br>Personal Warehouse<br><br>",
            "<a action=\"bypass -h warehouse deposit\">Deposit item</a><br>",
            "<a action=\"bypass -h warehouse withdraw\">Withdraw item</a>",
            "<br><a action=\"bypass -h html 7005-quest\">Quest</a><br>",
            "</center></body></html>"
        );
        let html_pkt = encode_npc_html(1_000_000, wilford_html);
        assert_matches_store_golden("wh.wilford.NpcHtml", "NpcHtml", &html_pkt);

        let mut dep_rows = Vec::new();
        for (idx, &(sid, amt)) in [(10u32, 1i64), (57, 5777), (1060, 14), (1835, 1000), (5588, 1)]
            .iter()
            .enumerate()
        {
            let w = world_data.item_wire.get(&sid).expect("dep wire");
            let bp = if (w.class1 == 0 || w.class1 == 1) && w.slot < 31 {
                f64::from(1u32 << w.slot)
            } else {
                0.0
            };
            dep_rows.extend_from_slice(&[
                f64::from(w.class1),
                4_000_000.0 + (idx as f64),
                f64::from(w.self_id),
                amt as f64,
                f64::from(w.class2),
                bp,
                0.0,
            ]);
        }
        let dep_pkt = encode_ware_house_deposit_list(1, 5777, &dep_rows);
        assert_matches_store_golden(
            "wh.WareHouseDepositList",
            "WareHouseDepositList",
            &dep_pkt,
        );

        let wd_pkt = encode_ware_house_withdrawal_list(
            1,
            5747,
            &[
                f64::from(pot_wire.class1),
                1.0,
                1060.0,
                1.0,
                f64::from(pot_wire.class2),
                0.0,
                0.0,
            ],
        );
        assert_matches_store_golden(
            "wh.WareHouseWithdrawalList",
            "WareHouseWithdrawalList",
            &wd_pkt,
        );

        // Negative controls: altered title or adena must NOT match golden.
        let (_, exp_msg_hex) = store_golden_entry("store.PrivateStoreMsg");
        assert_ne!(
            super::super::tests::canonicalize_packet_hex(
                "PrivateStoreMsg",
                &encode_private_store_msg(2_000_000, "Wrong Shop"),
            ),
            exp_msg_hex
        );
        let (_, exp_wd_hex) = store_golden_entry("wh.WareHouseWithdrawalList");
        assert_ne!(
            super::super::tests::canonicalize_packet_hex(
                "WareHouseWithdrawalList",
                &encode_ware_house_withdrawal_list(
                    1,
                    5746,
                    &[
                        f64::from(pot_wire.class1),
                        1.0,
                        1060.0,
                        1.0,
                        f64::from(pot_wire.class2),
                        0.0,
                        0.0,
                    ],
                ),
            ),
            exp_wd_hex
        );
    }

    #[test]
    fn live_store_and_warehouse_matches_golden_over_tcp() {
        use super::super::tests::{
            send_action, send_auth_login, send_char_selected, send_create_char, send_enter_world,
            send_logout, send_protocol_version, RawClient, TempDirGuard,
        };
        use crate::persistence::AddItemSpec;
        use l2_c4_protocol::wire::PacketWriter;

        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data =
            Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir"));
        let temp = TempDirGuard::new("store_wh_tcp");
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

        let wilford_x = -81512;
        let wilford_y = 243424;
        let wilford_z = -3720;
        let near_x = wilford_x + 25;
        let far_x = wilford_x + 2500;
        let far_y = wilford_y + 2500;
        let sell_price = 777i32;

        let recv_opcode = |client: &mut RawClient, op: u8| -> Vec<u8> {
            for _ in 0..512 {
                let pkt = client.recv_packet();
                if pkt.first().copied() == Some(op) {
                    return pkt;
                }
            }
            panic!("did not receive opcode 0x{op:02x}");
        };

        let parse_items = |pkt: &[u8]| -> (i32, Vec<(i32, i32, i32, bool)>) {
            let mut r = PacketReader::new(pkt);
            let _popup = r.read_h().unwrap();
            let count = r.read_h().unwrap() as usize;
            let mut adena = 0i32;
            let mut out = Vec::with_capacity(count);
            for _ in 0..count {
                let _c1 = r.read_h().unwrap();
                let obj_id = r.read_d().unwrap();
                let self_id = r.read_d().unwrap();
                let amount = r.read_d().unwrap();
                let _c2 = r.read_h().unwrap();
                let _u1 = r.read_h().unwrap();
                let equipped = r.read_h().unwrap() != 0;
                let _bp = r.read_d().unwrap();
                let _enc = r.read_h().unwrap();
                let _u2 = r.read_h().unwrap();
                if self_id == 57 {
                    adena += amount;
                }
                out.push((obj_id, self_id, amount, equipped));
            }
            (adena, out)
        };

        let send_html_link = |client: &mut RawClient, link: &str| {
            let mut w = PacketWriter::new(0x21);
            w.write_s(link);
            client.send_packet(w.finish(false));
        };

        // Create base characters (WireHuman1 gets id 2_000_000 matching golden).
        for (account, char_name, race, class_id) in [
            ("headless_1", "WireHuman1", 0, 0),
            ("headless_2", "WireDwarf2", 4, 53),
            ("headless_3", "WireMystic3", 0, 10),
        ] {
            let mut c = RawClient::connect(port, [0u8; 8]);
            send_protocol_version(&mut c, 656);
            assert_eq!(c.recv_packet()[0], 0x00);
            send_auth_login(&mut c, account, 0, 0);
            assert_eq!(c.recv_packet()[0], 0x13);
            send_create_char(&mut c, char_name, race, 0, class_id);
            assert_eq!(c.recv_packet()[0], 0x19);
            assert_eq!(c.recv_packet()[0], 0x13);
            send_logout(&mut c);
            assert_eq!(c.recv_until_opcode(0x7e)[0], 0x7e);
        }

        // Seed locations and pre-suite-4 items matching wire-suite.js.
        {
            let mut st = store.lock().unwrap();
            let h1 = st.character_by_name("WireHuman1").unwrap();
            let h2 = st.character_by_name("WireDwarf2").unwrap();
            let h3 = st.character_by_name("WireMystic3").unwrap();
            assert_eq!(h1.id, 2_000_000);
            st.record_location(h1.id, near_x, wilford_y, wilford_z, 0, true)
                .unwrap();
            st.record_location(h2.id, near_x, wilford_y, wilford_z, 0, true)
                .unwrap();
            st.record_location(h3.id, far_x, far_y, wilford_z, 0, true)
                .unwrap();
            // Suite 2 granted 5 potions, suite 4 grants 10 potions + 5000 Adena -> 15 potions, 5000 Adena.
            st.add_item(
                h1.id,
                AddItemSpec {
                    self_id: 1060,
                    name: "Lesser Healing Potion".to_string(),
                    amount: 15,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            st.add_item(
                h1.id,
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
            st.add_item(
                h2.id,
                AddItemSpec {
                    self_id: 57,
                    name: "Adena".to_string(),
                    amount: 10_000,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            st.add_item(
                h3.id,
                AddItemSpec {
                    self_id: 57,
                    name: "Adena".to_string(),
                    amount: 10_000,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        }

        let login_char = |account: &str| -> (RawClient, i32, Vec<(i32, i32, i32, bool)>, Option<(i32, i32, i32, i32)>) {
            let mut c = RawClient::connect(port, [0u8; 8]);
            send_protocol_version(&mut c, 656);
            assert_eq!(c.recv_packet()[0], 0x00);
            send_auth_login(&mut c, account, 0, 0);
            assert_eq!(c.recv_packet()[0], 0x13);
            send_char_selected(&mut c, 0);
            assert_eq!(c.recv_packet()[0], 0x15);
            send_enter_world(&mut c);

            let mut actor_id = 0i32;
            let mut items = Vec::new();
            let mut got_items = false;
            let mut wilford_info = None;
            for _ in 0..256 {
                let pkt = c.recv_packet();
                match pkt.first().copied() {
                    Some(0x04) => {
                        let mut r = PacketReader::new(&pkt);
                        let _x = r.read_d().unwrap();
                        let _y = r.read_d().unwrap();
                        let _z = r.read_d().unwrap();
                        let _boat = r.read_d().unwrap();
                        actor_id = r.read_d().unwrap();
                    }
                    Some(0x1b) => {
                        items = parse_items(&pkt).1;
                        got_items = true;
                    }
                    Some(0x16) => {
                        let mut r = PacketReader::new(&pkt);
                        let id = r.read_d().unwrap();
                        let disp = r.read_d().unwrap();
                        let _atk = r.read_d().unwrap();
                        let x = r.read_d().unwrap();
                        let y = r.read_d().unwrap();
                        let z = r.read_d().unwrap();
                        if disp == 1_007_005 {
                            wilford_info = Some((id, x, y, z));
                        }
                    }
                    _ => {}
                }
                if actor_id > 0 && got_items && (account != "headless_1" || wilford_info.is_some()) {
                    break;
                }
            }
            (c, actor_id, items, wilford_info)
        };

        let (mut seller, seller_actor_id, seller_items0, wilford_info) = login_char("headless_1");
        let (mut buyer, _, buyer_items0, _) = login_char("headless_2");
        let (mut far_buyer, _, _, _) = login_char("headless_3");
        let (wilford_id, wx, wy, wz) = wilford_info.expect("Wilford NpcInfo");

        let lot = seller_items0
            .iter()
            .find(|&&(_, sid, amt, eq)| sid == 1060 && !eq && amt >= 2)
            .copied()
            .expect("potion lot");
        let seller_adena0: i32 = seller_items0
            .iter()
            .filter(|&&(_, sid, _, _)| sid == 57)
            .map(|&(_, _, amt, _)| amt)
            .sum();
        let buyer_adena0: i32 = buyer_items0
            .iter()
            .filter(|&&(_, sid, _, _)| sid == 57)
            .map(|&(_, _, amt, _)| amt)
            .sum();

        // 1. Open PrivateStoreManageListSell (0x73 -> 0x9a)
        seller.send_packet(vec![0x73]);
        assert_eq!(recv_opcode(&mut seller, 0x9a)[0], 0x9a);

        // 2. Set title (0x77) + publish sell list (0x74) -> PrivateStoreMsg (0x9c) matching golden
        let mut title_w = PacketWriter::new(0x77);
        title_w.write_s("WireSuite Shop");
        seller.send_packet(title_w.finish(false));
        let _ = recv_opcode(&mut seller, 0x9c);

        let mut pub_w = PacketWriter::new(0x74);
        pub_w
            .write_d(0)
            .write_d(1)
            .write_d(lot.0)
            .write_d(2)
            .write_d(sell_price);
        seller.send_packet(pub_w.finish(false));
        let store_msg = recv_opcode(&mut seller, 0x9c);
        assert_matches_store_golden("store.PrivateStoreMsg", "PrivateStoreMsg", &store_msg);

        // 3. Far buyer rejected -> ActionFailed (0x25) matching golden
        let mut far_w = PacketWriter::new(0x79);
        far_w
            .write_d(seller_actor_id)
            .write_d(1)
            .write_d(lot.0)
            .write_d(1)
            .write_d(sell_price);
        far_buyer.send_packet(far_w.finish(false));
        let far_fail = recv_opcode(&mut far_buyer, 0x25);
        assert_matches_store_golden("store.farRejected.ActionFailed", "ActionFailed", &far_fail);

        // 4. In-range buyer 2-click opens PrivateStoreListSell (0x9b) matching golden
        send_action(&mut buyer, seller_actor_id, near_x, wilford_y, wilford_z);
        let _ = recv_opcode(&mut buyer, 0xa6);
        send_action(&mut buyer, seller_actor_id, near_x, wilford_y, wilford_z);
        let store_list = recv_opcode(&mut buyer, 0x9b);
        assert_matches_store_golden(
            "store.PrivateStoreListSell",
            "PrivateStoreListSell",
            &store_list,
        );
        let _ = recv_opcode(&mut buyer, 0x25);

        // 5. Wrong price rejected -> ActionFailed (0x25)
        let mut bad_buy = PacketWriter::new(0x79);
        bad_buy
            .write_d(seller_actor_id)
            .write_d(1)
            .write_d(lot.0)
            .write_d(1)
            .write_d(sell_price - 1);
        buyer.send_packet(bad_buy.finish(false));
        assert_eq!(recv_opcode(&mut buyer, 0x25)[0], 0x25);

        // 6. Atomic buy -> ItemsList (0x1b), quit store (0x76), verify Adena + potion deltas
        let mut ok_buy = PacketWriter::new(0x79);
        ok_buy
            .write_d(seller_actor_id)
            .write_d(1)
            .write_d(lot.0)
            .write_d(1)
            .write_d(sell_price);
        buyer.send_packet(ok_buy.finish(false));
        let _ = recv_opcode(&mut buyer, 0x1b);
        let _ = recv_opcode(&mut seller, 0x1b);
        seller.send_packet(vec![0x76]);
        let _ = recv_opcode(&mut seller, 0x2f);

        seller.send_packet(PacketWriter::new(0x0f).finish(false));
        let (seller_adena1, seller_inv1) = parse_items(&recv_opcode(&mut seller, 0x1b));
        buyer.send_packet(PacketWriter::new(0x0f).finish(false));
        let (buyer_adena1, buyer_inv1) = parse_items(&recv_opcode(&mut buyer, 0x1b));
        assert_eq!(buyer_adena0 - buyer_adena1, sell_price);
        assert_eq!(seller_adena1 - seller_adena0, sell_price);
        assert!(buyer_inv1
            .iter()
            .any(|&(_, sid, amt, _)| sid == 1060 && amt >= 1));

        // 7. Warehouse negative guard (no active window) -> ActionFailed (0x25)
        let mut bad_wh = Vec::with_capacity(13);
        bad_wh.push(0x31);
        bad_wh.extend_from_slice(&1i32.to_le_bytes());
        bad_wh.extend_from_slice(&lot.0.to_le_bytes());
        bad_wh.extend_from_slice(&1i32.to_le_bytes());
        seller.send_packet(bad_wh);
        assert_eq!(recv_opcode(&mut seller, 0x25)[0], 0x25);

        // 8. Talk to Wilford -> NpcHtml matching golden
        send_action(&mut seller, wilford_id, wx, wy, wz);
        let _ = recv_opcode(&mut seller, 0xa6);
        send_action(&mut seller, wilford_id, wx, wy, wz);
        let wilford_html = recv_opcode(&mut seller, 0x0f);
        assert_matches_store_golden("wh.wilford.NpcHtml", "NpcHtml", &wilford_html);
        let _ = recv_opcode(&mut seller, 0x25);

        // 9. Bypass `warehouse deposit` -> WareHouseDepositList (0x41) matching golden
        let dep_item = seller_inv1
            .iter()
            .find(|&&(_, sid, amt, eq)| sid == 1060 && !eq && amt >= 1)
            .copied()
            .expect("deposit potion");
        let potions_before_wh: i32 = seller_inv1
            .iter()
            .filter(|&&(_, sid, _, _)| sid == 1060)
            .map(|&(_, _, amt, _)| amt)
            .sum();

        send_html_link(&mut seller, "warehouse deposit");
        let dep_list = recv_opcode(&mut seller, 0x41);
        assert_matches_store_golden(
            "wh.WareHouseDepositList",
            "WareHouseDepositList",
            &dep_list,
        );
        let _ = recv_opcode(&mut seller, 0x25);

        // 10. Deposit 1 potion -> ItemsList (0x1b)
        let mut dep_w = Vec::with_capacity(13);
        dep_w.push(0x31);
        dep_w.extend_from_slice(&1i32.to_le_bytes());
        dep_w.extend_from_slice(&dep_item.0.to_le_bytes());
        dep_w.extend_from_slice(&1i32.to_le_bytes());
        seller.send_packet(dep_w);
        let (_, after_dep_inv) = parse_items(&recv_opcode(&mut seller, 0x1b));
        let potions_after_dep: i32 = after_dep_inv
            .iter()
            .filter(|&&(_, sid, _, _)| sid == 1060)
            .map(|&(_, _, amt, _)| amt)
            .sum();
        assert_eq!(potions_after_dep, potions_before_wh - 1);

        send_logout(&mut far_buyer);
        let _ = recv_opcode(&mut far_buyer, 0x7e);
        send_logout(&mut buyer);
        let _ = recv_opcode(&mut buyer, 0x7e);
        send_logout(&mut seller);
        let _ = recv_opcode(&mut seller, 0x7e);

        // 11. Relog & withdraw persisted item -> WareHouseWithdrawalList (0x42) matching golden
        let (mut seller2, _, _, wilford2_info) = login_char("headless_1");
        let (wilford2_id, wx2, wy2, wz2) = wilford2_info.expect("Wilford2 NpcInfo");
        send_action(&mut seller2, wilford2_id, wx2, wy2, wz2);
        let _ = recv_opcode(&mut seller2, 0xa6);
        send_action(&mut seller2, wilford2_id, wx2, wy2, wz2);
        let _ = recv_opcode(&mut seller2, 0x0f);
        let _ = recv_opcode(&mut seller2, 0x25);

        send_html_link(&mut seller2, "warehouse withdraw");
        let wd_list = recv_opcode(&mut seller2, 0x42);
        assert_matches_store_golden(
            "wh.WareHouseWithdrawalList",
            "WareHouseWithdrawalList",
            &wd_list,
        );
        let _ = recv_opcode(&mut seller2, 0x25);

        let wh_obj_id = i32::from_le_bytes([wd_list[11], wd_list[12], wd_list[13], wd_list[14]]);
        let mut wd_w = Vec::with_capacity(13);
        wd_w.push(0x32);
        wd_w.extend_from_slice(&1i32.to_le_bytes());
        wd_w.extend_from_slice(&wh_obj_id.to_le_bytes());
        wd_w.extend_from_slice(&1i32.to_le_bytes());
        seller2.send_packet(wd_w);
        let (_, after_wd_inv) = parse_items(&recv_opcode(&mut seller2, 0x1b));
        let potions_after_wd: i32 = after_wd_inv
            .iter()
            .filter(|&&(_, sid, _, _)| sid == 1060)
            .map(|&(_, _, amt, _)| amt)
            .sum();
        assert_eq!(potions_after_wd, potions_before_wh);

        send_logout(&mut seller2);
        let _ = recv_opcode(&mut seller2, 0x7e);
        server.close();
    }

    #[test]
    fn private_buy_store_conserves_adena_and_auto_closes_when_fulfilled() {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut wd = LoadedWorldData::load_from_dir(&data_dir).expect("load data");
        // Register synthetic hero weapon wire meta so the 0x91 test exercises
        // is_hero_weapon_untradeable instead of exiting early on missing item_wire.
        wd.item_wire.insert(
            6611,
            crate::data_loader::ItemWireMeta {
                self_id: 6611,
                name: "Infinity Blade".to_string(),
                class1: 0,
                class2: 0,
                slot: 128,
                stackable: false,
                mass: 1000.0,
                price: 0.0,
            },
        );
        let world_data = Arc::new(wd);
        assert!(world_data.item_wire.contains_key(&ADENA_ITEM_ID));
        assert!(world_data.item_wire.contains_key(&6611));
        struct TempDirGuard(std::path::PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let tmp = std::env::temp_dir().join(format!(
            "l2_psbuy_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _guard = TempDirGuard(tmp.clone());
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let (mut store, _) = WorldStore::open(&tmp.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "test").unwrap();
        store.ensure_account("headless_2", "test").unwrap();
        let mk_spec = |user: &str, name: &str| crate::persistence::NewCharacterSpec {
            username: user.to_string(),
            name: name.to_string(),
            class_id: 0,
            race: 0,
            sex: 0,
            face: 0,
            hair: 0,
            hair_color: 0,
            level: 20,
            hp: 200.0,
            max_hp: 200.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 100.0,
            max_cp: 100.0,
            loc_x: 0,
            loc_y: 0,
            loc_z: 0,
            starter_items: vec![],
            starter_skills: vec![],
            starter_shortcuts: vec![],
        };
        let buyer = store.create_character(mk_spec("headless_1", "BuyMerchant")).unwrap();
        let seller = store.create_character(mk_spec("headless_2", "BuySeller")).unwrap();
        store
            .add_item(
                buyer.id,
                crate::persistence::AddItemSpec {
                    self_id: ADENA_ITEM_ID,
                    name: "Adena".to_string(),
                    amount: 500,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        store
            .add_item(
                seller.id,
                crate::persistence::AddItemSpec {
                    self_id: 1060,
                    name: "Lesser Healing Potion".to_string(),
                    amount: 5,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        let seller_pot_id = store
            .character_by_id(seller.id)
            .unwrap()
            .items
            .iter()
            .find(|i| i.self_id == 1060)
            .unwrap()
            .id;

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
        let rt = GameRuntime {
            opts: GameServerOptions::default(),
            world_data: Arc::clone(&world_data),
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        let mut st = rt.state.lock().unwrap();
        for (conn, ch_id, user) in [(1u64, buyer.id, "headless_1"), (2u64, seller.id, "headless_2")] {
            let ch = store.lock().unwrap().character_by_id(ch_id).unwrap();
            let (_, view) = build_user_info_and_view_with_stats(&ch, &world_data, 0, true);
            st.hot_world
                .upsert_entity(EntitySpec {
                    entity_id: ch_id as u32,
                    flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                    hp: 200.0,
                    max_hp: 200.0,
                    mp: 100.0,
                    max_mp: 100.0,
                    cp: 100.0,
                    max_cp: 100.0,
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
                })
                .unwrap();
            let mut sess = ConnSession::new([0u8; 8]);
            sess.phase = ConnPhase::InWorld;
            sess.username = Some(user.to_string());
            sess.selected_char_id = Some(ch_id);
            sess.actor = Some(view);
            st.char_to_conn.insert(ch_id, conn);
            st.sessions.insert(conn, sess);
        }

        let mut out = Vec::new();
        rt.on_private_store_manage_buy(&mut st, 1, &mut out);
        assert_eq!(st.sessions[&1].actor.as_ref().unwrap().private_store_type, PRIVATE_STORE_BUY_MANAGE);
        rt.on_private_store_title(&mut st, 1, PRIVATE_STORE_BUY, "WTB Pots".to_string(), &mut out);
        out.clear();
        rt.on_private_store_list_buy(&mut st, 1, Some(vec![1060, 0, 10, 100]), &mut out);
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)));
        assert_eq!(
            st.sessions[&1].actor.as_ref().unwrap().private_store_type,
            PRIVATE_STORE_BUY_MANAGE,
            "over-budget buy store must be rejected"
        );
        // Restricted items (Adena 57 and hero weapon 6611, both present in item_wire)
        // must be rejected server-side in 0x91.
        out.clear();
        rt.on_private_store_list_buy(&mut st, 1, Some(vec![ADENA_ITEM_ID as i32, 0, 1, 10]), &mut out);
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)));
        assert_eq!(st.sessions[&1].actor.as_ref().unwrap().private_store_type, PRIVATE_STORE_BUY_MANAGE);
        out.clear();
        rt.on_private_store_list_buy(&mut st, 1, Some(vec![6611, 0, 1, 10]), &mut out);
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)));
        assert_eq!(st.sessions[&1].actor.as_ref().unwrap().private_store_type, PRIVATE_STORE_BUY_MANAGE);
        // Cross-mode cleanup: switching to sell-manage clears manufacture_shop, active_multisell, and viewer windows.
        let buyer_char_id = st.sessions[&1].actor.as_ref().unwrap().char_id;
        st.sessions.get_mut(&1).unwrap().manufacture_shop = Some(super::craft::PlayerManufactureShop::default());
        st.sessions.get_mut(&1).unwrap().active_multisell = Some(super::multisell::ActiveMultiSell {
            list_id: 7097,
            npc_object_id: 1,
            char_id: buyer_char_id,
            duty_free: true,
            keep_enchanted: false,
            castle_tax: None,
        });
        st.sessions.get_mut(&2).unwrap().viewed_manufacture_crafter = Some(buyer_char_id);
        out.clear();
        rt.on_private_store_manage_sell(&mut st, 1, &mut out);
        assert!(st.sessions[&1].manufacture_shop.is_none());
        assert!(st.sessions[&1].active_multisell.is_none());
        assert!(
            st.sessions[&2].viewed_manufacture_crafter.is_none(),
            "clear_viewer_windows must clear viewed_manufacture_crafter for merchant char_id"
        );
        assert_eq!(st.sessions[&1].actor.as_ref().unwrap().private_store_type, PRIVATE_STORE_SELL_MANAGE);
        // Zero-price buy-store publish must be rejected per C4Spec.Store.buyStorePriceValid (1 <= price).
        out.clear();
        rt.on_private_store_manage_buy(&mut st, 1, &mut out);
        assert_eq!(st.sessions[&1].actor.as_ref().unwrap().private_store_type, PRIVATE_STORE_BUY_MANAGE);
        out.clear();
        rt.on_private_store_list_buy(&mut st, 1, Some(vec![1060, 0, 1, 0]), &mut out);
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)));
        assert_eq!(st.sessions[&1].actor.as_ref().unwrap().private_store_type, PRIVATE_STORE_BUY_MANAGE);
        // Negative enchant buy-store entry must be rejected (not coerced to i16::MIN).
        out.clear();
        rt.on_private_store_list_buy(&mut st, 1, Some(vec![1060, -1, 1, 100]), &mut out);
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)));
        assert_eq!(st.sessions[&1].actor.as_ref().unwrap().private_store_type, PRIVATE_STORE_BUY_MANAGE);

        out.clear();
        rt.on_private_store_list_buy(&mut st, 1, Some(vec![1060, 0, 3, 100]), &mut out);
        assert_eq!(st.sessions[&1].actor.as_ref().unwrap().private_store_type, PRIVATE_STORE_BUY);

        out.clear();
        rt.on_interact_with_private_store(&mut st, 2, 1, &mut out);
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(2, f) if f.len() >= 3 && f[2] == 0xb8)));
        out.clear();
        rt.on_private_store_sell(
            &mut st,
            2,
            Some((buyer.id as i32, vec![seller_pot_id as i32, 1060, 1, 100])),
            &mut out,
        );
        {
            let db = store.lock().unwrap();
            assert_eq!(total_adena_of(&db.character_by_id(buyer.id).unwrap().items), 400);
            assert_eq!(total_adena_of(&db.character_by_id(seller.id).unwrap().items), 100);
            assert_eq!(db.character_by_id(buyer.id).unwrap().items.iter().find(|i| i.self_id == 1060).unwrap().amount, 1);
            assert_eq!(db.character_by_id(seller.id).unwrap().items.iter().find(|i| i.self_id == 1060).unwrap().amount, 4);
        }
        assert_eq!(st.sessions[&1].actor.as_ref().unwrap().private_store_type, PRIVATE_STORE_BUY);

        out.clear();
        rt.on_interact_with_private_store(&mut st, 2, 1, &mut out);
        out.clear();
        rt.on_private_store_sell(
            &mut st,
            2,
            Some((buyer.id as i32, vec![seller_pot_id as i32, 1060, 2, 100])),
            &mut out,
        );
        {
            let db = store.lock().unwrap();
            assert_eq!(total_adena_of(&db.character_by_id(buyer.id).unwrap().items), 200);
            assert_eq!(total_adena_of(&db.character_by_id(seller.id).unwrap().items), 300);
            assert_eq!(db.character_by_id(buyer.id).unwrap().items.iter().find(|i| i.self_id == 1060).unwrap().amount, 3);
            assert_eq!(db.character_by_id(seller.id).unwrap().items.iter().find(|i| i.self_id == 1060).unwrap().amount, 2);
        }
        assert_eq!(st.sessions[&1].actor.as_ref().unwrap().private_store_type, PRIVATE_STORE_NONE);
        assert!(st.sessions[&1].private_store.is_none());

        // Explicit quit-buy (0x93) must also clear private_store = None so trade unlocks.
        out.clear();
        rt.on_private_store_manage_buy(&mut st, 1, &mut out);
        out.clear();
        rt.on_private_store_list_buy(&mut st, 1, Some(vec![1060, 0, 1, 50]), &mut out);
        assert!(st.sessions[&1].private_store.is_some());
        out.clear();
        rt.on_private_store_quit_buy(&mut st, 1, &mut out);
        assert_eq!(st.sessions[&1].actor.as_ref().unwrap().private_store_type, PRIVATE_STORE_NONE);
        assert!(st.sessions[&1].private_store.is_none());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn partial_buy_and_mode_switches_keep_store_revision_monotonic() {
        let tmp = std::env::temp_dir().join(format!(
            "l2_priv_rev_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&tmp).unwrap();
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).unwrap());
        let (mut store, _) = WorldStore::open(&tmp.join("test.sqlite")).unwrap();
        store.ensure_account("headless_1", "pw").unwrap();
        store.ensure_account("headless_2", "pw").unwrap();
        store.ensure_account("headless_3", "pw").unwrap();
        let mk_spec = |user: &str, name: &str| crate::persistence::NewCharacterSpec {
            username: user.to_string(),
            name: name.to_string(),
            class_id: 0,
            race: 0,
            sex: 0,
            face: 0,
            hair: 0,
            hair_color: 0,
            level: 20,
            hp: 200.0,
            max_hp: 200.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 100.0,
            max_cp: 100.0,
            loc_x: 0,
            loc_y: 0,
            loc_z: 0,
            starter_items: vec![],
            starter_skills: vec![],
            starter_shortcuts: vec![],
        };
        let seller = store.create_character(mk_spec("headless_1", "RevSeller")).unwrap();
        let buyer1 = store.create_character(mk_spec("headless_2", "RevBuyer1")).unwrap();
        let buyer2 = store.create_character(mk_spec("headless_3", "RevBuyer2")).unwrap();
        let pot_id = store
            .add_item(
                seller.id,
                AddItemSpec {
                    self_id: 1060,
                    name: "Lesser Healing Potion".to_string(),
                    amount: 5,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap()[0]
            .id;
        for b_id in [buyer1.id, buyer2.id] {
            store
                .add_item(
                    b_id,
                    AddItemSpec {
                        self_id: ADENA_ITEM_ID,
                        name: "Adena".to_string(),
                        amount: 1000,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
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
        let rt = GameRuntime {
            opts: GameServerOptions::default(),
            world_data: Arc::clone(&world_data),
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        let mut st = rt.state.lock().unwrap();
        for (conn, ch_id, user) in [
            (1u64, seller.id, "headless_1"),
            (2u64, buyer1.id, "headless_2"),
            (3u64, buyer2.id, "headless_3"),
        ] {
            let ch = store.lock().unwrap().character_by_id(ch_id).unwrap();
            let (_, view) = build_user_info_and_view_with_stats(&ch, &world_data, 0, true);
            st.hot_world
                .upsert_entity(EntitySpec {
                    entity_id: ch_id as u32,
                    flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                    hp: 200.0,
                    max_hp: 200.0,
                    mp: 100.0,
                    max_mp: 100.0,
                    cp: 100.0,
                    max_cp: 100.0,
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
                })
                .unwrap();
            let mut sess = ConnSession::new([0u8; 8]);
            sess.phase = ConnPhase::InWorld;
            sess.username = Some(user.to_string());
            sess.selected_char_id = Some(ch_id);
            sess.actor = Some(view);
            st.char_to_conn.insert(ch_id, conn);
            st.sessions.insert(conn, sess);
        }

        let mut out = Vec::new();
        rt.on_private_store_manage_sell(&mut st, 1, &mut out);
        rt.on_private_store_list_sell(
            &mut st,
            1,
            Some((false, vec![pot_id as i32, 5, 100])),
            &mut out,
        );
        let rev1 = st.sessions[&1].private_store.as_ref().unwrap().revision;
        assert!(rev1 >= 1);

        // Both buyers open the sell store at rev1.
        rt.on_interact_with_private_store(&mut st, 2, 1, &mut out);
        rt.on_interact_with_private_store(&mut st, 3, 1, &mut out);

        // Buyer 1 completes a partial buy (2 of 5) -> revision must strictly increase.
        out.clear();
        rt.on_private_store_buy(
            &mut st,
            2,
            Some((seller.id as i32, vec![pot_id as i32, 2, 100])),
            &mut out,
        );
        let rev2 = st.sessions[&1].private_store.as_ref().unwrap().revision;
        assert!(rev2 > rev1, "partial buy must bump store revision ({rev1} -> {rev2})");

        // Stale buyer 2 holding rev1 must be rejected with ActionFailed (0x25).
        out.clear();
        rt.on_private_store_buy(
            &mut st,
            3,
            Some((seller.id as i32, vec![pot_id as i32, 1, 100])),
            &mut out,
        );
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(3, f) if f.len() >= 3 && f[2] == 0x25)));
        assert_eq!(
            store
                .lock()
                .unwrap()
                .character_by_id(seller.id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.id == pot_id)
                .unwrap()
                .amount,
            3
        );

        // Positive control: after re-interacting at rev2, buyer 2 succeeds.
        rt.on_interact_with_private_store(&mut st, 3, 1, &mut out);
        out.clear();
        rt.on_private_store_buy(
            &mut st,
            3,
            Some((seller.id as i32, vec![pot_id as i32, 1, 100])),
            &mut out,
        );
        let rev3 = st.sessions[&1].private_store.as_ref().unwrap().revision;
        assert!(rev3 > rev2);
        assert_eq!(
            store
                .lock()
                .unwrap()
                .character_by_id(seller.id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.id == pot_id)
                .unwrap()
                .amount,
            2
        );

        // Mode switches (sell -> buy -> partial buy-store fill -> quit -> sell) must never reset revision back to 1.
        rt.on_private_store_manage_buy(&mut st, 1, &mut out);
        let rev4 = st.sessions[&1].private_store.as_ref().unwrap().revision;
        assert!(rev4 > rev3, "switching sell->buy must bump revision ({rev3} -> {rev4})");
        rt.on_private_store_list_buy(&mut st, 1, Some(vec![1060, 0, 2, 100]), &mut out);
        let rev4b = st.sessions[&1].private_store.as_ref().unwrap().revision;
        assert!(rev4b > rev4, "publishing buy list must bump revision ({rev4} -> {rev4b})");
        let buyer1_pot_id = store
            .lock()
            .unwrap()
            .character_by_id(buyer1.id)
            .unwrap()
            .items
            .iter()
            .find(|i| i.self_id == 1060)
            .unwrap()
            .id;
        let buyer2_pot_id = store
            .lock()
            .unwrap()
            .character_by_id(buyer2.id)
            .unwrap()
            .items
            .iter()
            .find(|i| i.self_id == 1060)
            .unwrap()
            .id;
        rt.on_interact_with_private_store(&mut st, 2, 1, &mut out);
        rt.on_interact_with_private_store(&mut st, 3, 1, &mut out);
        out.clear();
        rt.on_private_store_sell(
            &mut st,
            2,
            Some((seller.id as i32, vec![buyer1_pot_id as i32, 1060, 1, 100])),
            &mut out,
        );
        let rev4c = st.sessions[&1].private_store.as_ref().unwrap().revision;
        assert!(rev4c > rev4b, "partial buy-store fill must bump revision ({rev4b} -> {rev4c})");
        out.clear();
        rt.on_private_store_sell(
            &mut st,
            3,
            Some((seller.id as i32, vec![buyer2_pot_id as i32, 1060, 1, 100])),
            &mut out,
        );
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(3, f) if f.len() >= 3 && f[2] == 0x25)));
        {
            let db = store.lock().unwrap();
            assert_eq!(
                db.character_by_id(seller.id)
                    .unwrap()
                    .items
                    .iter()
                    .find(|i| i.id == pot_id)
                    .unwrap()
                    .amount,
                3,
                "stale buy-store sell refusal must leave merchant potion count unchanged"
            );
            assert_eq!(
                db.character_by_id(buyer2.id)
                    .unwrap()
                    .items
                    .iter()
                    .find(|i| i.id == buyer2_pot_id)
                    .unwrap()
                    .amount,
                1,
                "stale buy-store sell refusal must leave visitor potion count unchanged"
            );
        }
        rt.on_private_store_quit_buy(&mut st, 1, &mut out);
        assert!(st.sessions[&1].private_store.is_none());
        rt.on_private_store_manage_sell(&mut st, 1, &mut out);
        rt.on_private_store_list_sell(
            &mut st,
            1,
            Some((false, vec![pot_id as i32, 2, 100])),
            &mut out,
        );
        let rev5 = st.sessions[&1].private_store.as_ref().unwrap().revision;
        assert!(rev5 > rev4c, "reopening sell after quit must stay monotonic ({rev4c} -> {rev5})");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
