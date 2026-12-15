//! Player Private Store Sell flow (`PrivateStore.js`, `PrivateStoreTrade.js`,
//! `PrivateStoreManageSell`, `PrivateStoreTitle`, `PrivateStoreListSell`,
//! `PrivateStoreBuy`, `PrivateStoreQuit`).

use std::collections::{HashMap, HashSet};

use l2_c4_protocol::economy_responses::{
    encode_private_store_list_sell, encode_private_store_manage_list_sell, PS_LIST_SELL_F64_STRIDE,
    PS_MANAGE_SELL_AVAIL_STRIDE, PS_MANAGE_SELL_CUR_STRIDE,
};
use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_change_wait_type, encode_console_text, encode_ex_storage_max_count,
    encode_private_store_msg, ConsoleParam,
};
use l2_items_core::paperdoll::is_castle_regalia;
use l2_world_data::ADENA_ITEM_ID;

use crate::data_loader::LoadedWorldData;
use crate::persistence::{ItemRecord, PrivateStoreBuyLineSpec, DEFAULT_PLAYER_WAREHOUSE_SLOTS};

use super::aoi::broadcast_to_player_and_viewers;
use super::items::refresh_actor_equipment_and_stats;
use super::*;

pub(super) const PRIVATE_STORE_NONE: u8 = 0;
pub(super) const PRIVATE_STORE_SELL: u8 = 1;
pub(super) const PRIVATE_STORE_SELL_MANAGE: u8 = 2;

const EXPAND_TRADE_SKILL_ID: i32 = 1370;
const EXPAND_WAREHOUSE_SKILL_ID: i32 = 1371;
const EXPAND_DWARVEN_CRAFT_SKILL_ID: i32 = 1368;
const EXPAND_COMMON_CRAFT_SKILL_ID: i32 = 1369;

const MAX_STORE_TITLE_CHARS: usize = 52;
const MAX_SELL_LIMIT: usize = 12;
const PRIVATE_STORE_INTERACT_RANGE: f64 = 150.0;
const PRIVATE_STORE_TRADE_RANGE: f64 = 300.0;

const AMBITION_SEAL_ID: u32 = 3870;
const BEGINNER_SOULSHOT_ID: u32 = 5789;
const BEGINNER_SPIRITSHOT_ID: u32 = 5790;
const SYSMSG_S1_S2: i32 = 614;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PrivateStoreSellItem {
    pub object_id: i64,
    pub self_id: u32,
    pub count: i64,
    pub price: i64,
    pub enchant: i16,
}

#[derive(Clone, Debug, Default)]
pub(super) struct PlayerPrivateStore {
    pub store_type: u8,
    pub title: String,
    pub package_sale: bool,
    pub revision: u64,
    pub items: Vec<PrivateStoreSellItem>,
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
    3 + i32::from(race == 4) + expand_trade_level.clamp(0, 8)
}

#[inline]
pub(super) fn buy_limit(race: i32, expand_trade_level: i32) -> i32 {
    4 + i32::from(race == 4) + expand_trade_level.clamp(0, 8)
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

#[inline]
fn is_restricted_store_item(world_data: &LoadedWorldData, item: &ItemRecord) -> bool {
    if item.amount <= 0
        || item.equipped
        || item.self_id == ADENA_ITEM_ID
        || item.self_id == AMBITION_SEAL_ID
        || is_castle_regalia(item.self_id)
        || item.self_id == BEGINNER_SOULSHOT_ID
        || item.self_id == BEGINNER_SPIRITSHOT_ID
        || item.class2 == 3
    {
        return true;
    }
    world_data
        .static_world
        .get_item_meta(item.self_id)
        .is_some_and(|m| m.kind == "Other.Quest" || m.kind == "Other.PetCollar")
}

fn send_ex_storage_max_count(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(pkt) = state.sessions.get(&conn_id).and_then(|s| {
        let actor = s.actor.as_ref()?;
        let expand_trade = skill_level(s, EXPAND_TRADE_SKILL_ID);
        let expand_wh = skill_level(s, EXPAND_WAREHOUSE_SKILL_ID);
        let expand_dwarf = skill_level(s, EXPAND_DWARVEN_CRAFT_SKILL_ID);
        let expand_common = skill_level(s, EXPAND_COMMON_CRAFT_SKILL_ID);
        Some(encode_ex_storage_max_count(
            inventory_limit(actor.race, actor.expand_inventory_level),
            DEFAULT_PLAYER_WAREHOUSE_SLOTS as i32,
            20 + expand_wh * 6,
            sell_limit(actor.race, expand_trade),
            buy_limit(actor.race, expand_trade),
            50 + expand_dwarf * 6,
            50 + expand_common * 6,
        ))
    }) else {
        return;
    };
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

fn set_posture(
    state: &mut WorldState,
    conn_id: u64,
    seated: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, changed)) = state.sessions.get_mut(&conn_id).and_then(|s| {
        let actor = s.actor.as_mut()?;
        let changed = actor.seated != seated;
        actor.seated = seated;
        Some((actor.char_id, changed))
    }) else {
        return;
    };
    if !changed {
        return;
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
    }
}

