//! Player Personal Warehouse dialog, bypasses, and deposit/withdraw handlers
//! (`NpcTalk` warehouse greeting, `NpcBypasses/Warehouse.js`, `PersonalWarehouse.js`).

use std::collections::HashSet;
use std::fmt::Write as _;
use std::sync::OnceLock;

use l2_c4_protocol::economy_responses::{
    encode_package_sendable_list, encode_package_to_list, encode_ware_house_deposit_list,
    encode_ware_house_withdrawal_list, WAREHOUSE_ITEM_F64_STRIDE,
};
use l2_c4_protocol::game_responses::{encode_action_failed, encode_console_text};
use l2_items_core::eligibility::{
    can_deposit_item as can_deposit_item_core,
    is_warehouse_npc_talk as is_warehouse_npc_talk_core,
    WAREHOUSE_INTERACTION_RADIUS,
};
use l2_quest_core::{mid_quest, registry::disabled_reason, scripted, second_prof};
use l2_world_data::ADENA_ITEM_ID;

use crate::data_loader::LoadedWorldData;
use crate::persistence::{
    ItemRecord, WarehouseError, WarehouseLineSpec, FREIGHT_DEPOSIT_FEE_PER_SLOT,
    MAX_WAREHOUSE_LINES, WAREHOUSE_DEPOSIT_FEE_PER_SLOT,
};
use crate::warehouse_limits::{
    effective_personal_warehouse_capacity, CLAN_WAREHOUSE_SHARED_CAPACITY, EXPAND_STORAGE_SKILL_ID,
};

use super::items::refresh_actor_equipment_and_stats;
use super::npc_dialog::send_npc_html;
use super::*;

const SYSMSG_INVENTORY_FULL: i32 = 129;
const SYSMSG_NOT_ENOUGH_ADENA: i32 = 279;
const SYSMSG_WEIGHT_LIMIT: i32 = 422;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WarehouseMode {
    Deposit,
    Withdraw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WarehouseScope {
    Personal,
    Clan { clan_id: i64 },
    FreightSelect,
    Freight { target_char_id: i64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ActiveWarehouse {
    pub scope: WarehouseScope,
    pub mode: WarehouseMode,
}

/// Returns `true` when the NPC uses the generic warehouse greeting (`NpcTalk.js::WAREHOUSE_TITLE`).
#[inline]
pub(super) fn is_warehouse_npc_talk(npc_self_id: u32, title: &str) -> bool {
    is_warehouse_npc_talk_core(npc_self_id, title)
}

/// Returns `true` when the NPC title designates a C4 Warehouse Freightman.
#[inline]
pub(super) fn is_freightman_npc_talk(title: &str) -> bool {
    let t = title.trim();
    t.eq_ignore_ascii_case("Warehouse Freightman") || t.eq_ignore_ascii_case("Freightman")
}

fn extra_quest_npcs() -> &'static HashSet<i32> {
    static NPCS: OnceLock<HashSet<i32>> = OnceLock::new();
    NPCS.get_or_init(|| {
        let mut set = HashSet::new();
        for id in scripted::all_ids() {
            if disabled_reason(id).is_none() {
                if let Some(m) = scripted::meta(id) {
                    set.extend(m.npcs.iter().copied());
                }
            }
        }
        for id in mid_quest::all_ids() {
            if disabled_reason(id).is_none() {
                if let Some(m) = mid_quest::meta(id) {
                    set.extend(m.npcs.iter().copied());
                }
            }
        }
        for id in second_prof::all_ids() {
            if disabled_reason(id).is_none() {
                if let Some(m) = second_prof::meta(id) {
                    set.extend(m.npcs.iter().copied());
                }
            }
        }
        set
    })
}

/// Sends the Personal (and, when `has_clan`, Clan) Warehouse NPC greeting HTML + `ActionFailed` (`NpcTalk.js`).
pub(super) fn show_warehouse_talk(
    sessions: &mut HashMap<u64, ConnSession>,
    conn_id: u64,
    npc_object_id: u32,
    npc_self_id: u32,
    quest_link: bool,
    has_clan: bool,
    is_freightman: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let show_quest = quest_link
        || i32::try_from(npc_self_id).is_ok_and(|id| extra_quest_npcs().contains(&id));
    let mut html = String::from(
        "<html><body><center><br>Personal Warehouse<br><br>\
         <a action=\"bypass -h warehouse deposit\">Deposit item</a><br>\
         <a action=\"bypass -h warehouse withdraw\">Withdraw item</a>",
    );
    if has_clan {
        html.push_str(
            "<br><br>Clan Warehouse<br><br>\
             <a action=\"bypass -h warehouse clan-deposit\">Deposit item</a><br>\
             <a action=\"bypass -h warehouse clan-withdraw\">Withdraw item</a>",
        );
    }
    if is_freightman {
        html.push_str(
            "<br><br>Freight<br><br>\
             <a action=\"bypass -h warehouse freight-deposit\">Deposit Freight</a><br>\
             <a action=\"bypass -h warehouse freight-withdraw\">Withdraw Freight</a>",
        );
    }
    if show_quest {
        let _ = write!(
            &mut html,
            "<br><a action=\"bypass -h html {npc_self_id}-quest\">Quest</a><br>"
        );
    }
    html.push_str("</center></body></html>");
    send_npc_html(sessions, conn_id, npc_object_id, &html, outbound);
}

#[inline]
fn total_adena_of(items: &[ItemRecord]) -> i64 {
    items
        .iter()
        .filter(|it| it.self_id == ADENA_ITEM_ID && !it.equipped && it.amount > 0)
        .map(|it| it.amount)
        .fold(0i64, i64::saturating_add)
}

/// Mirrors `WarehouseItemRules.js::canDeposit(item)`.
#[inline]
pub(super) fn can_deposit_item(world_data: &LoadedWorldData, item: &ItemRecord) -> bool {
    let kind = world_data
        .static_world
        .get_item_meta(item.self_id)
        .map(|m| m.kind.as_str());
    can_deposit_item_core(
        item.self_id,
        item.amount,
        item.equipped,
        i32::from(item.class2),
        kind,
        false,
    ) && !super::olympiad::is_noblesse_tiara(item.self_id)
        && !super::olympiad::is_hero_circlet(item.self_id)
}

#[inline]
fn item_is_stackable(world_data: &LoadedWorldData, self_id: u32) -> bool {
    world_data
        .item_wire
        .get(&self_id)
        .is_some_and(|w| w.stackable)
}

fn pack_warehouse_rows(items: &[ItemRecord]) -> Vec<f64> {
    let mut rows = Vec::with_capacity(items.len() * WAREHOUSE_ITEM_F64_STRIDE);
    for it in items {
        rows.push(f64::from(it.class1));
        rows.push(it.id as f64);
        rows.push(f64::from(it.self_id));
        rows.push(it.amount as f64);
        rows.push(f64::from(it.class2));
        rows.push(item_body_part(it));
        rows.push(f64::from(it.enchant));
    }
    rows
}

fn sorted_deposit_items<'a>(
    world_data: &LoadedWorldData,
    state: &WorldState,
    store: &crate::persistence::WorldStore,
    char_id: i64,
    items: &'a [ItemRecord],
    login_max_item_id: i64,
) -> Vec<&'a ItemRecord> {
    let mut out: Vec<&ItemRecord> = items
        .iter()
        .filter(|it| {
            can_deposit_item(world_data, it)
                && !super::summon::is_pet_control_item_locked(state, store, char_id, it.id)
        })
        .collect();
    out.sort_by_key(|it| {
        if it.id <= login_max_item_id {
            (0u8, it.self_id, it.id)
        } else {
            (1u8, 0u32, it.id)
        }
    });
    out
}

/// C4 cross-character Freight eligibility: personal-warehouse predicate plus
/// tradability checks excluding drop-restricted items (`5789`, `5790`, `3870`,
/// castle regalia) and Hero weapons (`6611..=6621`).
#[inline]
pub(super) fn can_freight_item(world_data: &LoadedWorldData, item: &ItemRecord) -> bool {
    can_deposit_item(world_data, item)
        && !l2_items_core::paperdoll::is_drop_restricted(item.self_id)
        && !super::olympiad::is_hero_weapon_untradeable(item.self_id)
        && !super::olympiad::is_hero_circlet(item.self_id)
}

fn sorted_freight_items<'a>(
    world_data: &LoadedWorldData,
    state: &WorldState,
    store: &WorldStore,
    char_id: i64,
    items: &'a [ItemRecord],
    login_max_item_id: i64,
) -> Vec<&'a ItemRecord> {
    let mut out: Vec<&ItemRecord> = items
        .iter()
        .filter(|it| {
            can_freight_item(world_data, it)
                && !super::summon::is_pet_control_item_locked(state, store, char_id, it.id)
        })
        .collect();
    out.sort_by_key(|it| {
        if it.id <= login_max_item_id {
            (0u8, it.self_id, it.id)
        } else {
            (1u8, 0u32, it.id)
        }
    });
    out
}

/// Validates player state and distance to the active talked NPC.
fn active_warehouse_talk_npc(state: &WorldState, conn_id: u64) -> Option<(u32, &str)> {
    let (player_id, active_talk) = state.sessions.get(&conn_id).and_then(|s| {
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
        Some((actor.char_id as u32, s.active_npc_talk.as_ref()?))
    })?;
    let psnap = state.hot_world.get_entity(player_id)?;
    if (psnap.flags & FLAG_ALIVE) == 0 {
        return None;
    }
    let npc = state.npc_world.npcs.get(&active_talk.object_id)?;
    if npc.dead || npc.template.self_id != active_talk.self_id {
        return None;
    }
    let nsnap = state.hot_world.get_entity(active_talk.object_id)?;
    let dx = f64::from(psnap.x) - f64::from(nsnap.x);
    let dy = f64::from(psnap.y) - f64::from(nsnap.y);
    ((dx * dx + dy * dy) <= (WAREHOUSE_INTERACTION_RADIUS * WAREHOUSE_INTERACTION_RADIUS))
        .then_some((npc.template.self_id, npc.template.title.as_str()))
}

/// Returns the clan hall ID managed by `npc_self_id`, if it is a Clan Hall Manager.
#[inline]
fn clan_hall_id_for_manager(world_data: &LoadedWorldData, npc_self_id: u32) -> Option<i64> {
    world_data
        .clan_halls
        .iter()
        .find(|h| h.manager_ids.contains(&npc_self_id))
        .map(|h| h.id)
}

/// Returns `true` when the active talk NPC is a regular C4 warehouse keeper/chief/freightman
/// (explicitly excluding all 30 Clan Hall Managers so personal warehouse/freight never open there).
fn is_warehouse_npc(world_data: &LoadedWorldData, state: &WorldState, conn_id: u64) -> bool {
    active_warehouse_talk_npc(state, conn_id).is_some_and(|(self_id, title)| {
        clan_hall_id_for_manager(world_data, self_id).is_none()
            && is_warehouse_npc_talk(self_id, title)
    })
}

/// Returns `true` when the active talk NPC is a Clan Hall Manager within warehouse range.
fn is_clan_hall_manager_in_range(
    world_data: &LoadedWorldData,
    state: &WorldState,
    conn_id: u64,
) -> bool {
    active_warehouse_talk_npc(state, conn_id)
        .is_some_and(|(self_id, _)| clan_hall_id_for_manager(world_data, self_id).is_some())
}

/// Returns `true` when `clan_id` currently owns the clan hall managed by the active talked NPC.
fn ch_manager_clan_warehouse_allowed(
    world_data: &LoadedWorldData,
    store: &WorldStore,
    state: &WorldState,
    conn_id: u64,
    clan_id: i64,
) -> bool {
    if clan_id <= 0 {
        return false;
    }
    let Some((self_id, _)) = active_warehouse_talk_npc(state, conn_id) else {
        return false;
    };
    let Some(hall_id) = clan_hall_id_for_manager(world_data, self_id) else {
        return false;
    };
    store
        .clan_hall_by_id(hall_id)
        .is_some_and(|row| row.owner_clan_id == clan_id)
}

fn is_freightman_npc(world_data: &LoadedWorldData, state: &WorldState, conn_id: u64) -> bool {
    if !is_warehouse_npc(world_data, state, conn_id) {
        return false;
    }
    state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.active_npc_talk.as_ref())
        .and_then(|t| state.npc_world.npcs.get(&t.object_id))
        .is_some_and(|npc| is_freightman_npc_talk(&npc.template.title))
}

/// Handles `bypass -h warehouse <deposit|withdraw>` (`NpcBypasses/Warehouse.js`).
pub(super) fn handle_bypass_warehouse(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let mode = parts.get(1).copied().unwrap_or("");
    let is_regular_wh = is_warehouse_npc(&runtime.world_data, state, conn_id);
    let is_clan_mode = matches!(mode, "clan-deposit" | "clan-withdraw");
    if !is_regular_wh
        && !(is_clan_mode && is_clan_hall_manager_in_range(&runtime.world_data, state, conn_id))
    {
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.active_warehouse = None;
        }
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let wh_npc_obj = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.active_npc_talk.as_ref())
        .map_or(0, |t| t.object_id);
    if super::teleport::refuse_karma_town_service(
        &runtime.world_data,
        state,
        conn_id,
        wh_npc_obj,
        outbound,
    ) {
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.active_warehouse = None;
        }
        return;
    }

    let Some((char_id, username, login_max_item_id)) =
        state.sessions.get_mut(&conn_id).and_then(|s| {
            let actor = s.actor.as_ref()?;
            let username = s.username.clone()?;
            s.active_npc_shop = None;
            s.active_npc_sell_shop = None;
            Some((actor.char_id, username, s.login_max_item_id))
        })
    else {
        return;
    };

    match mode {
        "deposit" => {
            let (adena, deposit_items) = {
                let Ok(st) = runtime.store.lock() else {
                    return;
                };
                let Some(ch) = st.character_by_id(char_id) else {
                    return;
                };
                let adena = total_adena_of(&ch.items);
                let sorted = sorted_deposit_items(
                    &runtime.world_data,
                    state,
                    &st,
                    char_id,
                    &ch.items,
                    login_max_item_id,
                )
                .into_iter()
                .cloned()
                .collect::<Vec<_>>();
                (adena, sorted)
            };
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.active_warehouse = Some(ActiveWarehouse {
                    scope: WarehouseScope::Personal,
                    mode: WarehouseMode::Deposit,
                });
            }
            let mut rows = Vec::with_capacity(deposit_items.len() * WAREHOUSE_ITEM_F64_STRIDE);
            for it in deposit_items {
                rows.push(f64::from(it.class1));
                rows.push(it.id as f64);
                rows.push(f64::from(it.self_id));
                rows.push(it.amount as f64);
                rows.push(f64::from(it.class2));
                rows.push(item_body_part(&it));
                rows.push(f64::from(it.enchant));
            }
            let list_pkt = encode_ware_house_deposit_list(
                1,
                adena.clamp(0, i64::from(i32::MAX)) as i32,
                &rows,
            );
            let fail_pkt = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &list_pkt, outbound);
            queue_send(&mut state.sessions, conn_id, &fail_pkt, outbound);
        }
        "withdraw" => {
            let (adena, wh_items) = {
                let Ok(st) = runtime.store.lock() else {
                    return;
                };
                let Some(ch) = st.character_by_id(char_id) else {
                    return;
                };
                let Ok(wh) = st.fetch_account_warehouse_items(char_id, &username) else {
                    if let Some(session) = state.sessions.get_mut(&conn_id) {
                        session.active_warehouse = None;
                    }
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                };
                (total_adena_of(&ch.items), wh)
            };
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.active_warehouse = Some(ActiveWarehouse {
                    scope: WarehouseScope::Personal,
                    mode: WarehouseMode::Withdraw,
                });
            }
            let rows = pack_warehouse_rows(&wh_items);
            let list_pkt = encode_ware_house_withdrawal_list(
                1,
                adena.clamp(0, i64::from(i32::MAX)) as i32,
                &rows,
            );
            let fail_pkt = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &list_pkt, outbound);
            queue_send(&mut state.sessions, conn_id, &fail_pkt, outbound);
        }
        "clan-deposit" => {
            let Some(clan_id) = state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.actor.as_ref())
                .map(|a| a.clan_id)
                .filter(|&cid| cid > 0)
            else {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.active_warehouse = None;
                }
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let result = {
                let Ok(st) = runtime.store.lock() else {
                    return;
                };
                if !is_regular_wh
                    && !ch_manager_clan_warehouse_allowed(
                        &runtime.world_data,
                        &st,
                        state,
                        conn_id,
                        clan_id,
                    )
                {
                    None
                } else if let Some(ch) = st.character_by_id(char_id) {
                    if st.fetch_clan_warehouse_items(char_id, clan_id).is_err() {
                        None
                    } else {
                        let adena = total_adena_of(&ch.items);
                        let sorted = sorted_deposit_items(
                            &runtime.world_data,
                            state,
                            &st,
                            char_id,
                            &ch.items,
                            login_max_item_id,
                        )
                        .into_iter()
                        .cloned()
                        .collect::<Vec<_>>();
                        Some((adena, sorted))
                    }
                } else {
                    return;
                }
            };
            let Some((adena, deposit_items)) = result else {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.active_warehouse = None;
                }
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.active_warehouse = Some(ActiveWarehouse {
                    scope: WarehouseScope::Clan { clan_id },
                    mode: WarehouseMode::Deposit,
                });
            }
            let rows = pack_warehouse_rows(&deposit_items);
            let list_pkt = encode_ware_house_deposit_list(
                2,
                adena.clamp(0, i64::from(i32::MAX)) as i32,
                &rows,
            );
            let fail_pkt = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &list_pkt, outbound);
            queue_send(&mut state.sessions, conn_id, &fail_pkt, outbound);
        }
        "clan-withdraw" => {
            let Some(clan_id) = state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.actor.as_ref())
                .map(|a| a.clan_id)
                .filter(|&cid| cid > 0)
            else {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.active_warehouse = None;
                }
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let result = {
                let Ok(st) = runtime.store.lock() else {
                    return;
                };
                if !is_regular_wh
                    && !ch_manager_clan_warehouse_allowed(
                        &runtime.world_data,
                        &st,
                        state,
                        conn_id,
                        clan_id,
                    )
                {
                    None
                } else if let Some(ch) = st.character_by_id(char_id) {
                    st.fetch_clan_warehouse_items(char_id, clan_id)
                        .ok()
                        .map(|wh| (total_adena_of(&ch.items), wh))
                } else {
                    return;
                }
            };
            let Some((adena, wh_items)) = result else {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.active_warehouse = None;
                }
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.active_warehouse = Some(ActiveWarehouse {
                    scope: WarehouseScope::Clan { clan_id },
                    mode: WarehouseMode::Withdraw,
                });
            }
            let rows = pack_warehouse_rows(&wh_items);
            let list_pkt = encode_ware_house_withdrawal_list(
                2,
                adena.clamp(0, i64::from(i32::MAX)) as i32,
                &rows,
            );
            let fail_pkt = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &list_pkt, outbound);
            queue_send(&mut state.sessions, conn_id, &fail_pkt, outbound);
        }
        "freight-deposit" => {
            if !is_freightman_npc(&runtime.world_data, state, conn_id) {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.active_warehouse = None;
                }
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let recipients = {
                let Ok(st) = runtime.store.lock() else {
                    return;
                };
                match st.fetch_account_freight_recipients(char_id, &username) {
                    Ok(rows) => rows,
                    Err(_) => {
                        if let Some(session) = state.sessions.get_mut(&conn_id) {
                            session.active_warehouse = None;
                        }
                        let fail = encode_action_failed();
                        queue_send(&mut state.sessions, conn_id, &fail, outbound);
                        return;
                    }
                }
            };
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.active_warehouse = Some(ActiveWarehouse {
                    scope: WarehouseScope::FreightSelect,
                    mode: WarehouseMode::Deposit,
                });
            }
            let wire_rows: Vec<(i32, &str)> = recipients
                .iter()
                .filter_map(|(id, name)| i32::try_from(*id).ok().map(|cid| (cid, name.as_str())))
                .collect();
            let pkt = encode_package_to_list(&wire_rows);
            let fail_pkt = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            queue_send(&mut state.sessions, conn_id, &fail_pkt, outbound);
        }
        "freight-withdraw" => {
            if !is_freightman_npc(&runtime.world_data, state, conn_id) {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.active_warehouse = None;
                }
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let (adena, wh_items) = {
                let Ok(st) = runtime.store.lock() else {
                    return;
                };
                let Some(ch) = st.character_by_id(char_id) else {
                    return;
                };
                let Ok(wh) = st.fetch_freight_items(char_id, &username) else {
                    if let Some(session) = state.sessions.get_mut(&conn_id) {
                        session.active_warehouse = None;
                    }
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                };
                (total_adena_of(&ch.items), wh)
            };
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.active_warehouse = Some(ActiveWarehouse {
                    scope: WarehouseScope::Freight {
                        target_char_id: char_id,
                    },
                    mode: WarehouseMode::Withdraw,
                });
            }
            let rows = pack_warehouse_rows(&wh_items);
            let list_pkt = encode_ware_house_withdrawal_list(
                4,
                adena.clamp(0, i64::from(i32::MAX)) as i32,
                &rows,
            );
            let fail_pkt = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &list_pkt, outbound);
            queue_send(&mut state.sessions, conn_id, &fail_pkt, outbound);
        }
        _ => {
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.active_warehouse = None;
            }
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        }
    }
}

/// Handles canonical C4 freight bypass `bypass -h package_deposit` via the Freightman deposit flow.
pub(super) fn handle_bypass_package_deposit(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    _parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    handle_bypass_warehouse(runtime, state, conn_id, &["warehouse", "freight-deposit"], outbound);
}

/// Handles canonical C4 freight bypass `bypass -h package_withdraw` via the Freightman withdraw flow.
pub(super) fn handle_bypass_package_withdraw(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    _parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    handle_bypass_warehouse(runtime, state, conn_id, &["warehouse", "freight-withdraw"], outbound);
}