fn can_manage_store(state: &WorldState, conn_id: u64) -> bool {
    let Some(session) = state.sessions.get(&conn_id) else {
        return false;
    };
    if session.phase != ConnPhase::InWorld || session.active_enchant_item.is_some() {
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
    let params = [ConsoleParam::Text(text)];
    let pkt = encode_console_text(SYSMSG_S1_S2, &params);
    queue_send(sessions, conn_id, &pkt, outbound);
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
        if actor.private_store_type != PRIVATE_STORE_SELL
            && actor.private_store_type != PRIVATE_STORE_SELL_MANAGE
        {
            return None;
        }
        actor.private_store_type = PRIVATE_STORE_NONE;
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
            let actor = s.actor.as_mut()?;
            actor.private_store_type = PRIVATE_STORE_SELL_MANAGE;
            Some((actor.char_id, s.login_max_item_id))
        }) else {
            return;
        };

        set_posture(state, conn_id, false, outbound);
        broadcast_store_state(&self.world_data, &self.store, state, conn_id, None, outbound);

        let (package_sale, store_items) = {
            let Some(session) = state.sessions.get_mut(&conn_id) else {
                return;
            };
            let st = session.private_store.get_or_insert_with(|| PlayerPrivateStore {
                store_type: PRIVATE_STORE_SELL,
                title: String::new(),
                package_sale: false,
                revision: 0,
                items: Vec::new(),
            });
            if st.store_type != PRIVATE_STORE_SELL {
                *st = PlayerPrivateStore {
                    store_type: PRIVATE_STORE_SELL,
                    title: String::new(),
                    package_sale: false,
                    revision: 0,
                    items: Vec::new(),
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
        if store_type != PRIVATE_STORE_SELL {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let Some((char_id, truncated)) = state.sessions.get_mut(&conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = s.actor.as_ref()?;
            if actor.private_store_type != PRIVATE_STORE_SELL_MANAGE {
                return None;
            }
            let st = s.private_store.get_or_insert_with(|| PlayerPrivateStore {
                store_type: PRIVATE_STORE_SELL,
                title: String::new(),
                package_sale: false,
                revision: 0,
                items: Vec::new(),
            });
            if st.store_type != PRIVATE_STORE_SELL {
                *st = PlayerPrivateStore {
                    store_type: PRIVATE_STORE_SELL,
                    title: String::new(),
                    package_sale: false,
                    revision: 0,
                    items: Vec::new(),
                };
            }
            st.title = title.chars().take(MAX_STORE_TITLE_CHARS).collect();
            Some((actor.char_id, st.title.clone()))
        }) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        let pkt = encode_private_store_msg(char_id as i32, &truncated);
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
                    skill_level(s, EXPAND_TRADE_SKILL_ID),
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
                if is_restricted_store_item(&self.world_data, item) || qty > item.amount {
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
            let st = session.private_store.get_or_insert_with(|| PlayerPrivateStore {
                store_type: PRIVATE_STORE_SELL,
                title: String::new(),
                package_sale: false,
                revision: 0,
                items: Vec::new(),
            });
            st.store_type = PRIVATE_STORE_SELL;
            st.items = store_items;
            st.package_sale = package_sale;
            st.revision = st.revision.saturating_add(1).max(1);
            if let Some(actor) = session.actor.as_mut() {
                actor.private_store_type = PRIVATE_STORE_SELL;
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

        let Some(store) = store_opt.filter(|st| {
            seller_store_type == PRIVATE_STORE_SELL
                && (ssnap.flags & FLAG_ALIVE) != 0
                && st.store_type == PRIVATE_STORE_SELL
                && !st.items.is_empty()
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

        let revision = store.revision.max(1);
        if let Some(seller_session) = state.sessions.get_mut(&seller_conn_id) {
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
            || seller_store_type != PRIVATE_STORE_SELL
            || store.store_type != PRIVATE_STORE_SELL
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
            if amount > line.count
                || (package_sale && amount != line.count)
                || price != line.price
            {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let Some(line_total) = amount
                .checked_mul(price)
                .filter(|&v| v <= i64::from(i32::MAX))
            else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let Some(next_total) = grand_total
                .checked_add(line_total)
                .filter(|&v| v <= i64::from(i32::MAX))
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
            st.buy_items_from_live_private_store(buyer_id, seller_id, &buy_specs, buyer_max_load)
        };
        let Ok(settled) = outcome else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        let sold_out = if let Some(seller_session) = state.sessions.get_mut(&seller_conn_id) {
            if let Some(st) = seller_session.private_store.as_mut() {
                for line in &mut st.items {
                    if let Some(spec) = buy_specs.iter().find(|b| b.object_id == line.object_id) {
                        line.count = line.count.saturating_sub(spec.amount);
                    }
                }
                st.items.retain(|it| it.count > 0);
                st.items.is_empty()
            } else {
                false
            }
        } else {
            false
        };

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

        // 9. Quit sell store -> private_store_type == 0, seated == false
        let mut out_q = Vec::new();
        runtime.on_private_store_quit_sell(&mut state, seller_conn, &mut out_q);
        let actor = state.sessions.get(&seller_conn).unwrap().actor.as_ref().unwrap();
        assert_eq!(actor.private_store_type, PRIVATE_STORE_NONE);
        assert!(!actor.seated);
    }
}