impl GameRuntime {
    /// Handles `SendWareHouseDepositList` / `WarehouseDeposit` (opcode `0x31`).
    pub(super) fn on_warehouse_deposit(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        pairs_flat_opt: Option<Vec<i32>>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let legacy_warehouse_slots = state.sim.config.player_warehouse_slots;
        let Some((char_id, username, active_wh, race, expand_storage_level)) =
            state.sessions.get(&conn_id).and_then(|s| {
                if s.phase != ConnPhase::InWorld {
                    return None;
                }
                let actor = s.actor.as_ref()?;
                let username = s.username.as_ref()?.clone();
                let expand_storage_level = s
                    .known_skills
                    .get(&EXPAND_STORAGE_SKILL_ID)
                    .map_or(0, |&(level, _)| level);
                Some((
                    actor.char_id,
                    username,
                    s.active_warehouse,
                    actor.race,
                    expand_storage_level,
                ))
            })
        else {
            return;
        };

        let Some(pairs_flat) = pairs_flat_opt else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let is_regular_wh = is_warehouse_npc(&self.world_data, state, conn_id);
        let deposit_npc_ok = match active_wh.map(|w| w.scope) {
            Some(WarehouseScope::Personal) => is_regular_wh,
            Some(WarehouseScope::Clan { .. }) => {
                is_regular_wh || is_clan_hall_manager_in_range(&self.world_data, state, conn_id)
            }
            _ => false,
        };
        if active_wh.map(|w| w.mode) != Some(WarehouseMode::Deposit)
            || !deposit_npc_ok
            || pairs_flat.len() % 2 != 0
            || pairs_flat.len() / 2 > MAX_WAREHOUSE_LINES
        {
            if !deposit_npc_ok
                && !matches!(
                    active_wh.map(|w| w.scope),
                    Some(WarehouseScope::Freight { .. })
                )
            {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.active_warehouse = None;
                }
            }
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let wh_npc_obj = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.active_npc_talk.as_ref())
            .map_or(0, |t| t.object_id);
        if super::teleport::refuse_karma_town_service(
            &self.world_data,
            state,
            conn_id,
            wh_npc_obj,
            outbound,
        ) {
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.active_warehouse = None;
            }
            return;
        }

        let count = pairs_flat.len() / 2;
        let outcome: Result<(), WarehouseError> = {
            let Ok(mut st) = self.store.lock() else {
                return;
            };
            let Some(ch) = st.character_by_id(char_id) else {
                return;
            };

            let mut seen = HashSet::with_capacity(count);
            let mut lines = Vec::with_capacity(count);
            let mut valid = true;
            for pair in pairs_flat.chunks_exact(2) {
                let item_id = i64::from(pair[0]);
                let amount = i64::from(pair[1]);
                if item_id <= 0 || amount <= 0 || !seen.insert(item_id) {
                    valid = false;
                    break;
                }
                let Some(item) = ch.items.iter().find(|it| it.id == item_id) else {
                    valid = false;
                    break;
                };
                if !can_deposit_item(&self.world_data, item)
                    || amount > item.amount
                    || super::summon::is_pet_control_item_locked(state, &st, char_id, item_id)
                    || super::olympiad::is_hero_weapon_untradeable(item.self_id)
                    || super::olympiad::is_hero_circlet(item.self_id)
                {
                    valid = false;
                    break;
                }
                let stackable = item_is_stackable(&self.world_data, item.self_id);
                if !stackable && amount != 1 {
                    valid = false;
                    break;
                }
                lines.push(WarehouseLineSpec {
                    item_id,
                    self_id: item.self_id,
                    amount,
                    stackable,
                });
            }

            if !valid {
                Err(WarehouseError::InvalidTransfer)
            } else {
                match active_wh.map(|w| w.scope) {
                    Some(WarehouseScope::Clan { clan_id }) => {
                        if !is_regular_wh
                            && !ch_manager_clan_warehouse_allowed(
                                &self.world_data,
                                &st,
                                state,
                                conn_id,
                                clan_id,
                            )
                        {
                            Err(WarehouseError::OwnerChanged)
                        } else {
                        let now_ms = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_millis() as i64;
                        st.clan_warehouse_deposit_for_game(
                            char_id,
                            clan_id,
                            &lines,
                            CLAN_WAREHOUSE_SHARED_CAPACITY,
                            WAREHOUSE_DEPOSIT_FEE_PER_SLOT,
                            now_ms,
                            state.sim.config.bot_population.enabled,
                        )
                        .map(|_| ())
                }
                    }
                    Some(WarehouseScope::Personal) => {
                        let player_wh_capacity = effective_personal_warehouse_capacity(
                            race,
                            expand_storage_level,
                            legacy_warehouse_slots,
                        );
                        st.warehouse_deposit_batch(
                            char_id,
                            &username,
                            &lines,
                            player_wh_capacity,
                            WAREHOUSE_DEPOSIT_FEE_PER_SLOT,
                        )
                        .map(|_| ())
                    }
                    Some(WarehouseScope::FreightSelect)
                    | Some(WarehouseScope::Freight { .. })
                    | None => Err(WarehouseError::InvalidTransfer),
                }
            }
        };

        match outcome {
            Ok(()) => {
                #[cfg(feature = "bots")]
                if let Some(WarehouseScope::Clan { clan_id }) = active_wh.map(|w| w.scope) {
                    super::bots::living_world::deposits::deposited(
                        &self.world_data, &self.store, state, clan_id, outbound,
                    );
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
            Err(WarehouseError::NotEnoughAdena) => {
                let msg = encode_console_text(SYSMSG_NOT_ENOUGH_ADENA, &[]);
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
            Err(WarehouseError::OwnerChanged) => {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.active_warehouse = None;
                }
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
            Err(_) => {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
        }
    }

    /// Handles `SendWareHouseWithDrawList` / `WarehouseWithdraw` (opcode `0x32`).
    pub(super) fn on_warehouse_withdraw(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        pairs_flat_opt: Option<Vec<i32>>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, username, max_load, active_wh)) =
            state.sessions.get(&conn_id).and_then(|s| {
                if s.phase != ConnPhase::InWorld {
                    return None;
                }
                let actor = s.actor.as_ref()?;
                let username = s.username.as_ref()?.clone();
                Some((actor.char_id, username, actor.max_load, s.active_warehouse))
            })
        else {
            return;
        };

        let Some(pairs_flat) = pairs_flat_opt else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let is_regular_wh = is_warehouse_npc(&self.world_data, state, conn_id);
        let withdraw_npc_ok = match active_wh.map(|w| w.scope) {
            Some(WarehouseScope::Personal) => is_regular_wh,
            Some(WarehouseScope::Freight { .. }) => {
                is_freightman_npc(&self.world_data, state, conn_id)
            }
            Some(WarehouseScope::Clan { .. }) => {
                is_regular_wh || is_clan_hall_manager_in_range(&self.world_data, state, conn_id)
            }
            _ => false,
        };
        if active_wh.map(|w| w.mode) != Some(WarehouseMode::Withdraw)
            || !withdraw_npc_ok
            || pairs_flat.len() % 2 != 0
            || pairs_flat.len() / 2 > MAX_WAREHOUSE_LINES
        {
            if !withdraw_npc_ok {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.active_warehouse = None;
                }
            }
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let wh_npc_obj = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.active_npc_talk.as_ref())
            .map_or(0, |t| t.object_id);
        if super::teleport::refuse_karma_town_service(
            &self.world_data,
            state,
            conn_id,
            wh_npc_obj,
            outbound,
        ) {
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.active_warehouse = None;
            }
            return;
        }

        let count = pairs_flat.len() / 2;
        let outcome: Result<Vec<ItemRecord>, WarehouseError> = {
            let Ok(mut st) = self.store.lock() else {
                return;
            };
            let current_wh = match active_wh.map(|w| w.scope) {
                Some(WarehouseScope::Clan { clan_id }) => {
                    if !is_regular_wh
                        && !ch_manager_clan_warehouse_allowed(
                            &self.world_data,
                            &st,
                            state,
                            conn_id,
                            clan_id,
                        )
                    {
                        Err(WarehouseError::OwnerChanged)
                    } else {
                        st.fetch_clan_warehouse_items(char_id, clan_id)
                    }
                }
                Some(WarehouseScope::Personal) => {
                    st.fetch_account_warehouse_items(char_id, &username)
                }
                Some(WarehouseScope::Freight { target_char_id })
                    if target_char_id == char_id
                        && is_freightman_npc(&self.world_data, state, conn_id) =>
                {
                    st.fetch_freight_items(char_id, &username)
                }
                Some(WarehouseScope::FreightSelect)
                | Some(WarehouseScope::Freight { .. })
                | None => Err(WarehouseError::InvalidTransfer),
            };
            match current_wh {
                Err(err) => Err(err),
                Ok(wh_items) => {
                    let mut seen = HashSet::with_capacity(count);
                    let mut lines = Vec::with_capacity(count);
                    let mut valid = true;
                    for pair in pairs_flat.chunks_exact(2) {
                        let item_id = i64::from(pair[0]);
                        let amount = i64::from(pair[1]);
                        if item_id <= 0 || amount <= 0 || !seen.insert(item_id) {
                            valid = false;
                            break;
                        }
                        let Some(item) = wh_items.iter().find(|it| it.id == item_id) else {
                            valid = false;
                            break;
                        };
                        // Do not pass warehouse row IDs into `is_pet_control_item_locked`:
                        // `account_warehouse_items.id` and `clan_warehouse_items.id` live in
                        // independent AUTOINCREMENT spaces from `items.id`, so calling it
                        // here can collide with a summoned/dead pet's inventory row ID.
                        if amount > item.amount {
                            valid = false;
                            break;
                        }
                        let stackable = item_is_stackable(&self.world_data, item.self_id);
                        if !stackable && amount != 1 {
                            valid = false;
                            break;
                        }
                        lines.push(WarehouseLineSpec {
                            item_id,
                            self_id: item.self_id,
                            amount,
                            stackable,
                        });
                    }
                    if !valid {
                        Err(WarehouseError::InvalidTransfer)
                    } else {
                        match active_wh.map(|w| w.scope) {
                            Some(WarehouseScope::Clan { clan_id }) => {
                                let now_ms = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_millis() as i64;
                                st.clan_warehouse_withdraw_batch(
                                    char_id,
                                    clan_id,
                                    &lines,
                                    max_load,
                                    now_ms,
                                )
                            }
                            Some(WarehouseScope::Personal) => {
                                st.warehouse_withdraw_batch(char_id, &username, &lines, max_load)
                            }
                            Some(WarehouseScope::Freight { target_char_id })
                                if target_char_id == char_id
                                    && is_freightman_npc(&self.world_data, state, conn_id) =>
                            {
                                st.freight_withdraw_batch(char_id, &username, &lines, max_load)
                            }
                            Some(WarehouseScope::FreightSelect)
                            | Some(WarehouseScope::Freight { .. })
                            | None => Err(WarehouseError::InvalidTransfer),
                        }
                    }
                }
            }
        };

        match outcome {
            Ok(remaining_wh) => {
                let updated = refresh_actor_equipment_and_stats(
                    &self.world_data,
                    &self.store,
                    state,
                    conn_id,
                    false,
                    false,
                    false,
                    outbound,
                );
                if let Some((ch, view)) = updated {
                    let su_pkt = build_self_vitals_and_load_status_update(
                        ch.id as i32,
                        ch.hp,
                        ch.max_hp,
                        ch.mp,
                        ch.max_mp,
                        ch.cp,
                        ch.max_cp,
                        view.cur_load,
                        view.max_load,
                    );
                    let items_pkt = build_items_list_sorted_packet(false, &ch.items);
                    queue_send(&mut state.sessions, conn_id, &su_pkt, outbound);
                    queue_send(&mut state.sessions, conn_id, &items_pkt, outbound);
                    if state
                        .sessions
                        .get(&conn_id)
                        .is_some_and(|s| s.active_warehouse == active_wh)
                    {
                        let adena = total_adena_of(&ch.items);
                        let rows = pack_warehouse_rows(&remaining_wh);
                        let wh_type = match active_wh.map(|w| w.scope) {
                            Some(WarehouseScope::Clan { .. }) => 2,
                            Some(WarehouseScope::Freight { .. }) => 4,
                            _ => 1,
                        };
                        let wh_pkt = encode_ware_house_withdrawal_list(
                            wh_type,
                            adena.clamp(0, i64::from(i32::MAX)) as i32,
                            &rows,
                        );
                        queue_send(&mut state.sessions, conn_id, &wh_pkt, outbound);
                    }
                }
            }
            Err(WarehouseError::InventoryFull) => {
                let msg = encode_console_text(SYSMSG_INVENTORY_FULL, &[]);
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
            Err(WarehouseError::WeightLimit) => {
                let msg = encode_console_text(SYSMSG_WEIGHT_LIMIT, &[]);
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
            Err(WarehouseError::OwnerChanged) => {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.active_warehouse = None;
                }
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
            Err(_) => {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
        }
    }

    /// Handles C4 `RequestPackageSendableItemList` (opcode `0x9e`).
    pub(super) fn on_request_package_sendable_item_list(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        object_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, username, active_wh, login_max_item_id)) =
            state.sessions.get(&conn_id).and_then(|s| {
                if s.phase != ConnPhase::InWorld {
                    return None;
                }
                let actor = s.actor.as_ref()?;
                let username = s.username.as_ref()?.clone();
                Some((
                    actor.char_id,
                    username,
                    s.active_warehouse,
                    s.login_max_item_id,
                ))
            })
        else {
            return;
        };

        let in_freight_deposit = matches!(
            active_wh,
            Some(ActiveWarehouse {
                scope: WarehouseScope::FreightSelect | WarehouseScope::Freight { .. },
                mode: WarehouseMode::Deposit,
            })
        );
        let target_char_id = i64::from(object_id);
        if !in_freight_deposit
            || !is_freightman_npc(&self.world_data, state, conn_id)
            || target_char_id <= 0
            || target_char_id == char_id
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let npc_obj = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.active_npc_talk.as_ref())
            .map_or(0, |t| t.object_id);
        if super::teleport::refuse_karma_town_service(
            &self.world_data,
            state,
            conn_id,
            npc_obj,
            outbound,
        ) {
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.active_warehouse = None;
            }
            return;
        }

        let res = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            let recipients = match st.fetch_account_freight_recipients(char_id, &username) {
                Ok(rows) => rows,
                Err(_) => {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
            };
            if !recipients.iter().any(|(id, _)| *id == target_char_id) {
                None
            } else {
                st.character_by_id(char_id).map(|ch| {
                    let adena = total_adena_of(&ch.items);
                    let sorted = sorted_freight_items(
                        &self.world_data,
                        state,
                        &st,
                        char_id,
                        &ch.items,
                        login_max_item_id,
                    )
                    .into_iter()
                    .cloned()
                    .collect::<Vec<_>>();
                    (adena, sorted)
                })
            }
        };

        let Some((adena, deposit_items)) = res else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.active_warehouse = Some(ActiveWarehouse {
                scope: WarehouseScope::Freight { target_char_id },
                mode: WarehouseMode::Deposit,
            });
        }
        let rows = pack_warehouse_rows(&deposit_items);
        let pkt = encode_package_sendable_list(
            object_id,
            adena.clamp(0, i64::from(i32::MAX)) as i32,
            &rows,
        );
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
    }

    /// Handles C4 `RequestPackageSend` (opcode `0x9f`).
    pub(super) fn on_request_package_send(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        parsed_opt: Option<(i32, Vec<i32>)>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, username, active_wh)) = state.sessions.get(&conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = s.actor.as_ref()?;
            let username = s.username.as_ref()?.clone();
            Some((actor.char_id, username, s.active_warehouse))
        }) else {
            return;
        };

        let Some((req_target, pairs_flat)) = parsed_opt else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let target_char_id = match active_wh {
            Some(ActiveWarehouse {
                scope: WarehouseScope::Freight { target_char_id },
                mode: WarehouseMode::Deposit,
            }) if target_char_id == i64::from(req_target) && target_char_id != char_id => {
                target_char_id
            }
            _ => {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
        };
        if !is_freightman_npc(&self.world_data, state, conn_id)
            || pairs_flat.is_empty()
            || pairs_flat.len() % 2 != 0
            || pairs_flat.len() / 2 > MAX_WAREHOUSE_LINES
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let npc_obj = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.active_npc_talk.as_ref())
            .map_or(0, |t| t.object_id);
        if super::teleport::refuse_karma_town_service(
            &self.world_data,
            state,
            conn_id,
            npc_obj,
            outbound,
        ) {
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.active_warehouse = None;
            }
            return;
        }

        let count = pairs_flat.len() / 2;
        let outcome: Result<(), WarehouseError> = {
            let Ok(mut st) = self.store.lock() else {
                return;
            };
            let Some(ch) = st.character_by_id(char_id) else {
                return;
            };
            let mut seen = HashSet::with_capacity(count);
            let mut lines = Vec::with_capacity(count);
            let mut valid = true;
            for pair in pairs_flat.chunks_exact(2) {
                let item_id = i64::from(pair[0]);
                let amount = i64::from(pair[1]);
                if item_id <= 0 || amount <= 0 || !seen.insert(item_id) {
                    valid = false;
                    break;
                }
                let Some(item) = ch.items.iter().find(|it| it.id == item_id) else {
                    valid = false;
                    break;
                };
                if !can_freight_item(&self.world_data, item)
                    || amount > item.amount
                    || super::summon::is_pet_control_item_locked(state, &st, char_id, item_id)
                {
                    valid = false;
                    break;
                }
                let stackable = item_is_stackable(&self.world_data, item.self_id);
                if !stackable && amount != 1 {
                    valid = false;
                    break;
                }
                lines.push(WarehouseLineSpec {
                    item_id,
                    self_id: item.self_id,
                    amount,
                    stackable,
                });
            }
            if !valid {
                Err(WarehouseError::InvalidTransfer)
            } else {
                let now_ms = state.epoch_now_ms();
                st.freight_deposit_batch(
                    char_id,
                    target_char_id,
                    &username,
                    &lines,
                    FREIGHT_DEPOSIT_FEE_PER_SLOT,
                    now_ms,
                )
            }
        };

        match outcome {
            Ok(()) => {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.active_warehouse = None;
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
            Err(WarehouseError::NotEnoughAdena) => {
                let msg = encode_console_text(SYSMSG_NOT_ENOUGH_ADENA, &[]);
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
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
    #[cfg(feature = "bots")]
    mod gear;
    use super::*;
    use crate::persistence::AddItemSpec;
    use l2_c4_protocol::PacketReader;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static WH_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    struct LocalTempDir {
        path: PathBuf,
    }

    impl LocalTempDir {
        fn new(tag: &str) -> Self {
            let seq = WH_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "l2_warehouse_test_{tag}_{}_{}",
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

    fn setup_wilford_runtime() -> (LocalTempDir, GameRuntime, u64, i64, u32) {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let temp = LocalTempDir::new("wilford");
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

        let mut st_lock = runtime.state.lock().unwrap();
        let wilford_tmpl = Arc::clone(
            runtime
                .world_data
                .npc_templates
                .get(&7005)
                .expect("Wilford 7005"),
        );
        let wilford_id = st_lock.npc_world.allocate_id();
        let wx = -82706;
        let wy = 244551;
        let wz = -3727;
        let _ = st_lock.hot_world.upsert_entity(EntitySpec {
            entity_id: wilford_id,
            flags: l2_hot_world_core::FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: wilford_tmpl.max_hp as f32,
            max_hp: wilford_tmpl.max_hp as f32,
            mp: wilford_tmpl.max_mp as f32,
            max_mp: wilford_tmpl.max_mp as f32,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: wx as f32,
            y: wy as f32,
            z: wz as f32,
            move_speed: 80.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        st_lock
            .aoi_grid
            .upsert(wilford_id, f64::from(wx), f64::from(wy));
        st_lock.npc_world.npcs.insert(
            wilford_id,
            NpcInstance {
                id: wilford_id,
                template: wilford_tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
            show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );

        let char_id = {
            let mut st = runtime.store.lock().unwrap();
            let ch = st
                .create_character(NewCharacterSpec {
                    username: "headless_1".to_string(),
                    name: "WhWireHuman".to_string(),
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
                    loc_x: wx + 25,
                    loc_y: wy,
                    loc_z: wz,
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
                    amount: 5000,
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
            ch.id
        };

        let (view, login_max_item_id) = {
            let st = runtime.store.lock().unwrap();
            let ch = st.character_by_id(char_id).unwrap();
            let max_id = ch.items.iter().map(|i| i.id).max().unwrap_or(0);
            let (_, view) = build_user_info_and_view_with_stats(&ch, &runtime.world_data, 0, true);
            (view, max_id)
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
            x: (wx + 25) as f32,
            y: wy as f32,
            z: wz as f32,
            move_speed: 115.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        let conn_id = 1u64;
        st_lock.char_to_conn.insert(char_id, conn_id);
        let mut sess = ConnSession::new([0u8; 8]);
        sess.phase = ConnPhase::InWorld;
        sess.username = Some("headless_1".to_string());
        sess.selected_char_id = Some(char_id);
        sess.login_max_item_id = login_max_item_id;
        sess.known_npcs.insert(wilford_id);
        sess.actor = Some(view);
        st_lock.sessions.insert(conn_id, sess);
        drop(st_lock);
        (temp, runtime, conn_id, char_id, wilford_id)
    }

    fn extract_packets(outbound: &[OutboundCmd]) -> Vec<Vec<u8>> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => unframe_body(frame).ok().map(|b| b.to_vec()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn wilford_greeting_and_deposit_withdraw_roundtrip_work() {
        let (_temp, runtime, conn_id, char_id, wilford_id) = setup_wilford_runtime();
        let mut state = runtime.state.lock().unwrap();
        assert!(!is_warehouse_npc_talk(8225, "Warehouse Keeper"));
        assert!(is_warehouse_npc_talk(7005, "Warehouse Keeper"));

        let potion_id = runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .find(|i| i.self_id == 1060)
            .unwrap()
            .id;

        // Negative guard: deposit without active warehouse window -> ActionFailed.
        let mut bad_out = Vec::new();
        runtime.on_warehouse_deposit(
            &mut state,
            conn_id,
            Some(vec![potion_id as i32, 1]),
            &mut bad_out,
        );
        assert_eq!(
            extract_packets(&bad_out).iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x25]
        );

        // Talk to Wilford -> Personal Warehouse HTML + Quest link + ActionFailed.
        let mut talk_out = Vec::new();
        super::super::npc_dialog::on_npc_talk(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            conn_id,
            wilford_id,
            &mut talk_out,
        );
        let talk_pkts = extract_packets(&talk_out);
        assert_eq!(
            talk_pkts.iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x0f, 0x25]
        );
        let mut hr = PacketReader::new(&talk_pkts[0]);
        let _ = hr.read_d().unwrap();
        let html = hr.read_s().unwrap();
        assert!(html.contains("Personal Warehouse"));
        assert!(html.contains("bypass -h warehouse deposit"));
        assert!(html.contains("bypass -h html 7005-quest"));

        // Open deposit list -> WareHouseDepositList (0x41) + ActionFailed (0x25).
        let mut dep_open_out = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "warehouse deposit", &mut dep_open_out);
        let dep_open_pkts = extract_packets(&dep_open_out);
        assert_eq!(
            dep_open_pkts.iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x41, 0x25]
        );

        // Deposit 2 potions -> ItemsList (0x1b), Adena 5000 -> 4970.
        let mut dep_out = Vec::new();
        runtime.on_warehouse_deposit(
            &mut state,
            conn_id,
            Some(vec![potion_id as i32, 2]),
            &mut dep_out,
        );
        let dep_pkts = extract_packets(&dep_out);
        assert_eq!(
            dep_pkts.iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x1b]
        );

        // Open withdraw list -> WareHouseWithdrawalList (0x42) + ActionFailed (0x25).
        let mut wd_open_out = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "warehouse withdraw", &mut wd_open_out);
        let wd_open_pkts = extract_packets(&wd_open_out);
        assert_eq!(
            wd_open_pkts.iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x42, 0x25]
        );
        let mut wr = PacketReader::new(&wd_open_pkts[0]);
        assert_eq!(wr.read_h().unwrap(), 1);
        assert_eq!(wr.read_d().unwrap(), 4970);
        assert_eq!(wr.read_h().unwrap(), 1);
        let _c1 = wr.read_h().unwrap();
        let wh_obj_id = wr.read_d().unwrap();
        assert_eq!(wr.read_d().unwrap(), 1060);
        assert_eq!(wr.read_d().unwrap(), 2);

        // Withdraw 1 potion -> StatusUpdate (0x0e) + ItemsList (0x1b) + WareHouseWithdrawalList (0x42).
        let mut wd_out = Vec::new();
        runtime.on_warehouse_withdraw(&mut state, conn_id, Some(vec![wh_obj_id, 1]), &mut wd_out);
        let wd_pkts = extract_packets(&wd_out);
        assert_eq!(
            wd_pkts.iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x0e, 0x1b, 0x42]
        );

        // Positive controls: re-read inventory and warehouse row counts/amounts after final withdraw.
        let st = runtime.store.lock().unwrap();
        let ch_after = st.character_by_id(char_id).unwrap();
        let adena_after = ch_after
            .items
            .iter()
            .find(|i| i.self_id == 57)
            .unwrap()
            .amount;
        let potion_after = ch_after
            .items
            .iter()
            .find(|i| i.self_id == 1060)
            .unwrap()
            .amount;
        assert_eq!(ch_after.items.len(), 2);
        assert_eq!(adena_after, 4970);
        assert_eq!(potion_after, 4);
        let wh_after = st
            .fetch_account_warehouse_items(char_id, "headless_1")
            .unwrap();
        assert_eq!(wh_after.len(), 1);
        assert_eq!(wh_after[0].self_id, 1060);
        assert_eq!(wh_after[0].amount, 1);
    }

    #[test]
    fn warehouse_rejects_out_of_range_npc() {
        let (_temp, runtime, conn_id, char_id, wilford_id) = setup_wilford_runtime();
        let mut state = runtime.state.lock().unwrap();
        let mut talk_out = Vec::new();
        super::super::npc_dialog::on_npc_talk(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            conn_id,
            wilford_id,
            &mut talk_out,
        );
        let _ = state
            .hot_world
            .set_position(char_id as u32, -82000.0, 244551.0, -3727.0);

        let mut out = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "warehouse deposit", &mut out);
        assert_eq!(
            extract_packets(&out).iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x25]
        );
    }

    fn read_ex_storage_fields(raw: &[u8]) -> [i32; 7] {
        assert_eq!(raw[0], 0xfe, "expected ExStorageMaxCount (0xfe)");
        let mut r = PacketReader::new(raw);
        assert_eq!(r.read_h().unwrap(), 0x2e);
        [
            r.read_d().unwrap(),
            r.read_d().unwrap(),
            r.read_d().unwrap(),
            r.read_d().unwrap(),
            r.read_d().unwrap(),
            r.read_d().unwrap(),
            r.read_d().unwrap(),
        ]
    }

    fn ex_storage_for(_runtime: &GameRuntime, state: &mut WorldState, conn_id: u64) -> [i32; 7] {
        let mut out = Vec::new();
        super::super::private_store::send_ex_storage_max_count(state, conn_id, &mut out);
        let packets = extract_packets(&out);
        assert_eq!(packets.len(), 1, "expected one ExStorageMaxCount packet");
        read_ex_storage_fields(&packets[0])
    }

    fn warehouse_len(runtime: &GameRuntime, char_id: i64) -> usize {
        runtime
            .store
            .lock()
            .unwrap()
            .fetch_account_warehouse_items(char_id, "headless_1")
            .unwrap()
            .len()
    }

    fn adena_of(runtime: &GameRuntime, char_id: i64) -> i64 {
        runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .find(|i| i.self_id == 57)
            .unwrap()
            .amount
    }

    #[test]
    fn warehouse_c4_capacity_policy_and_ex_storage_fields() {
        let (_temp, runtime, conn_id, char_id, wilford_id) = setup_wilford_runtime();
        let mut state = runtime.state.lock().unwrap();

        // 1. ExStorageMaxCount composition through the real packet path.
        assert_eq!(
            ex_storage_for(&runtime, &mut state, conn_id),
            [80, 100, 20, 3, 4, 50, 50],
            "human default: inventory 80, warehouse 100, clan 20, sell 3, buy 4, recipes 50"
        );
        {
            let sess = state.sessions.get_mut(&conn_id).unwrap();
            let actor = sess.actor.as_mut().unwrap();
            actor.race = 4;
            actor.expand_inventory_level = 8;
            sess.known_skills.insert(1370, (8, true));
            sess.known_skills.insert(1371, (8, true));
            sess.known_skills.insert(1368, (3, true));
            sess.known_skills.insert(1369, (5, true));
        }
        assert_eq!(
            ex_storage_for(&runtime, &mut state, conn_id),
            [148, 168, 68, 12, 13, 68, 80],
            "dwarf with all Expand skills: inventory 148, warehouse 168, clan 68, sell 12, buy 13, recipes 68/80"
        );
        state.sim.config.player_warehouse_slots = Some(300);
        assert_eq!(
            ex_storage_for(&runtime, &mut state, conn_id),
            [148, 300, 68, 12, 13, 68, 80],
            "legacy playerWarehouseSlots override replaces the C4 warehouse field only"
        );
        state.sim.config.player_warehouse_slots = None;
        {
            let sess = state.sessions.get_mut(&conn_id).unwrap();
            let actor = sess.actor.as_mut().unwrap();
            actor.race = 0;
            actor.expand_inventory_level = 0;
            sess.known_skills.remove(&1370);
            sess.known_skills.remove(&1371);
            sess.known_skills.remove(&1368);
            sess.known_skills.remove(&1369);
        }
        assert_eq!(ex_storage_for(&runtime, &mut state, conn_id), [80, 100, 20, 3, 4, 50, 50]);

        // 2. Open the warehouse so deposits are allowed.
        let mut talk_out = Vec::new();
        super::super::npc_dialog::on_npc_talk(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            conn_id,
            wilford_id,
            &mut talk_out,
        );
        let mut open_out = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "warehouse deposit", &mut open_out);

        // Seed 99 distinct non-stackable warehouse rows (C4 human base capacity is 100).
        let mut seeded_ids = Vec::new();
        {
            let mut st = runtime.store.lock().unwrap();
            for idx in 0..99u32 {
                let self_id = 9000 + idx;
                let item = st
                    .add_item(
                        char_id,
                        AddItemSpec {
                            self_id,
                            name: format!("Warehouse Filler {idx}"),
                            amount: 1,
                            enchant: 0,
                            slot: 7,
                            stackable: false,
                        },
                    )
                    .unwrap()
                    .pop()
                    .unwrap();
                seeded_ids.push((item.id, self_id));
            }
        }
        let seed_lines: Vec<WarehouseLineSpec> = seeded_ids
            .iter()
            .map(|&(item_id, self_id)| WarehouseLineSpec {
                item_id,
                self_id,
                amount: 1,
                stackable: false,
            })
            .collect();
        runtime
            .store
            .lock()
            .unwrap()
            .warehouse_deposit_batch(
                char_id,
                "headless_1",
                &seed_lines,
                crate::warehouse_limits::personal_warehouse_capacity(0, 0),
                0,
            )
            .unwrap();
        assert_eq!(warehouse_len(&runtime, char_id), 99);

        // Extra in-bag items not seeded into the warehouse, used for new-row
        // deposit attempts at/above the capacity boundary.
        let extra_ids: Vec<i64> = {
            let mut st = runtime.store.lock().unwrap();
            let mut ids = Vec::new();
            for idx in 0..6u32 {
                let item = st
                    .add_item(
                        char_id,
                        AddItemSpec {
                            self_id: 9100 + idx,
                            name: format!("Capacity Probe {idx}"),
                            amount: 1,
                            enchant: 0,
                            slot: 7,
                            stackable: false,
                        },
                    )
                    .unwrap()
                    .pop()
                    .unwrap();
                ids.push(item.id);
            }
            ids
        };

        let potion_id = runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .find(|i| i.self_id == 1060)
            .unwrap()
            .id;

        // 3. Deposit one potion: fills slot 100 exactly, pays 30 Adena fee.
        let mut dep_out = Vec::new();
        runtime.on_warehouse_deposit(
            &mut state,
            conn_id,
            Some(vec![potion_id as i32, 1]),
            &mut dep_out,
        );
        assert_eq!(warehouse_len(&runtime, char_id), 100);
        assert_eq!(adena_of(&runtime, char_id), 4970);
        let adena_at_capacity = adena_of(&runtime, char_id);

        // 4. A new row at capacity is refused with ActionFailed; no fee is charged.
        let new_item_id = extra_ids[0];
        let mut full_out = Vec::new();
        runtime.on_warehouse_deposit(
            &mut state,
            conn_id,
            Some(vec![new_item_id as i32, 1]),
            &mut full_out,
        );
        assert_eq!(
            extract_packets(&full_out)
                .iter()
                .map(|p| p[0])
                .collect::<Vec<_>>(),
            vec![0x25],
            "new warehouse row at exact C4 capacity should fail with ActionFailed only"
        );
        assert_eq!(warehouse_len(&runtime, char_id), 100);
        assert_eq!(adena_of(&runtime, char_id), adena_at_capacity);

        // 5. Merging into an existing stackable row costs 0 new slots and is
        // allowed at capacity; the per-line 30 Adena fee is still charged.
        let mut merge_out = Vec::new();
        runtime.on_warehouse_deposit(
            &mut state,
            conn_id,
            Some(vec![potion_id as i32, 1]),
            &mut merge_out,
        );
        assert_eq!(warehouse_len(&runtime, char_id), 100);
        assert_eq!(adena_of(&runtime, char_id), adena_at_capacity - 30);
        {
            let st = runtime.store.lock().unwrap();
            let wh = st.fetch_account_warehouse_items(char_id, "headless_1").unwrap();
            let potion_row = wh.iter().find(|i| i.self_id == 1060).unwrap();
            assert_eq!(potion_row.amount, 2, "merge into existing warehouse stack");
        }

        // 6. Expand Storage (1371) raises the capacity from 100 to 148 for a
        // human and 168 for a dwarf; the deposit handler uses that formula.
        state
            .sessions
            .get_mut(&conn_id)
            .unwrap()
            .known_skills
            .insert(1371, (8, true));
        assert_eq!(ex_storage_for(&runtime, &mut state, conn_id)[1], 148);
        let mut exp_out = Vec::new();
        runtime.on_warehouse_deposit(
            &mut state,
            conn_id,
            Some(vec![extra_ids[1] as i32, 1]),
            &mut exp_out,
        );
        assert_eq!(warehouse_len(&runtime, char_id), 101, "1371 level 8 allows slot 101");
        {
            let sess = state.sessions.get_mut(&conn_id).unwrap();
            sess.actor.as_mut().unwrap().race = 4;
        }
        assert_eq!(ex_storage_for(&runtime, &mut state, conn_id)[1], 168);
        let mut dwarf_out = Vec::new();
        runtime.on_warehouse_deposit(
            &mut state,
            conn_id,
            Some(vec![extra_ids[2] as i32, 1]),
            &mut dwarf_out,
        );
        assert_eq!(warehouse_len(&runtime, char_id), 102, "dwarf 1371 level 8 allows slots past 148");

        // 7. Legacy config override: a smaller flat capacity blocks new rows,
        // while merging into an existing row still succeeds (even over capacity).
        state.sim.config.player_warehouse_slots = Some(1);
        assert_eq!(ex_storage_for(&runtime, &mut state, conn_id)[1], 1);
        let mut override_new_out = Vec::new();
        runtime.on_warehouse_deposit(
            &mut state,
            conn_id,
            Some(vec![extra_ids[3] as i32, 1]),
            &mut override_new_out,
        );
        assert_eq!(
            extract_packets(&override_new_out)
                .iter()
                .map(|p| p[0])
                .collect::<Vec<_>>(),
            vec![0x25],
            "legacy override capacity 1 blocks a new row"
        );
        assert_eq!(warehouse_len(&runtime, char_id), 102);
        let mut override_merge_out = Vec::new();
        runtime.on_warehouse_deposit(
            &mut state,
            conn_id,
            Some(vec![potion_id as i32, 1]),
            &mut override_merge_out,
        );
        assert_eq!(warehouse_len(&runtime, char_id), 102);
        {
            let st = runtime.store.lock().unwrap();
            let wh = st.fetch_account_warehouse_items(char_id, "headless_1").unwrap();
            assert_eq!(wh.iter().find(|i| i.self_id == 1060).unwrap().amount, 3);
        }
        state.sim.config.player_warehouse_slots = Some(300);
        assert_eq!(ex_storage_for(&runtime, &mut state, conn_id)[1], 300);
        let mut legacy_300_out = Vec::new();
        runtime.on_warehouse_deposit(
            &mut state,
            conn_id,
            Some(vec![extra_ids[3] as i32, 1]),
            &mut legacy_300_out,
        );
        assert_eq!(warehouse_len(&runtime, char_id), 103, "legacy 300 override allows new rows past 148");
    }

    #[test]
    fn clan_warehouse_enforces_level_privilege_leader_reserved_and_fee() {
        let (_tmp, runtime, conn_id, leader_id, wilford_id) = setup_wilford_runtime();
        let mut state = runtime.state.lock().unwrap();
        let now_ms = 1_700_000_000_000i64;

        let mut talk_out = Vec::new();
        super::super::npc_dialog::on_npc_talk(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            conn_id,
            wilford_id,
            &mut talk_out,
        );

        let (clan_id, member_id, potion_id, adena_before) = {
            let mut st = runtime.store.lock().unwrap();
            let clan = st.create_clan("ClanWhTest", leader_id).unwrap();
            // Negative control: clan level 0 cannot view clan warehouse.
            assert_eq!(
                st.fetch_clan_warehouse_items(leader_id, clan.id),
                Err(WarehouseError::OwnerChanged),
                "level 0 clan cannot view clan warehouse"
            );
            st.set_clan_level(clan.id, 1).unwrap();
            st.ensure_account("headless_2", "test").unwrap();
            let member = st
                .create_character(NewCharacterSpec {
                    username: "headless_2".to_string(),
                    name: "WhClanMem".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 10,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 50.0,
                    max_mp: 50.0,
                    cp: 50.0,
                    max_cp: 50.0,
                    loc_x: 0,
                    loc_y: 0,
                    loc_z: 0,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap();
            assert!(st.add_clan_member(member.id, clan.id, 0).unwrap());
            let ch = st.character_by_id(leader_id).unwrap();
            let potion_id = ch.items.iter().find(|i| i.self_id == 1060).unwrap().id;
            let adena_before = total_adena_of(&ch.items);
            (clan.id, member.id, potion_id, adena_before)
        };
        if let Some(a) = state.sessions.get_mut(&conn_id).and_then(|s| s.actor.as_mut()) {
            a.clan_id = clan_id;
            a.clan_privileges = l2_clan_core::lifecycle::CLAN_PRIV_ALL;
        }

        // 1. Deposit 3 potions via clan-deposit bypass + deposit packet (fee 30 adena).
        let mut out = Vec::new();
        handle_bypass_warehouse(&runtime, &mut state, conn_id, &["warehouse", "clan-deposit"], &mut out);
        let pkts = extract_packets(&out);
        assert!(pkts.iter().any(|p| p[0] == 0x41), "clan deposit list must emit 0x41");
        let list_pkt = pkts.iter().find(|p| p[0] == 0x41).unwrap();
        let mut r = PacketReader::new(list_pkt);
        assert_eq!(r.read_h().unwrap(), 2, "clan warehouse type must be 2");

        out.clear();
        runtime.on_warehouse_deposit(&mut state, conn_id, Some(vec![potion_id as i32, 3]), &mut out);
        {
            let st = runtime.store.lock().unwrap();
            let wh = st.fetch_clan_warehouse_items(leader_id, clan_id).unwrap();
            assert_eq!(wh.len(), 1);
            assert_eq!(wh[0].amount, 3);
            let ch = st.character_by_id(leader_id).unwrap();
            assert_eq!(total_adena_of(&ch.items), adena_before - 30, "30 adena fee deducted");
        }

        // 2. Non-leader member WITHOUT CLAN_PRIV_VIEW_WAREHOUSE cannot view/deposit/withdraw;
        //    insufficient deposit fee returns NotEnoughAdena.
        {
            let mut st = runtime.store.lock().unwrap();
            let mem_pot = st
                .add_item(
                    member_id,
                    crate::persistence::AddItemSpec {
                        self_id: 1060,
                        name: "Lesser Healing Potion".to_string(),
                        amount: 2,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
            let mem_pot_id = mem_pot.iter().find(|i| i.self_id == 1060).unwrap().id;
            let mem_line = [WarehouseLineSpec {
                item_id: mem_pot_id,
                self_id: 1060,
                amount: 1,
                stackable: true,
            }];
            assert_eq!(
                st.fetch_clan_warehouse_items(member_id, clan_id),
                Err(WarehouseError::OwnerChanged)
            );
            assert_eq!(
                st.clan_warehouse_deposit_batch(member_id, clan_id, &mem_line, 200, 30, now_ms),
                Err(WarehouseError::OwnerChanged),
                "non-leader without privilege cannot deposit"
            );
            // Grant CLAN_PRIV_VIEW_WAREHOUSE: non-leader can now view, and deposit still fails with 0 adena fee!
            st.set_character_clan_privileges(
                member_id,
                l2_clan_core::lifecycle::CLAN_PRIV_VIEW_WAREHOUSE,
            )
            .unwrap();
            assert_eq!(
                st.fetch_clan_warehouse_items(member_id, clan_id)
                    .unwrap()
                    .len(),
                1,
                "privileged member can view clan warehouse"
            );
            assert_eq!(
                st.clan_warehouse_deposit_batch(member_id, clan_id, &mem_line, 200, 30, now_ms),
                Err(WarehouseError::NotEnoughAdena),
                "deposit with 0 adena must fail NotEnoughAdena"
            );
            // Give exact 30 adena fee -> non-leader WITH privilege CAN deposit!
            st.add_item(
                member_id,
                crate::persistence::AddItemSpec {
                    self_id: 57,
                    name: "Adena".to_string(),
                    amount: 30,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            let wh = st
                .clan_warehouse_deposit_batch(member_id, clan_id, &mem_line, 200, 30, now_ms)
                .unwrap();
            assert_eq!(wh[0].amount, 4, "3 + 1 deposited by privileged member");
            let mem_after = st.character_by_id(member_id).unwrap();
            assert_eq!(total_adena_of(&mem_after.items), 0, "exact 30 adena fee spent");

            // Member WITH CLAN_PRIV_VIEW_WAREHOUSE CAN withdraw unreserved items; revoking blocks it again.
            let wh_item_id = wh[0].id;
            let res = st.clan_warehouse_withdraw_batch(
                member_id,
                clan_id,
                &[WarehouseLineSpec {
                    item_id: wh_item_id,
                    self_id: 1060,
                    amount: 1,
                    stackable: true,
                }],
                10_000.0,
                now_ms,
            );
            let wh = res.expect("member with CP_CL_VIEW_WAREHOUSE must be able to withdraw");
            assert_eq!(wh[0].amount, 3, "4 - 1 withdrawn by privileged member");
            let mem_redep = st
                .clan_warehouse_deposit_batch(
                    member_id,
                    clan_id,
                    &[WarehouseLineSpec {
                        item_id: mem_pot_id,
                        self_id: 1060,
                        amount: 1,
                        stackable: true,
                    }],
                    200,
                    0,
                    now_ms,
                )
                .unwrap();
            assert_eq!(mem_redep[0].amount, 4, "restored to 4 for reserved-amount test");
            // Revoke CLAN_PRIV_VIEW_WAREHOUSE -> member is denied withdraw again.
            st.set_character_clan_privileges(member_id, 0).unwrap();
            let denied = st.clan_warehouse_withdraw_batch(
                member_id,
                clan_id,
                &[WarehouseLineSpec {
                    item_id: mem_redep[0].id,
                    self_id: 1060,
                    amount: 1,
                    stackable: true,
                }],
                10_000.0,
                now_ms,
            );
            assert_eq!(
                denied,
                Err(WarehouseError::OwnerChanged),
                "revoking CLAN_PRIV_VIEW_WAREHOUSE must block withdraw"
            );
            st.set_character_clan_privileges(
                member_id,
                l2_clan_core::lifecycle::CLAN_PRIV_VIEW_WAREHOUSE,
            )
            .unwrap();
        }

        // 3. reservedAmount is hidden from view and protected from withdrawal.
        {
            let mut st = runtime.store.lock().unwrap();
            let wh_row_id = st.fetch_clan_warehouse_items(leader_id, clan_id).unwrap()[0].id;
            st.set_clan_wh_reserved_for_test(wh_row_id, 1);
            let visible = st.fetch_clan_warehouse_items(leader_id, clan_id).unwrap();
            assert_eq!(visible[0].amount, 3, "4 total - 1 reserved = 3 visible");
            assert_eq!(
                st.clan_warehouse_withdraw_batch(
                    leader_id,
                    clan_id,
                    &[WarehouseLineSpec {
                        item_id: wh_row_id,
                        self_id: 1060,
                        amount: 4,
                        stackable: true,
                    }],
                    10_000.0,
                    now_ms,
                ),
                Err(WarehouseError::InvalidTransfer),
                "cannot withdraw reserved amount"
            );
        }

        // 4. Leader CAN withdraw unreserved portion via clan-withdraw bypass + packet (type == 2).
        out.clear();
        handle_bypass_warehouse(&runtime, &mut state, conn_id, &["warehouse", "clan-withdraw"], &mut out);
        let wpkt = extract_packets(&out).into_iter().find(|p| p[0] == 0x42).expect("0x42 list");
        let mut wr = PacketReader::new(&wpkt);
        assert_eq!(wr.read_h().unwrap(), 2, "clan withdraw list type must be 2");
        let wh_row_id = {
            let st = runtime.store.lock().unwrap();
            st.fetch_clan_warehouse_items(leader_id, clan_id).unwrap()[0].id
        };
        out.clear();
        runtime.on_warehouse_withdraw(&mut state, conn_id, Some(vec![wh_row_id as i32, 2]), &mut out);
        {
            let st = runtime.store.lock().unwrap();
            let wh = st.fetch_clan_warehouse_items(leader_id, clan_id).unwrap();
            assert_eq!(wh[0].amount, 1, "3 unreserved - 2 withdrawn = 1 visible left");
            let ch = st.character_by_id(leader_id).unwrap();
            assert_eq!(
                ch.items.iter().find(|i| i.self_id == 1060).unwrap().amount,
                4,
                "leader recovered 2 potions (2 left + 2 withdrawn)"
            );
        }

        // 5. on_warehouse_deposit uses shared CLAN_WAREHOUSE_SHARED_CAPACITY (200),
        //    not the member's personal Expand Storage 0 value (20).
        let extra_item_ids: Vec<i64> = {
            let mut st = runtime.store.lock().unwrap();
            st.add_item(
                leader_id,
                crate::persistence::AddItemSpec {
                    self_id: 57,
                    name: "Adena".to_string(),
                    amount: 100_000,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            // Fill slots 2..=200 (199 distinct non-stackable rows directly in clan_warehouse_items).
            let mut row_ids = Vec::with_capacity(199);
            for _ in 0..199 {
                let it = st
                    .add_item(
                        leader_id,
                        crate::persistence::AddItemSpec {
                            self_id: 1,
                            name: "Short Sword".to_string(),
                            amount: 1,
                            enchant: 0,
                            slot: 0,
                            stackable: false,
                        },
                    )
                    .unwrap();
                let sword_id = it.iter().rev().find(|r| r.self_id == 1).unwrap().id;
                row_ids.push(sword_id);
            }
            row_ids
        };
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.known_skills.remove(&1371);
        }
        // Deposit 20 swords -> total clan WH slots = 21 (> 20), proving shared 200 cap applies.
        out.clear();
        handle_bypass_warehouse(&runtime, &mut state, conn_id, &["warehouse", "clan-deposit"], &mut out);
        let mut first_batch = Vec::with_capacity(40);
        for &id in &extra_item_ids[..20] {
            first_batch.push(id as i32);
            first_batch.push(1);
        }
        out.clear();
        runtime.on_warehouse_deposit(&mut state, conn_id, Some(first_batch), &mut out);
        {
            let st = runtime.store.lock().unwrap();
            assert_eq!(
                st.fetch_clan_warehouse_items(leader_id, clan_id)
                    .unwrap()
                    .len(),
                21,
                "expand_storage_level=0 leader must deposit past 20 into shared 200-slot clan WH"
            );
        }
        // Deposit remaining 179 swords in chunks <= MAX_WAREHOUSE_LINES (100).
        for chunk in extra_item_ids[20..].chunks(MAX_WAREHOUSE_LINES) {
            out.clear();
            handle_bypass_warehouse(&runtime, &mut state, conn_id, &["warehouse", "clan-deposit"], &mut out);
            let mut batch = Vec::with_capacity(chunk.len() * 2);
            for &id in chunk {
                batch.push(id as i32);
                batch.push(1);
            }
            out.clear();
            runtime.on_warehouse_deposit(&mut state, conn_id, Some(batch), &mut out);
        }
        {
            let st = runtime.store.lock().unwrap();
            assert_eq!(
                st.fetch_clan_warehouse_items(leader_id, clan_id)
                    .unwrap()
                    .len(),
                CLAN_WAREHOUSE_SHARED_CAPACITY,
                "clan WH fills to exact shared capacity 200"
            );
        }
        // Negative control: slot 201 is rejected by on_warehouse_deposit.
        let overflow_id = {
            let mut st = runtime.store.lock().unwrap();
            st.add_item(
                leader_id,
                crate::persistence::AddItemSpec {
                    self_id: 1,
                    name: "Short Sword".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: false,
                },
            )
            .unwrap()
            .into_iter()
            .rev()
            .find(|r| r.self_id == 1)
            .unwrap()
            .id
        };
        out.clear();
        handle_bypass_warehouse(&runtime, &mut state, conn_id, &["warehouse", "clan-deposit"], &mut out);
        out.clear();
        runtime.on_warehouse_deposit(&mut state, conn_id, Some(vec![overflow_id as i32, 1]), &mut out);
        {
            let st = runtime.store.lock().unwrap();
            assert_eq!(
                st.fetch_clan_warehouse_items(leader_id, clan_id)
                    .unwrap()
                    .len(),
                CLAN_WAREHOUSE_SHARED_CAPACITY,
                "slot 201 must be rejected at shared capacity 200"
            );
        }
    }

    #[test]
    fn freight_list_and_send_exclude_drop_restricted_and_hero_weapons() {
        let (_tmp, runtime, conn_id, sender_id, npc_obj) = setup_wilford_runtime();
        let recipient_id = {
            let mut st = runtime.store.lock().unwrap();
            let ch = st
                .create_character(NewCharacterSpec {
                    username: "headless_1".to_string(),
                    name: "FreightAlt".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 10,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 50.0,
                    max_mp: 50.0,
                    cp: 50.0,
                    max_cp: 50.0,
                    loc_x: 0,
                    loc_y: 0,
                    loc_z: 0,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap();
            ch.id
        };
        let mut restricted_ids = Vec::new();
        let normal_id = {
            let mut st = runtime.store.lock().unwrap();
            for (sid, name, stackable) in [
                (5789u32, "Beginner Soulshot", true),
                (5790, "Beginner Spiritshot", true),
                (3870, "Seal of Aspiration", false),
                (6611, "Infinity Blade", false),
            ] {
                let row_id = st
                    .add_item(
                        sender_id,
                        AddItemSpec {
                            self_id: sid,
                            name: name.to_string(),
                            amount: 1,
                            enchant: 0,
                            slot: 0,
                            stackable,
                        },
                    )
                    .unwrap()
                    .into_iter()
                    .find(|r| r.self_id == sid)
                    .unwrap()
                    .id;
                restricted_ids.push(row_id);
            }
            st.add_item(
                sender_id,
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
                sender_id,
                AddItemSpec {
                    self_id: 1,
                    name: "Short Sword".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: false,
                },
            )
            .unwrap()
            .into_iter()
            .find(|r| r.self_id == 1)
            .unwrap()
            .id
        };

        let mut state = runtime.state.lock().unwrap();
        state.npc_world.npcs.get_mut(&npc_obj).unwrap().template = {
            let mut tmpl = (*state.npc_world.npcs[&npc_obj].template).clone();
            tmpl.title = "Warehouse Freightman".to_string();
            std::sync::Arc::new(tmpl)
        };
        state.sessions.get_mut(&conn_id).unwrap().active_npc_talk =
            Some(super::super::npc_dialog::ActiveNpcTalk {
                self_id: 7005,
                object_id: npc_obj,
                name: "Wilford".to_string(),
                title: "Warehouse Freightman".to_string(),
            });

        let mut out = Vec::new();
        handle_bypass_warehouse(
            &runtime,
            &mut state,
            conn_id,
            &["warehouse", "freight-deposit"],
            &mut out,
        );
        out.clear();
        runtime.on_request_package_sendable_item_list(
            &mut state,
            conn_id,
            recipient_id as i32,
            &mut out,
        );
        let pkts = extract_packets(&out);
        let c3 = pkts.iter().find(|p| p.first() == Some(&0xc3)).expect("missing 0xc3");
        let mut r = PacketReader::new(c3);
        let _target = r.read_d().unwrap();
        let _adena = r.read_d().unwrap();
        let count = r.read_d().unwrap() as usize;
        let mut advertised = Vec::with_capacity(count);
        for _ in 0..count {
            let _class1 = r.read_h().unwrap();
            let obj_id = r.read_d().unwrap();
            let item_id = r.read_d().unwrap();
            let _amt = r.read_d().unwrap();
            let _class2 = r.read_h().unwrap();
            let _c1 = r.read_h().unwrap();
            let _bp = r.read_d().unwrap();
            let _ench = r.read_h().unwrap();
            let _c2 = r.read_h().unwrap();
            let _c3 = r.read_h().unwrap();
            let _obj2 = r.read_d().unwrap();
            advertised.push((i64::from(obj_id), item_id));
        }
        assert!(advertised.iter().any(|&(oid, sid)| oid == normal_id && sid == 1));
        for bad_oid in &restricted_ids {
            assert!(
                !advertised.iter().any(|&(oid, _)| oid == *bad_oid),
                "0xc3 must not advertise restricted item row {bad_oid}"
            );
            out.clear();
            runtime.on_request_package_send(
                &mut state,
                conn_id,
                Some((recipient_id as i32, vec![*bad_oid as i32, 1])),
                &mut out,
            );
            assert!(
                extract_packets(&out).iter().any(|p| p.first() == Some(&0x25)),
                "0x9f must reject restricted item row {bad_oid}"
            );
        }
        // Regular deposit opcode 0x31 during an active freight session must reject with
        // ActionFailed (0x25) without clearing session.active_warehouse.
        out.clear();
        runtime.on_warehouse_deposit(
            &mut state,
            conn_id,
            Some(vec![normal_id as i32, 1]),
            &mut out,
        );
        assert!(
            extract_packets(&out).iter().any(|p| p.first() == Some(&0x25)),
            "0x31 during freight session must emit ActionFailed (0x25)"
        );
        assert_eq!(
            state.sessions.get(&conn_id).and_then(|s| s.active_warehouse),
            Some(ActiveWarehouse {
                scope: WarehouseScope::Freight {
                    target_char_id: recipient_id,
                },
                mode: WarehouseMode::Deposit,
            }),
            "0x31 rejection must preserve active freight deposit session"
        );
        out.clear();
        runtime.on_request_package_send(
            &mut state,
            conn_id,
            Some((recipient_id as i32, vec![normal_id as i32, 1])),
            &mut out,
        );
        let after_0x31_pkts = extract_packets(&out);
        assert!(
            after_0x31_pkts.iter().any(|p| p.first() == Some(&0x1b)),
            "follow-up 0x9f after rejected 0x31 must succeed and emit ItemsList (0x1b)"
        );
        let sent = runtime
            .store
            .lock()
            .unwrap()
            .fetch_freight_items(recipient_id, "headless_1")
            .unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].self_id, 1);
    }

    fn spawn_talk_npc_at(
        runtime: &GameRuntime,
        state: &mut WorldState,
        conn_id: u64,
        npc_self_id: u32,
        x: i32,
        y: i32,
        z: i32,
    ) -> u32 {
        let tmpl = Arc::clone(
            runtime
                .world_data
                .npc_templates
                .get(&npc_self_id)
                .unwrap_or_else(|| panic!("NPC template {npc_self_id} missing")),
        );
        let obj_id = state.npc_world.allocate_id();
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: obj_id,
            flags: l2_hot_world_core::FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: tmpl.max_hp as f32,
            max_hp: tmpl.max_hp as f32,
            mp: tmpl.max_mp as f32,
            max_mp: tmpl.max_mp as f32,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: x as f32,
            y: y as f32,
            z: z as f32,
            move_speed: 80.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        let name = tmpl.name.clone();
        let title = tmpl.title.clone();
        state.npc_world.npcs.insert(
            obj_id,
            NpcInstance {
                id: obj_id,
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
                home_x: x,
                home_y: y,
                home_z: z,
            },
        );
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.active_npc_talk = Some(super::npc_dialog::ActiveNpcTalk {
                self_id: npc_self_id,
                object_id: obj_id,
                name,
                title,
            });
            s.active_warehouse = None;
        }
        obj_id
    }

    #[test]
    fn clan_hall_manager_allows_owner_clan_warehouse_only_and_rejects_personal_and_non_owners() {
        let (_tmp, runtime, conn_id, leader_id, _wilford_id) = setup_wilford_runtime();
        let mut state = runtime.state.lock().unwrap();

        let (owner_clan_id, other_clan_id, member_priv_id, member_nopriv_id, potion_id) = {
            let mut st = runtime.store.lock().unwrap();
            let owner_clan = st.create_clan("ChWhOwner", leader_id).unwrap();
            st.set_clan_level(owner_clan.id, 1).unwrap();
            let other_leader = st
                .create_character(NewCharacterSpec {
                    username: "headless_1".to_string(),
                    name: "OtherChLead".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 20,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 50.0,
                    max_mp: 50.0,
                    cp: 50.0,
                    max_cp: 50.0,
                    loc_x: 0,
                    loc_y: 0,
                    loc_z: 0,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap();
            let other_clan = st.create_clan("ChWhOther", other_leader.id).unwrap();
            st.set_clan_level(other_clan.id, 1).unwrap();

            st.ensure_account("headless_2", "test").unwrap();
            let mem_priv = st
                .create_character(NewCharacterSpec {
                    username: "headless_2".to_string(),
                    name: "OwnerPrivMem".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 10,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 50.0,
                    max_mp: 50.0,
                    cp: 50.0,
                    max_cp: 50.0,
                    loc_x: 0,
                    loc_y: 0,
                    loc_z: 0,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap();
            assert!(st.add_clan_member(mem_priv.id, owner_clan.id, 0).unwrap());
            st.set_character_clan_privileges(
                mem_priv.id,
                l2_clan_core::lifecycle::CLAN_PRIV_VIEW_WAREHOUSE,
            )
            .unwrap();
            st.add_item(
                mem_priv.id,
                AddItemSpec {
                    self_id: 57,
                    name: "Adena".to_string(),
                    amount: 500,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            st.add_item(
                mem_priv.id,
                AddItemSpec {
                    self_id: 1060,
                    name: "Lesser Healing Potion".to_string(),
                    amount: 3,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();

            let mem_nopriv = st
                .create_character(NewCharacterSpec {
                    username: "headless_2".to_string(),
                    name: "OwnerNoPriv".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 10,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 50.0,
                    max_mp: 50.0,
                    cp: 50.0,
                    max_cp: 50.0,
                    loc_x: 0,
                    loc_y: 0,
                    loc_z: 0,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap();
            assert!(st.add_clan_member(mem_nopriv.id, owner_clan.id, 0).unwrap());

            // Assign Moonstone Hall (22, manager 12851, doorman 7785) to owner_clan.
            st.upsert_clan_hall(&crate::persistence::ClanHallRow {
                hall_id: 22,
                owner_clan_id: owner_clan.id,
                ..Default::default()
            })
            .unwrap();
            let potion_id = st
                .character_by_id(leader_id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.self_id == 1060)
                .unwrap()
                .id;
            (owner_clan.id, other_clan.id, mem_priv.id, mem_nopriv.id, potion_id)
        };

        // Place leader at Moonstone Hall manager 12851.
        let _ = state.hot_world.set_position(leader_id as u32, -15975.0, 123562.0, -3101.0);
        if let Some(a) = state.sessions.get_mut(&conn_id).and_then(|s| s.actor.as_mut()) {
            a.clan_id = owner_clan_id;
            a.clan_privileges = l2_clan_core::lifecycle::CLAN_PRIV_ALL;
        }
        let _mgr_obj = spawn_talk_npc_at(&runtime, &mut state, conn_id, 12851, -15975, 123562, -3101);

        // Negative control 1: NO personal warehouse or freight at CH manager, even for owner leader.
        for blocked_mode in ["deposit", "withdraw", "freight-deposit", "freight-withdraw"] {
            let mut out = Vec::new();
            handle_bypass_warehouse(
                &runtime,
                &mut state,
                conn_id,
                &["warehouse", blocked_mode],
                &mut out,
            );
            assert_eq!(
                extract_packets(&out).iter().map(|p| p[0]).collect::<Vec<_>>(),
                vec![0x25],
                "CH manager must reject {blocked_mode}"
            );
            assert!(state.sessions[&conn_id].active_warehouse.is_none());
        }
        // Forged active_warehouse = Personal must also fail on 0x31 and 0x32 at CH manager.
        state.sessions.get_mut(&conn_id).unwrap().active_warehouse = Some(ActiveWarehouse {
            scope: WarehouseScope::Personal,
            mode: WarehouseMode::Deposit,
        });
        let mut out = Vec::new();
        runtime.on_warehouse_deposit(&mut state, conn_id, Some(vec![potion_id as i32, 1]), &mut out);
        assert_eq!(extract_packets(&out).iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x25]);
        state.sessions.get_mut(&conn_id).unwrap().active_warehouse = Some(ActiveWarehouse {
            scope: WarehouseScope::Personal,
            mode: WarehouseMode::Withdraw,
        });
        out.clear();
        runtime.on_warehouse_withdraw(&mut state, conn_id, Some(vec![1, 1]), &mut out);
        assert_eq!(extract_packets(&out).iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x25]);
        state.sessions.get_mut(&conn_id).unwrap().active_warehouse = None;

        // Positive control 1: owner clan leader can deposit & withdraw Clan Warehouse at 12851.
        out.clear();
        handle_bypass_warehouse(
            &runtime,
            &mut state,
            conn_id,
            &["warehouse", "clan-deposit"],
            &mut out,
        );
        assert!(extract_packets(&out).iter().any(|p| p[0] == 0x41), "owner clan-deposit must emit 0x41");
        out.clear();
        runtime.on_warehouse_deposit(&mut state, conn_id, Some(vec![potion_id as i32, 2]), &mut out);
        assert_eq!(
            runtime
                .store
                .lock()
                .unwrap()
                .fetch_clan_warehouse_items(leader_id, owner_clan_id)
                .unwrap()[0]
                .amount,
            2
        );
        out.clear();
        handle_bypass_warehouse(
            &runtime,
            &mut state,
            conn_id,
            &["warehouse", "clan-withdraw"],
            &mut out,
        );
        assert!(extract_packets(&out).iter().any(|p| p[0] == 0x42), "owner clan-withdraw must emit 0x42");
        let wh_row_id = runtime
            .store
            .lock()
            .unwrap()
            .fetch_clan_warehouse_items(leader_id, owner_clan_id)
            .unwrap()[0]
            .id;
        out.clear();
        runtime.on_warehouse_withdraw(&mut state, conn_id, Some(vec![wh_row_id as i32, 1]), &mut out);
        assert_eq!(
            runtime
                .store
                .lock()
                .unwrap()
                .fetch_clan_warehouse_items(leader_id, owner_clan_id)
                .unwrap()[0]
                .amount,
            1
        );

        // Positive control 2: owning clan member WITH CLAN_PRIV_VIEW_WAREHOUSE succeeds;
        // Negative control 2: owning clan member WITHOUT privilege is rejected.
        let mem_priv_conn = 2u64;
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: member_priv_id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 100.0, max_hp: 100.0, mp: 50.0, max_mp: 50.0, cp: 50.0, max_cp: 50.0,
            hp_regen: 1.0, mp_regen: 1.0, cp_regen: 1.0,
            x: -15975.0, y: 123562.0, z: -3101.0,
            move_speed: 115.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        let (priv_view, priv_pot_id) = {
            let st = runtime.store.lock().unwrap();
            let ch = st.character_by_id(member_priv_id).unwrap();
            let pot_id = ch.items.iter().find(|i| i.self_id == 1060).unwrap().id;
            let (_, view) = build_user_info_and_view_with_stats(&ch, &runtime.world_data, 0, true);
            (view, pot_id)
        };
        let mut s2 = ConnSession::new([0u8; 8]);
        s2.phase = ConnPhase::InWorld;
        s2.username = Some("headless_2".to_string());
        s2.selected_char_id = Some(member_priv_id);
        s2.actor = Some(priv_view);
        s2.active_npc_talk = state.sessions[&conn_id].active_npc_talk.clone();
        state.sessions.insert(mem_priv_conn, s2);
        out.clear();
        handle_bypass_warehouse(
            &runtime,
            &mut state,
            mem_priv_conn,
            &["warehouse", "clan-deposit"],
            &mut out,
        );
        assert!(extract_packets(&out).iter().any(|p| p[0] == 0x41), "privileged owner member opens clan-deposit");
        out.clear();
        runtime.on_warehouse_deposit(&mut state, mem_priv_conn, Some(vec![priv_pot_id as i32, 1]), &mut out);
        assert_eq!(
            runtime
                .store
                .lock()
                .unwrap()
                .fetch_clan_warehouse_items(member_priv_id, owner_clan_id)
                .unwrap()[0]
                .amount,
            2
        );

        // Unprivileged owner member rejected.
        let mem_nopriv_conn = 3u64;
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: member_nopriv_id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 100.0, max_hp: 100.0, mp: 50.0, max_mp: 50.0, cp: 50.0, max_cp: 50.0,
            hp_regen: 1.0, mp_regen: 1.0, cp_regen: 1.0,
            x: -15975.0, y: 123562.0, z: -3101.0,
            move_speed: 115.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        let nopriv_view = {
            let st = runtime.store.lock().unwrap();
            let ch = st.character_by_id(member_nopriv_id).unwrap();
            build_user_info_and_view_with_stats(&ch, &runtime.world_data, 0, true).1
        };
        let mut s3 = ConnSession::new([0u8; 8]);
        s3.phase = ConnPhase::InWorld;
        s3.username = Some("headless_2".to_string());
        s3.selected_char_id = Some(member_nopriv_id);
        s3.actor = Some(nopriv_view);
        s3.active_npc_talk = state.sessions[&conn_id].active_npc_talk.clone();
        state.sessions.insert(mem_nopriv_conn, s3);
        out.clear();
        handle_bypass_warehouse(
            &runtime,
            &mut state,
            mem_nopriv_conn,
            &["warehouse", "clan-deposit"],
            &mut out,
        );
        assert_eq!(extract_packets(&out).iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x25]);

        // Negative control 3: non-owner clan member rejected at another clan's CH manager.
        if let Some(a) = state.sessions.get_mut(&mem_priv_conn).and_then(|s| s.actor.as_mut()) {
            a.clan_id = other_clan_id;
        }
        out.clear();
        handle_bypass_warehouse(
            &runtime,
            &mut state,
            mem_priv_conn,
            &["warehouse", "clan-deposit"],
            &mut out,
        );
        assert_eq!(extract_packets(&out).iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x25]);
        assert!(state.sessions[&mem_priv_conn].active_warehouse.is_none());

        // Negative control 4: ownership transfer between open and 0x32 withdraw rejects and clears state.
        out.clear();
        handle_bypass_warehouse(
            &runtime,
            &mut state,
            conn_id,
            &["warehouse", "clan-withdraw"],
            &mut out,
        );
        assert!(extract_packets(&out).iter().any(|p| p[0] == 0x42));
        runtime
            .store
            .lock()
            .unwrap()
            .upsert_clan_hall(&crate::persistence::ClanHallRow {
                hall_id: 22,
                owner_clan_id: other_clan_id,
                ..Default::default()
            })
            .unwrap();
        out.clear();
        runtime.on_warehouse_withdraw(&mut state, conn_id, Some(vec![wh_row_id as i32, 1]), &mut out);
        assert_eq!(extract_packets(&out).iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x25]);
        assert!(state.sessions[&conn_id].active_warehouse.is_none());
        assert_eq!(
            runtime
                .store
                .lock()
                .unwrap()
                .fetch_clan_warehouse_items(leader_id, owner_clan_id)
                .unwrap()[0]
                .amount,
            2,
            "lost-ownership CH withdraw must not mutate clan warehouse"
        );

        // Negative control 5: out-of-range CH manager and doorman (7785) both reject.
        runtime
            .store
            .lock()
            .unwrap()
            .upsert_clan_hall(&crate::persistence::ClanHallRow {
                hall_id: 22,
                owner_clan_id,
                ..Default::default()
            })
            .unwrap();
        let _ = state.hot_world.set_position(leader_id as u32, -15000.0, 123562.0, -3101.0);
        out.clear();
        handle_bypass_warehouse(&runtime, &mut state, conn_id, &["warehouse", "clan-deposit"], &mut out);
        assert_eq!(extract_packets(&out).iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x25]);

        let _ = state.hot_world.set_position(leader_id as u32, -15975.0, 123562.0, -3101.0);
        let _door_obj = spawn_talk_npc_at(&runtime, &mut state, conn_id, 7785, -15975, 123562, -3101);
        out.clear();
        handle_bypass_warehouse(&runtime, &mut state, conn_id, &["warehouse", "clan-deposit"], &mut out);
        assert_eq!(extract_packets(&out).iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x25]);
    }
}
