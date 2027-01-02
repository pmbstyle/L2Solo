//! NPC Shop handlers: `buy-shop`, `sell-shop`, `Purchase` (0x1f), and `Sell` (0x1e).

use std::collections::{HashMap, HashSet};

use l2_c4_protocol::economy_responses::{
    encode_purchase_list, encode_sell_list, PURCHASE_LIST_F64_STRIDE, SELL_LIST_F64_STRIDE,
};
use l2_c4_protocol::game_requests::PurchaseRequest;
use l2_c4_protocol::game_responses::{encode_action_failed, encode_speak};
use l2_c4_rules_core::npc_buy_price;
use l2_items_core::npc_shop_buy_lists;
use l2_siege_core::rules::territory_castle_id;
use l2_siege_core::tax::{
    display_price_at_rate, distribute_tax, purchase_charge, quote_changed, shop_tax_quote,
    tax_income_minute, tax_limit_pct, CastleFinance, ShopTaxQuote, ADEN_CASTLE_ID,
    MAX_ADENA as CASTLE_MAX_ADENA,
};
use l2_world_data::ADENA_ITEM_ID;

use crate::data_loader::{ItemWireMeta, LoadedWorldData};
use crate::persistence::{
    AddItemSpec, CastleFinanceUpdate, CastleTaxIncomeEntry, ItemRecord, SellLineSpec,
};

use super::items::refresh_actor_equipment_and_stats;
use super::npc_dialog::ActiveNpcTalk;
use super::*;

const MERCHANT_INTERACTION_RADIUS: f64 = 300.0;
const MAX_INVENTORY_CAPACITY: usize = 250;
/// `CastleServices.purchaseTaxedShop` bounds each requested quantity and the
/// aggregate per item id at 5000, and the basket at 100 lines.
const TAXED_SHOP_MAX_PER_ITEM: i64 = 5000;
const TAXED_SHOP_MAX_LINES: usize = 100;
const SHOP_QUOTE_CHANGED: &str = "The shop quote has changed. Reopen the buy list.";

#[derive(Clone, Debug)]
pub(super) struct ActiveNpcShop {
    pub list_id: u32,
    pub npc_self_id: u32,
    pub npc_object_id: u32,
    /// Displayed buy-list prices (base + per-item floor tax at quote time).
    pub prices: HashMap<u32, i64>,
    /// Pre-tax base prices used for the aggregate taxed purchase charge.
    pub base_prices: HashMap<u32, i64>,
    /// Castle tax quote captured when the buy list opened; `None` = untaxed.
    pub castle_tax: Option<ShopTaxQuote>,
    pub is_admin: bool,
    /// Enchant level applied to non-stackable items bought from admin-shop lists
    /// (always forced to `0` for non-admin shops and stackable items).
    pub default_enchant: i16,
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
    l2_items_core::shop_rules::scale_npc_price(base_price)
}

#[inline]
pub(super) fn wire_body_part(wire: &ItemWireMeta) -> f64 {
    if (wire.class1 == 0 || wire.class1 == 1) && wire.slot < 31 {
        f64::from(1u32 << wire.slot)
    } else {
        0.0
    }
}

const FISHERMAN_SHOP_ITEM_IDS: &[u32] = &[
    6529, 6530, 6531, 6532, 6533, 6534, 6519, 6520, 6521, 6535, 6536, 6537, 6538, 6539, 6540,
];

#[inline]
fn is_merchant_npc_self_id(self_id: u32) -> bool {
    !npc_shop_buy_lists::fetch_for_npc(self_id as i32).is_empty()
        || l2_items_core::fishing::is_fisherman_npc(self_id)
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

/// Current castle finance snapshot for `castle_id` (owner, tax and treasury).
fn castle_finance_for(state: &WorldState, castle_id: u32) -> Option<CastleFinance> {
    state
        .sim
        .sieges
        .iter()
        .find(|c| c.id == castle_id)
        .map(|c| CastleFinance {
            castle_id: c.id,
            owner_clan_id: c.owner_clan_id,
            tax_pct: c.tax_percent,
            treasury: c.treasury,
        })
}

/// `CastleServices.shopTaxes`: the castle territory of the merchant NPC, its
/// owner and effective residence tax. Returns `None` for ownerless/no-tax
/// territory, an unknown NPC entity or an untracked living-world castle.
pub(super) fn npc_shop_tax_quote(state: &WorldState, npc_object_id: u32) -> Option<ShopTaxQuote> {
    let npc = state.hot_world.get_entity(npc_object_id)?;
    territory_shop_tax_quote(state, npc.x.round() as i32, npc.y.round() as i32)
}

/// Cold customers visit a loaded merchant spawn even outside player AOI.
pub(super) fn territory_shop_tax_quote(state: &WorldState, x: i32, y: i32) -> Option<ShopTaxQuote> {
    let castle_id = u32::try_from(territory_castle_id(x, y)?).ok()?;
    let castle = state
        .sim
        .sieges
        .iter()
        .find(|c| c.id == castle_id)?;
    let limit = tax_limit_pct(state.sim.seven_signs.strife());
    shop_tax_quote(castle.id, castle.owner_clan_id, castle.tax_percent, limit)
}

/// Distributes a precomputed castle tax amount (capped at `MAX_ADENA`) into
/// seller and Aden treasury update records.
pub(super) fn plan_castle_tax_distribution(
    state: &WorldState,
    quote: ShopTaxQuote,
    tax: i64,
) -> Option<(Vec<CastleFinanceUpdate>, Vec<CastleTaxIncomeEntry>)> {
    let tax_limit_now = tax_limit_pct(state.sim.seven_signs.strife());
    let tax_minute_now = tax_income_minute(state.epoch_now_ms());
    let seller = castle_finance_for(state, quote.castle_id)?;
    let aden_finance = castle_finance_for(state, ADEN_CASTLE_ID);
    let distribution = distribute_tax(seller, aden_finance, tax_limit_now, tax)?;

    let mut finance_updates = Vec::new();
    if distribution.seller_credit > 0 {
        finance_updates.push(CastleFinanceUpdate {
            castle_id: i64::from(seller.castle_id),
            tax_percent: seller.tax_pct,
            treasury: distribution.seller_treasury,
        });
    }
    if let Some(aden) = aden_finance {
        if distribution.aden_credit > 0 {
            finance_updates.push(CastleFinanceUpdate {
                castle_id: i64::from(aden.castle_id),
                tax_percent: aden.tax_pct,
                treasury: distribution.aden_treasury,
            });
        }
    }
    let mut income_entries = Vec::new();
    if distribution.seller_credit > 0 {
        income_entries.push(CastleTaxIncomeEntry {
            castle_id: i64::from(seller.castle_id),
            amount: distribution.seller_credit,
            minute: tax_minute_now,
        });
    }
    if distribution.aden_credit > 0 {
        if let Some(aden) = aden_finance {
            income_entries.push(CastleTaxIncomeEntry {
                castle_id: i64::from(aden.castle_id),
                amount: distribution.aden_credit,
                minute: tax_minute_now,
            });
        }
    }
    Some((finance_updates, income_entries))
}

/// Computes the aggregate castle-tax charge and persistence records for an
/// Adena subtotal under `quote` (shared by NPC shops and taxed multi-sell lists).
pub(super) fn plan_castle_tax_settlement(
    state: &WorldState,
    quote: ShopTaxQuote,
    base_subtotal: i64,
) -> Option<(i64, Vec<CastleFinanceUpdate>, Vec<CastleTaxIncomeEntry>)> {
    let charge = purchase_charge(base_subtotal, quote.rate, quote.rate)?;
    let (finance_updates, income_entries) = plan_castle_tax_distribution(state, quote, charge.tax)?;
    Some((charge.charge, finance_updates, income_entries))
}

/// Applies committed castle treasury updates into in-memory siege state.
pub(super) fn apply_castle_finance_updates(state: &mut WorldState, updates: &[(u32, i64)]) {
    for &(castle_id, treasury) in updates {
        if let Some(castle) = state.sim.sieges.iter_mut().find(|c| c.id == castle_id) {
            castle.treasury = treasury;
        }
    }
}

/// JS taxed-path errors speak their message and then send ActionFailed.
fn reject_with_speak(
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    actor_name: &str,
    message: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let speak = encode_speak(char_id as i32, CHAT_ALL, actor_name, message);
    queue_send(&mut state.sessions, conn_id, &speak, outbound);
    let fail = encode_action_failed();
    queue_send(&mut state.sessions, conn_id, &fail, outbound);
}

/// Mirrors `NpcSellRules.canSell(item)` + `NpcSellRules.npcBuyPrice`.
pub(super) fn can_sell_item(world_data: &LoadedWorldData, item: &ItemRecord) -> bool {
    let kind = world_data
        .static_world
        .get_item_meta(item.self_id)
        .map(|m| m.kind.as_str());
    l2_items_core::eligibility::is_npc_sellable_item(
        item.self_id,
        item.amount,
        item.equipped,
        i32::from(item.class2),
        kind,
        false,
    ) && !l2_siege_core::olympiad::is_hero_weapon_id(i64::from(item.self_id))
        && !super::olympiad::is_hero_circlet(item.self_id)
}

pub(super) fn sell_unit_price(world_data: &LoadedWorldData, self_id: u32) -> i64 {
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

pub(super) fn build_sell_rows_and_map(
    world_data: &LoadedWorldData,
    state: &WorldState,
    store: &crate::persistence::WorldStore,
    char_id: i64,
    items: &[ItemRecord],
    login_max_item_id: i64,
) -> (Vec<f64>, HashMap<i64, (u32, i64)>) {
    let mut sellable: Vec<&ItemRecord> = items
        .iter()
        .filter(|it| {
            can_sell_item(world_data, it)
                && !super::summon::is_pet_control_item_locked(state, store, char_id, it.id)
        })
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

/// Enforces ownership and active service checks on castle chamberlain,
/// mercenary manager, and clan hall manager shops.
fn check_restricted_shop_access(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    char_id: i64,
    npc_self_id: u32,
) -> Result<(), &'static str> {
    if let Some(castle_id) = super::siege::chamberlain_castle_id(world_data, npc_self_id)
        .or_else(|| world_data.castle_services.role_castle_id("mercenary", npc_self_id))
    {
        let clan_id = match store.lock() {
            Ok(st) => st.character_by_id(char_id).map_or(0, |ch| ch.clan_id),
            Err(err) => {
                eprintln!(
                    "l2-server: store lock poisoned during restricted shop check for npc {npc_self_id}: {err}"
                );
                return Err("Castle shop is temporarily unavailable.");
            }
        };
        if !super::siege::is_castle_owner(state, castle_id, clan_id) {
            return Err("Only the castle owner clan may purchase from this shop.");
        }
        return Ok(());
    }
    if matches!(npc_self_id, 12256 | 12321) {
        return Err("Only the castle owner clan may purchase from this shop.");
    }
    if let Some(hall) = world_data
        .clan_halls
        .iter()
        .find(|h| h.manager_ids.contains(&npc_self_id))
    {
        let now_sec = state.epoch_now_ms() / 1000;
        let st = match store.lock() {
            Ok(st) => st,
            Err(err) => {
                eprintln!(
                    "l2-server: store lock poisoned during clan hall shop check for npc {npc_self_id}: {err}"
                );
                return Err("Clan hall shop is temporarily unavailable.");
            }
        };
        let clan_id = st
            .character_by_id(char_id)
            .map(|ch| ch.clan_id)
            .unwrap_or(0);
        let Some(row) = st.clan_hall_by_id(hall.id) else {
            return Err("Only the clan hall owner may purchase from this shop.");
        };
        if clan_id <= 0 || row.owner_clan_id != clan_id {
            return Err("Only the clan hall owner may purchase from this shop.");
        }
        if row.item_level <= 0 || !super::clan_hall::service_is_active(row.service_due_at, now_sec)
        {
            return Err("The clan hall item creation service is not active.");
        }
    }
    Ok(())
}

/// Returns `true` when `npc_self_id` is an owner/lease-gated shop that this
/// session is not currently allowed to purchase from (so greetings hide `buy-shop`).
pub(super) fn is_restricted_shop_blocked(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    conn_id: u64,
    npc_self_id: u32,
) -> bool {
    let char_id = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .map_or(0, |a| a.char_id);
    check_restricted_shop_access(world_data, store, state, char_id, npc_self_id).is_err()
}

/// Handles `bypass -h buy-shop <npc|fallback>` (`BuyShop.js`).
pub(super) fn handle_bypass_buy_shop(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, actor_name, active_talk)) = state.sessions.get_mut(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        s.active_npc_shop = None;
        s.active_npc_sell_shop = None;
        Some((actor.char_id, actor.name.clone(), s.active_npc_talk.clone()))
    }) else {
        return;
    };
    if super::teleport::refuse_karma_town_service(
        &runtime.world_data,
        state,
        conn_id,
        active_talk.as_ref().map_or(0, |t| t.object_id),
        outbound,
    ) {
        return;
    }
    if let Some(talk) = active_talk.as_ref()
        && let Err(msg) = check_restricted_shop_access(
            &runtime.world_data,
            &runtime.store,
            state,
            char_id,
            talk.self_id,
        )
    {
        reject_with_speak(state, conn_id, char_id, &actor_name, msg, outbound);
        return;
    }

    let key = parts.get(1).copied().unwrap_or("");
    let mut entries: Vec<(u32, Option<f64>)> = if key == "npc" {
        let talk_id = active_talk.as_ref().map(|t| t.self_id).unwrap_or(0);
        let list = npc_shop_buy_lists::fetch_for_npc(talk_id as i32);
        if !list.is_empty() {
            list.into_iter()
                .filter_map(|e| u32::try_from(e.self_id).ok().map(|id| (id, e.base_price)))
                .collect()
        } else if l2_items_core::fishing::is_fisherman_npc(talk_id) {
            FISHERMAN_SHOP_ITEM_IDS.iter().map(|&id| (id, None)).collect()
        } else {
            Vec::new()
        }
    } else {
        npc_shop_buy_lists::fetch_fallback(key)
            .into_iter()
            .filter_map(|e| u32::try_from(e.self_id).ok().map(|id| (id, e.base_price)))
            .collect()
    };
    if entries.is_empty() {
        entries = npc_shop_buy_lists::fetch_fallback("grocer")
            .into_iter()
            .filter_map(|e| u32::try_from(e.self_id).ok().map(|id| (id, e.base_price)))
            .collect();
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

    // `BuyShop.js` takes the castle tax quote at open: each displayed price
    // adds the per-item floor tax (which may differ from the aggregate charge).
    let castle_quote = active_talk
        .as_ref()
        .and_then(|talk| npc_shop_tax_quote(state, talk.object_id));

    let Some(session) = state.sessions.get_mut(&conn_id) else {
        return;
    };

    let mut prices = HashMap::with_capacity(entries.len());
    let mut base_prices = HashMap::with_capacity(entries.len());
    let mut seen_item_ids = HashSet::with_capacity(entries.len());
    let mut rows = Vec::with_capacity(entries.len() * PURCHASE_LIST_F64_STRIDE);
    for (self_id, entry_base_price) in entries {
        if !seen_item_ids.insert(self_id) {
            continue;
        }
        let Some(wire) = runtime.world_data.item_wire.get(&self_id) else {
            continue;
        };
        let base_price = scale_npc_price(l2_items_core::shop_rules::resolve_shop_base_price(
            entry_base_price,
            wire.price,
        ));
        let price = match castle_quote {
            Some(quote) => display_price_at_rate(base_price, quote.rate),
            None => base_price,
        };
        prices.insert(self_id, price);
        base_prices.insert(self_id, base_price);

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
        base_prices,
        castle_tax: castle_quote,
        is_admin: false,
        default_enchant: 0,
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
    if super::teleport::refuse_karma_town_service(
        &runtime.world_data,
        state,
        conn_id,
        active_talk.as_ref().map_or(0, |t| t.object_id),
        outbound,
    ) {
        return;
    }

    let (adena, rows, item_map) = {
        let Ok(st) = runtime.store.lock() else {
            return;
        };
        let Some(ch) = st.character_by_id(char_id) else {
            return;
        };
        let (rows, item_map) = build_sell_rows_and_map(
            &runtime.world_data,
            state,
            &st,
            char_id,
            &ch.items,
            login_max_item_id,
        );
        (total_adena_of(&ch.items).0, rows, item_map)
    };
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
        if !shop.is_admin
            && super::teleport::refuse_karma_town_service(
                &self.world_data,
                state,
                conn_id,
                shop.npc_object_id,
                outbound,
            )
        {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.active_npc_shop = None;
            }
            return;
        }
        if !shop.is_admin
            && let Err(msg) = check_restricted_shop_access(
                &self.world_data,
                &self.store,
                state,
                char_id,
                shop.npc_self_id,
            )
        {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.active_npc_shop = None;
            }
            reject_with_speak(state, conn_id, char_id, &actor_name, msg, outbound);
            return;
        }
        if req.list_id <= 0 || (req.list_id as u32) != shop.list_id {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let taxed = shop.castle_tax;
        let current_quote = npc_shop_tax_quote(state, shop.npc_object_id);
        if !shop.is_admin && taxed.is_some() {
            // `CastleServices.purchaseTaxedShop` validate(): active shop/talk,
            // merchant proximity, living player, owner and effective rate.
            if !is_nearby_npc_talk(state, conn_id, shop.npc_self_id, shop.npc_object_id, true)
                || quote_changed(taxed.as_ref(), current_quote.as_ref())
            {
                reject_with_speak(
                    state,
                    conn_id,
                    char_id,
                    &actor_name,
                    SHOP_QUOTE_CHANGED,
                    outbound,
                );
                return;
            }
        } else if !shop.is_admin {
            if !is_nearby_npc_talk(state, conn_id, shop.npc_self_id, shop.npc_object_id, true) {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            // `Purchase.js` untaxed path re-runs shopTaxes and rejects a shop
            // that has become taxed since the buy list was opened.
            if current_quote.is_some() {
                reject_with_speak(
                    state,
                    conn_id,
                    char_id,
                    &actor_name,
                    SHOP_QUOTE_CHANGED,
                    outbound,
                );
                return;
            }
        }
        if req.items_flat.is_empty() || req.items_flat.len() % 2 != 0 {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if taxed.is_some() && req.items_flat.len() / 2 > TAXED_SHOP_MAX_LINES {
            reject_with_speak(
                state,
                conn_id,
                char_id,
                &actor_name,
                "Invalid shop order.",
                outbound,
            );
            return;
        }

        let mut basket: Vec<(u32, i64)> = Vec::with_capacity(req.items_flat.len() / 2);
        let mut taxed_counts: HashMap<u32, i64> = HashMap::new();
        for pair in req.items_flat.chunks_exact(2) {
            let Ok(self_id) = u32::try_from(pair[0]) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let amount = i64::from(pair[1]);
            if amount < 1 {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            if taxed.is_some() {
                // `purchaseTaxedShop`: items must be in the open list and not
                // Adena (57); each and aggregate count is bounded to 5000.
                if self_id == 0
                    || self_id == ADENA_ITEM_ID
                    || !shop.base_prices.contains_key(&self_id)
                {
                    reject_with_speak(
                        state,
                        conn_id,
                        char_id,
                        &actor_name,
                        "Unknown shop item.",
                        outbound,
                    );
                    return;
                }
                let next_count = taxed_counts
                    .get(&self_id)
                    .copied()
                    .unwrap_or(0)
                    .saturating_add(amount);
                if amount > TAXED_SHOP_MAX_PER_ITEM || next_count > TAXED_SHOP_MAX_PER_ITEM {
                    reject_with_speak(
                        state,
                        conn_id,
                        char_id,
                        &actor_name,
                        "Enter a valid whole amount.",
                        outbound,
                    );
                    return;
                }
                taxed_counts.insert(self_id, next_count);
            } else {
                if self_id == 0 {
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
            }
            basket.push((self_id, amount));
        }

        enum RejectKind {
            ActionFailed,
            NoAdena,
            InsufficientAdena { required: i64, available: i64 },
        }

        // Taxed purchases settle the castle share against the state validated
        // above; snapshots are applied in memory only after the SQL transaction
        // (Adena debit, delivery, treasury and income) commits.
        let mut applied_finances: Vec<(u32, i64)> = Vec::new();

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
            let mut slot_rows: Vec<l2_items_core::shop_rules::InventorySlotItem> =
                Vec::with_capacity(ch.items.len());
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
                    stack_totals.insert(item.self_id, prev.saturating_add(item.amount));
                }
                slot_rows.push(l2_items_core::shop_rules::InventorySlotItem {
                    self_id: item.self_id,
                    stackable,
                    amount: item.amount,
                    equipped: item.equipped,
                });
            }
            let slot_summary = l2_items_core::shop_rules::account_inventory_slots(&slot_rows);
            let mut slots: usize = slot_summary
                .stack_kinds
                .saturating_add(slot_summary.non_stack_slots);

            let mut added_mass = 0.0f64;
            let mut subtotal: i64 = 0;
            if taxed.is_none() {
                let buy_lines: Vec<l2_items_core::shop_rules::ShopBuyLine> = basket
                    .iter()
                    .map(|&(self_id, amount)| {
                        let known = self.world_data.item_wire.contains_key(&self_id);
                        let unit_price = shop.prices.get(&self_id).copied().unwrap_or(-1);
                        l2_items_core::shop_rules::ShopBuyLine {
                            amount,
                            unit_price,
                            known,
                            active_unit_price: None,
                        }
                    })
                    .collect();
                let admission = l2_items_core::shop_rules::check_shop_buy_admission(
                    shop.is_admin,
                    Some(i64::from(req.list_id)),
                    Some(i64::from(shop.list_id)),
                    &buy_lines,
                    total_adena,
                );
                if admission.allowed || admission.reason == Some("insufficient-adena") {
                    subtotal = admission.total.unwrap_or(0);
                } else {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
            }
            let mut add_specs = Vec::with_capacity(basket.len());

            for &(self_id, amount) in &basket {
                let Some(wire) = self.world_data.item_wire.get(&self_id) else {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                };
                if taxed.is_some() {
                    let Some(unit_price) = shop.base_prices.get(&self_id).copied() else {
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
                    let Some(next_subtotal) = unit_price
                        .checked_mul(amount)
                        .and_then(|line| subtotal.checked_add(line))
                        .filter(|&v| v <= CASTLE_MAX_ADENA)
                    else {
                        reject_with_speak(
                            state,
                            conn_id,
                            char_id,
                            &actor_name,
                            "Enter a valid whole amount.",
                            outbound,
                        );
                        return;
                    };
                    subtotal = next_subtotal;
                }

                if wire.stackable {
                    let prev = stack_totals.get(&self_id).copied().unwrap_or(0);
                    if !l2_items_core::shop_rules::stack_add_within_cap(prev, amount) {
                        let fail = encode_action_failed();
                        queue_send(&mut state.sessions, conn_id, &fail, outbound);
                        return;
                    }
                    let next_amt = prev + amount;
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
                    enchant: if shop.is_admin && !wire.stackable {
                        shop.default_enchant.max(0)
                    } else {
                        0
                    },
                    slot: wire.slot as i32,
                    stackable: wire.stackable,
                });
            }

            let (total_cost, finance_updates, income_entries): (
                i64,
                Vec<CastleFinanceUpdate>,
                Vec<CastleTaxIncomeEntry>,
            ) = if let Some(quote) = taxed {
                let Some(planned) = plan_castle_tax_settlement(state, quote, subtotal) else {
                    if purchase_charge(subtotal, quote.rate, quote.rate).is_none() {
                        reject_with_speak(
                            state,
                            conn_id,
                            char_id,
                            &actor_name,
                            "Enter a valid whole amount.",
                            outbound,
                        );
                    } else {
                        let fail = encode_action_failed();
                        queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    }
                    return;
                };
                planned
            } else {
                (subtotal, Vec::new(), Vec::new())
            };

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
            } else if taxed.is_some() {
                match st.purchase_from_npc_with_castle_finance(
                    char_id,
                    total_cost,
                    &add_specs,
                    &finance_updates,
                    &income_entries,
                ) {
                    Ok(_) => {
                        applied_finances.extend(
                            finance_updates
                                .iter()
                                .map(|update| (update.castle_id as u32, update.treasury)),
                        );
                        Ok(())
                    }
                    Err(_) => Err(RejectKind::ActionFailed),
                }
            } else {
                match st.purchase_from_npc(char_id, total_cost, &add_specs) {
                    Ok(_) => Ok(()),
                    Err(_) => Err(RejectKind::ActionFailed),
                }
            }
        };

        match outcome {
            Ok(()) => {
                apply_castle_finance_updates(state, &applied_finances);
                applied_finances.clear();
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
        if super::teleport::refuse_karma_town_service(
            &self.world_data,
            state,
            conn_id,
            shop.npc_object_id,
            outbound,
        ) {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.active_npc_sell_shop = None;
            }
            return;
        }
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
                let pet_locked =
                    super::summon::is_pet_control_item_locked(state, &st, char_id, object_id);
                let kind = self
                    .world_data
                    .static_world
                    .get_item_meta(item.self_id)
                    .map(|m| m.kind.as_str());
                if !l2_items_core::eligibility::is_npc_sellable_item(
                    item.self_id,
                    item.amount,
                    item.equipped,
                    i32::from(item.class2),
                    kind,
                    pet_locked,
                ) || item.self_id != self_id
                    || offered_self_id != self_id
                    || amount > item.amount
                    || unit_price < 0
                    || super::olympiad::is_hero_weapon_untradeable(item.self_id)
                    || super::olympiad::is_hero_circlet(item.self_id)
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
        let (rows, new_map) = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            build_sell_rows_and_map(
                &self.world_data,
                state,
                &st,
                char_id,
                &updated_items,
                login_max_item_id,
            )
        };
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
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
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
        assert_eq!(item_count, 30);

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

    fn initialize_taxable_castles(
        state: &mut WorldState,
        runtime: &GameRuntime,
        gludio_owner: Option<i64>,
        gludio_tax: i64,
        gludio_treasury: i64,
        aden_owner: Option<i64>,
        aden_tax: i64,
        aden_treasury: i64,
    ) {
        super::siege::ensure_castles_initialized(&mut state.sim, &runtime.store, 0);
        for castle in &mut state.sim.sieges {
            match castle.id {
                1 => {
                    castle.owner_clan_id = gludio_owner;
                    castle.tax_percent = gludio_tax;
                    castle.treasury = gludio_treasury;
                }
                5 => {
                    castle.owner_clan_id = aden_owner;
                    castle.tax_percent = aden_tax;
                    castle.treasury = aden_treasury;
                }
                _ => {}
            }
        }
    }

    fn set_castle(
        state: &mut WorldState,
        castle_id: u32,
        owner: Option<i64>,
        tax_percent: i64,
        treasury: i64,
    ) {
        let castle = state
            .sim
            .sieges
            .iter_mut()
            .find(|c| c.id == castle_id)
            .expect("castle exists");
        castle.owner_clan_id = owner;
        castle.tax_percent = tax_percent;
        castle.treasury = treasury;
    }

    fn open_buy_shop(
        runtime: &GameRuntime,
        state: &mut WorldState,
        conn_id: u64,
    ) -> (u32, HashMap<u32, i64>) {
        let mut out = Vec::new();
        runtime.on_html_link(state, conn_id, "buy-shop npc", &mut out);
        let pkts = packets_from(&out);
        assert_eq!(
            pkts.iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x11, 0x25]
        );
        let mut r = PacketReader::new(&pkts[0]);
        let _adena = r.read_d().unwrap();
        let list_id = r.read_d().unwrap() as u32;
        let count = r.read_h().unwrap();
        let mut prices = HashMap::new();
        for _ in 0..count {
            // 32-byte PurchaseList row: class1, id, selfId, amount, class2,
            // unknown, bodyPart, enchant, pad, pad, price.
            let _class1 = r.read_h().unwrap();
            let _temp_id = r.read_d().unwrap();
            let self_id = r.read_d().unwrap() as u32;
            let _amount = r.read_d().unwrap();
            let _class2 = r.read_h().unwrap();
            let _unknown = r.read_h().unwrap();
            let _body = r.read_d().unwrap();
            let _enchant = r.read_h().unwrap();
            let _pad1 = r.read_h().unwrap();
            let _pad2 = r.read_h().unwrap();
            let price = r.read_d().unwrap() as i64;
            prices.insert(self_id, price);
        }
        (list_id, prices)
    }

    fn open_sell_shop(
        runtime: &GameRuntime,
        state: &mut WorldState,
        conn_id: u64,
    ) -> Vec<(u32, i64)> {
        let mut out = Vec::new();
        runtime.on_html_link(state, conn_id, "sell-shop", &mut out);
        let pkts = packets_from(&out);
        assert_eq!(
            pkts.iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x10, 0x25]
        );
        let mut r = PacketReader::new(&pkts[0]);
        let _adena = r.read_d().unwrap();
        let _list_id = r.read_d().unwrap();
        let count = r.read_h().unwrap();
        let mut rows = Vec::new();
        for _ in 0..count {
            // 32-byte SellList row: class1, objectId, selfId, amount, class2,
            // unknown, bodyPart, pad, pad, pad, price.
            let _class1 = r.read_h().unwrap();
            let _object_id = r.read_d().unwrap();
            let self_id = r.read_d().unwrap() as u32;
            let _amount = r.read_d().unwrap();
            let _class2 = r.read_h().unwrap();
            let _unknown = r.read_h().unwrap();
            let _body = r.read_d().unwrap();
            let _pad1 = r.read_h().unwrap();
            let _pad2 = r.read_h().unwrap();
            let _pad3 = r.read_h().unwrap();
            let price = r.read_d().unwrap() as i64;
            rows.push((self_id, price));
        }
        rows
    }

    fn buy_one_line(
        runtime: &GameRuntime,
        state: &mut WorldState,
        conn_id: u64,
        list_id: u32,
        self_id: u32,
        amount: i32,
    ) -> Vec<u8> {
        let mut out = Vec::new();
        runtime.on_purchase(
            state,
            conn_id,
            Some(PurchaseRequest {
                list_id: list_id as i32,
                items_flat: vec![self_id as i32, amount],
            }),
            &mut out,
        );
        packets_from(&out).iter().map(|p| p[0]).collect()
    }

    fn adena_of(runtime: &GameRuntime, char_id: i64) -> i64 {
        let db = runtime.store.lock().unwrap();
        total_adena_of(&db.character_by_id(char_id).unwrap().items).0
    }

    #[test]
    fn castle_tax_purchase_charges_aggregate_tax_and_credits_treasury() {
        let (_temp, runtime, conn_id, char_id, _lector_id) = setup_lector_shop_runtime();
        let mut state = runtime.state.lock().unwrap();
        initialize_taxable_castles(&mut state, &runtime, Some(10), 15, 0, None, 15, 0);
        let (list_id, prices) = open_buy_shop(&runtime, &mut state, conn_id);
        // Short Sword base 883; displayed price adds floor(883 * 15 / 100) = 132.
        assert_eq!(prices.get(&1), Some(&1015));
        // Three swords: displayed sum 3 * 1015 = 3045, aggregate charge
        // 2649 + floor(2649 * 15 / 100) = 2649 + 397 = 3046.
        // Gludio sysget_rate = 40% (Aden unowned): credited gross = trunc(397 * 60 / 100) = 238.
        assert_eq!(
            buy_one_line(&runtime, &mut state, conn_id, list_id, 1, 3),
            vec![0x04, 0x1b]
        );
        assert_eq!(adena_of(&runtime, char_id), 5000 - 3046);
        let gludio = state.sim.sieges.iter().find(|c| c.id == 1).unwrap();
        assert_eq!((gludio.tax_percent, gludio.treasury), (15, 238));
        let aden = state.sim.sieges.iter().find(|c| c.id == 5).unwrap();
        assert_eq!(aden.treasury, 0);
        let now_ms = state.epoch_now_ms();
        let income = runtime
            .store
            .lock()
            .unwrap()
            .castle_tax_income_24h(now_ms)
            .unwrap();
        assert_eq!(income.get(&1), Some(&238));
        assert!(!income.contains_key(&5));
        let live = super::super::observer_bridge::build_live(
            &state,
            &runtime.world_data,
            now_ms.max(0) as u64,
            &runtime.store,
        );
        let gludio_row = live.sieges.iter().find(|row| row["id"] == 1).unwrap();
        assert_eq!(gludio_row["taxRate"], 15);
        assert_eq!(gludio_row["treasury"], 238);
        assert_eq!(gludio_row["taxIncome24h"], 238);
        let aden_row = live.sieges.iter().find(|row| row["id"] == 5).unwrap();
        assert_eq!(aden_row["taxRate"], 0);
        assert_eq!(aden_row["treasury"], 0);
        assert_eq!(aden_row["taxIncome24h"], 0);
        // Persisted tax/treasury reload into a fresh living world.
        let mut restored = WorldSim::default();
        super::siege::ensure_castles_initialized(&mut restored, &runtime.store, 0);
        let restored_gludio = restored.sieges.iter().find(|c| c.id == 1).unwrap();
        assert_eq!((restored_gludio.tax_percent, restored_gludio.treasury), (15, 238));
        // NPC sale in a taxed territory stays untaxed: item base 768 halves to 384.
        let sell_rows = open_sell_shop(&runtime, &mut state, conn_id);
        assert!(
            sell_rows.iter().any(|&(self_id, price)| self_id == 1 && price == 384),
            "sell_rows = {sell_rows:?}"
        );
        let sword_id = {
            let db = runtime.store.lock().unwrap();
            let ch = db.character_by_id(char_id).unwrap();
            ch.items.iter().find(|it| it.self_id == 1).unwrap().id
        };
        let mut out_sell = Vec::new();
        runtime.on_sell(&mut state, conn_id, Some(vec![sword_id as i32, 1, 1]), &mut out_sell);
        assert_eq!(
            packets_from(&out_sell).iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x04, 0x1b, 0x10]
        );
        assert_eq!(adena_of(&runtime, char_id), 5000 - 3046 + 384);
        assert_eq!(
            state.sim.sieges.iter().find(|c| c.id == 1).unwrap().treasury,
            238
        );
    }

    #[test]
    fn castle_tax_quote_invalidates_on_appearance_owner_tax_limit_and_range() {
        let (_temp, runtime, conn_id, char_id, _lector_id) = setup_lector_shop_runtime();
        let mut state = runtime.state.lock().unwrap();
        initialize_taxable_castles(&mut state, &runtime, None, 15, 0, None, 15, 0);
        // 1) Opened untaxed (ownerless), then the castle becomes owned/taxed.
        let (mut list_id, prices) = open_buy_shop(&runtime, &mut state, conn_id);
        assert_eq!(prices.get(&1), Some(&883));
        set_castle(&mut state, 1, Some(10), 15, 0);
        assert_eq!(
            buy_one_line(&runtime, &mut state, conn_id, list_id, 1, 1),
            vec![0x4a, 0x25]
        );
        assert_eq!(adena_of(&runtime, char_id), 5000);
        assert_eq!(
            state.sim.sieges.iter().find(|c| c.id == 1).unwrap().treasury,
            0
        );
        // 2) Reopen taxed; an owner change invalidates even at the same rate.
        (list_id, _) = open_buy_shop(&runtime, &mut state, conn_id);
        set_castle(&mut state, 1, Some(11), 15, 0);
        assert_eq!(
            buy_one_line(&runtime, &mut state, conn_id, list_id, 1, 1),
            vec![0x4a, 0x25]
        );
        assert_eq!(adena_of(&runtime, char_id), 5000);
        // 3) Reopen taxed; a rate change invalidates.
        (list_id, _) = open_buy_shop(&runtime, &mut state, conn_id);
        set_castle(&mut state, 1, Some(11), 5, 0);
        assert_eq!(
            buy_one_line(&runtime, &mut state, conn_id, list_id, 1, 1),
            vec![0x4a, 0x25]
        );
        assert_eq!(adena_of(&runtime, char_id), 5000);
        // 4) Reopened at 5%: display 883 + 44 = 927 and charge 927;
        // Gludio sysget_rate = 40% (Aden unowned) credits trunc(44 * 60 / 100) = 26.
        let (list_id, prices) = open_buy_shop(&runtime, &mut state, conn_id);
        assert_eq!(prices.get(&1), Some(&927));
        assert_eq!(
            buy_one_line(&runtime, &mut state, conn_id, list_id, 1, 1),
            vec![0x04, 0x1b]
        );
        assert_eq!(adena_of(&runtime, char_id), 5000 - 927);
        assert_eq!(
            state.sim.sieges.iter().find(|c| c.id == 1).unwrap().treasury,
            26
        );
        // 5) Seven Signs Strife lowers the ceiling: opened at 20% under the 15%
        // no-Strife limit (effective 15), then Dusk (5%) invalidates the quote.
        set_castle(&mut state, 1, Some(11), 20, 26);
        let (list_id, prices) = open_buy_shop(&runtime, &mut state, conn_id);
        assert_eq!(prices.get(&1), Some(&1015));
        state.sim.seven_signs.period = 3;
        state.sim.seven_signs.winner = 1;
        state.sim.seven_signs.owners[3] = 1;
        assert_eq!(
            buy_one_line(&runtime, &mut state, conn_id, list_id, 1, 1),
            vec![0x4a, 0x25]
        );
        assert_eq!(adena_of(&runtime, char_id), 5000 - 927);
        // 6) Dawn (25%) makes the 20% rate effective; far range speaks the quote
        // message for a taxed shop, and moving back in range succeeds.
        // Tax 176 -> Gludio credited trunc(176 * 60 / 100) = 105.
        state.sim.seven_signs.winner = 2;
        state.sim.seven_signs.owners[3] = 2;
        let (list_id, prices) = open_buy_shop(&runtime, &mut state, conn_id);
        assert_eq!(prices.get(&1), Some(&1059));
        let _ = state
            .hot_world
            .set_position(char_id as u32, -85000.0, 243267.0, -3717.0);
        assert_eq!(
            buy_one_line(&runtime, &mut state, conn_id, list_id, 1, 1),
            vec![0x4a, 0x25]
        );
        let _ = state
            .hot_world
            .set_position(char_id as u32, -86360.0, 243267.0, -3717.0);
        assert_eq!(
            buy_one_line(&runtime, &mut state, conn_id, list_id, 1, 1),
            vec![0x04, 0x1b]
        );
        assert_eq!(adena_of(&runtime, char_id), 5000 - 927 - 1059);
        assert_eq!(
            state.sim.sieges.iter().find(|c| c.id == 1).unwrap().treasury,
            26 + 105
        );
    }

    #[test]
    fn castle_tax_treasury_cap_and_aden_tribute() {
        let (_temp, runtime, conn_id, char_id, _lector_id) = setup_lector_shop_runtime();
        let mut state = runtime.state.lock().unwrap();
        initialize_taxable_castles(
            &mut state,
            &runtime,
            Some(10),
            15,
            CASTLE_MAX_ADENA - 5,
            Some(20),
            5,
            100,
        );
        let (list_id, prices) = open_buy_shop(&runtime, &mut state, conn_id);
        assert_eq!(prices.get(&1), Some(&1015));
        // Base 883, tax 132. Gludio sysget_rate = 40% -> gross = trunc(132 * 60 / 100) = 79.
        // Parent Aden tribute_rate = 25% -> tribute = trunc(79 * 25 / 100) = 19 (ignores Aden tax_pct=5);
        // seller share = 60, capped at the remaining 5 treasury room.
        assert_eq!(
            buy_one_line(&runtime, &mut state, conn_id, list_id, 1, 1),
            vec![0x04, 0x1b]
        );
        assert_eq!(adena_of(&runtime, char_id), 5000 - 1015);
        {
            let sieges = &state.sim.sieges;
            assert_eq!(
                sieges.iter().find(|c| c.id == 1).unwrap().treasury,
                CASTLE_MAX_ADENA
            );
            assert_eq!(sieges.iter().find(|c| c.id == 5).unwrap().treasury, 119);
        }
        let now_ms = state.epoch_now_ms();
        let income = runtime
            .store
            .lock()
            .unwrap()
            .castle_tax_income_24h(now_ms)
            .unwrap();
        assert_eq!(income.get(&1), Some(&5));
        assert_eq!(income.get(&5), Some(&19));
        let live = super::super::observer_bridge::build_live(
            &state,
            &runtime.world_data,
            now_ms.max(0) as u64,
            &runtime.store,
        );
        let gludio_row = live.sieges.iter().find(|row| row["id"] == 1).unwrap();
        assert_eq!(gludio_row["treasury"], CASTLE_MAX_ADENA);
        assert_eq!(gludio_row["taxIncome24h"], 5);
        let aden_row = live.sieges.iter().find(|row| row["id"] == 5).unwrap();
        assert_eq!(aden_row["taxRate"], 5);
        assert_eq!(aden_row["treasury"], 119);
        assert_eq!(aden_row["taxIncome24h"], 19);
        // Seller treasury is full and Aden has room for only 2 of its 19 tribute:
        // seller credited 0, Aden credited 2; the capped 17 is not redirected.
        set_castle(&mut state, 5, Some(20), 5, CASTLE_MAX_ADENA - 2);
        let (list_id, _) = open_buy_shop(&runtime, &mut state, conn_id);
        assert_eq!(
            buy_one_line(&runtime, &mut state, conn_id, list_id, 1, 1),
            vec![0x04, 0x1b]
        );
        assert_eq!(adena_of(&runtime, char_id), 5000 - 2 * 1015);
        {
            let sieges = &state.sim.sieges;
            assert_eq!(
                sieges.iter().find(|c| c.id == 1).unwrap().treasury,
                CASTLE_MAX_ADENA
            );
            assert_eq!(
                sieges.iter().find(|c| c.id == 5).unwrap().treasury,
                CASTLE_MAX_ADENA
            );
        }
        let now_ms = state.epoch_now_ms();
        let income = runtime
            .store
            .lock()
            .unwrap()
            .castle_tax_income_24h(now_ms)
            .unwrap();
        assert_eq!(income.get(&1), Some(&5));
        assert_eq!(income.get(&5), Some(&21));
        // Tiny tax absorbed by Giran sysget_rate=75% produces zero DB finance/income updates.
        let (giran_updates, giran_income) = plan_castle_tax_distribution(
            &state,
            ShopTaxQuote {
                castle_id: 3,
                owner_clan_id: 10,
                rate: 15,
            },
            1,
        )
        .unwrap();
        assert!(giran_updates.is_empty());
        assert!(giran_income.is_empty());
    }

    #[test]
    fn restricted_shops_enforce_owner_and_active_service_lease() {
        let (_temp, runtime, conn_id, char_id, _) = setup_lector_shop_runtime();
        let mut state = runtime.state.lock().unwrap();
        let (px, py, pz) = {
            let s = state.hot_world.get_entity(char_id as u32).unwrap();
            (s.x.round() as i32, s.y.round() as i32, s.z.round() as i32)
        };
        runtime
            .store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                AddItemSpec {
                    self_id: 57,
                    name: "Adena".to_string(),
                    amount: 1_000_000,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        let owner_clan = runtime
            .store
            .lock()
            .unwrap()
            .create_clan("ShopOwnerClan", char_id)
            .unwrap();
        let enemy_clan_id = owner_clan.id + 99;
        let talk_npc = |rt: &GameRuntime, st: &mut WorldState, npc_id: u32| -> u32 {
            let oid = super::super::teleport::tests::spawn_npc_in_world(&rt.world_data, st, npc_id, px, py, pz);
            let name = st.npc_world.npcs[&oid].template.name.clone();
            let title = st.npc_world.npcs[&oid].template.title.clone();
            st.sessions.get_mut(&conn_id).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                self_id: npc_id, object_id: oid, name, title,
            });
            oid
        };
        let first_html = |cmds: &[OutboundCmd]| -> String {
            packets_from(cmds)
                .iter()
                .find_map(|p| {
                    if p.first() == Some(&0x0f) {
                        let mut r = PacketReader::new(p);
                        let _ = r.read_d();
                        r.read_s().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or_default()
        };
        let ops = |cmds: &[OutboundCmd]| -> Vec<u8> {
            packets_from(cmds).into_iter().map(|p| p[0]).collect()
        };
        let first_buy_item = |npc_id: u32| -> i32 {
            npc_shop_buy_lists::fetch_for_npc(npc_id as i32)[0].self_id
        };

        // 1. Chamberlain (12252, castle 1) & Mercenary Manager (12316, castle 1): enemy clan blocked on npc, grocer, and direct on_purchase.
        super::siege::ensure_castles_initialized(&mut state.sim, &runtime.store, 0);
        set_castle(&mut state, 1, Some(enemy_clan_id), 0, 0);
        for npc_id in [12252u32, 12316u32, 12256u32] {
            let oid = talk_npc(&runtime, &mut state, npc_id);
            let mut out = Vec::new();
            runtime.on_html_link(&mut state, conn_id, "buy-shop npc", &mut out);
            assert!(!ops(&out).contains(&0x11), "enemy/unassigned must not open shop on {npc_id}");
            out.clear();
            runtime.on_html_link(&mut state, conn_id, "buy-shop grocer", &mut out);
            assert!(!ops(&out).contains(&0x11), "fallback key must not bypass restriction on {npc_id}");
            if npc_id == 12252 {
                out.clear();
                super::super::siege::castle_service_npc_talk(&runtime.world_data, &runtime.store, &mut state, conn_id, oid, npc_id, &mut out);
                assert!(!first_html(&out).contains("buy-shop"), "non-owner chamberlain HTML must hide buy-shop");
            }
            // Stale active_npc_shop spoof check directly on on_purchase.
            let item_id = first_buy_item(npc_id) as u32;
            state.sessions.get_mut(&conn_id).unwrap().active_npc_shop = Some(ActiveNpcShop {
                list_id: 777,
                npc_self_id: npc_id,
                npc_object_id: oid,
                prices: HashMap::from([(item_id, 100)]),
                base_prices: HashMap::from([(item_id, 100)]),
                castle_tax: None,
                is_admin: false,
                default_enchant: 0,
            });
            out.clear();
            runtime.on_purchase(
                &mut state,
                conn_id,
                Some(PurchaseRequest { list_id: 777, items_flat: vec![item_id as i32, 1] }),
                &mut out,
            );
            assert!(!ops(&out).contains(&0x1b), "non-owner direct on_purchase must fail on {npc_id}");
            assert!(state.sessions[&conn_id].active_npc_shop.is_none());
        }

        // Positive control: castle owner can see buy-shop, open PurchaseList, and purchase on 12252 & 12316.
        set_castle(&mut state, 1, Some(owner_clan.id), 0, 0);
        for npc_id in [12252u32, 12316u32] {
            let oid = talk_npc(&runtime, &mut state, npc_id);
            if npc_id == 12252 {
                let mut h_out = Vec::new();
                super::super::siege::castle_service_npc_talk(&runtime.world_data, &runtime.store, &mut state, conn_id, oid, npc_id, &mut h_out);
                assert!(first_html(&h_out).contains("buy-shop"), "owner chamberlain HTML must expose buy-shop");
            }
            let (list_id, _) = open_buy_shop(&runtime, &mut state, conn_id);
            let item_id = first_buy_item(npc_id) as u32;
            let buy_ops = buy_one_line(&runtime, &mut state, conn_id, list_id, item_id, 1);
            assert!(buy_ops.contains(&0x1b), "owner must be able to buy from {npc_id}, got {buy_ops:?}");
        }

        // 2. Clan Hall Manager (12833, hall 43): non-owner, inactive item_level=0, expired lease rejected; active owner succeeds.
        let now_sec = state.epoch_now_ms() / 1000;
        let ch_oid = talk_npc(&runtime, &mut state, 12833);
        let write_ch = |owner: i64, item_lv: i64, due_at: i64| {
            runtime.store.lock().unwrap().upsert_clan_hall(&crate::persistence::ClanHallRow {
                hall_id: 43,
                owner_clan_id: owner,
                state: 0,
                item_level: item_lv,
                service_due_at: due_at,
                ..Default::default()
            }).unwrap();
        };
        for (owner, item_lv, due_at, label) in [
            (enemy_clan_id, 2, now_sec + 3600, "enemy"),
            (owner_clan.id, 0, now_sec + 3600, "item_level=0"),
            (owner_clan.id, 2, now_sec - 10, "expired_lease"),
        ] {
            write_ch(owner, item_lv, due_at);
            let mut out = Vec::new();
            super::super::clan_hall::on_npc_talk_clan_hall(&runtime.world_data, &runtime.store, &mut state, conn_id, ch_oid, 12833, &mut out);
            assert!(!first_html(&out).contains("buy-shop"), "{label} CH talk must hide buy-shop");
            out.clear();
            runtime.on_html_link(&mut state, conn_id, "buy-shop npc", &mut out);
            assert!(!ops(&out).contains(&0x11), "{label} CH must reject buy-shop");
            let item_id = first_buy_item(12833) as u32;
            state.sessions.get_mut(&conn_id).unwrap().active_npc_shop = Some(ActiveNpcShop {
                list_id: 778, npc_self_id: 12833, npc_object_id: ch_oid,
                prices: HashMap::from([(item_id, 100)]), base_prices: HashMap::from([(item_id, 100)]),
                castle_tax: None, is_admin: false, default_enchant: 0,
            });
            out.clear();
            runtime.on_purchase(&mut state, conn_id, Some(PurchaseRequest { list_id: 778, items_flat: vec![item_id as i32, 1] }), &mut out);
            assert!(!ops(&out).contains(&0x1b), "{label} CH direct on_purchase must fail");
        }
        write_ch(owner_clan.id, 2, now_sec + 3600);
        let mut h_out = Vec::new();
        super::super::clan_hall::on_npc_talk_clan_hall(&runtime.world_data, &runtime.store, &mut state, conn_id, ch_oid, 12833, &mut h_out);
        assert!(first_html(&h_out).contains("buy-shop"), "active owner CH talk must show buy-shop");
        let (list_id, _) = open_buy_shop(&runtime, &mut state, conn_id);
        let buy_ops = buy_one_line(&runtime, &mut state, conn_id, list_id, first_buy_item(12833) as u32, 1);
        assert!(buy_ops.contains(&0x1b), "active owner CH must buy successfully, got {buy_ops:?}");
    }

    #[test]
    fn purchase_list_deduplicates_item_ids_in_first_seen_order() {
        let (_temp, runtime, conn_id, char_id, _) = setup_lector_shop_runtime();
        let mut state = runtime.state.lock().unwrap();
        let (px, py, pz) = {
            let s = state.hot_world.get_entity(char_id as u32).unwrap();
            (s.x.round() as i32, s.y.round() as i32, s.z.round() as i32)
        };
        let owner_clan = runtime
            .store
            .lock()
            .unwrap()
            .create_clan("DedupOwnerClan", char_id)
            .unwrap();
        super::siege::ensure_castles_initialized(&mut state.sim, &runtime.store, 0);
        set_castle(&mut state, 1, Some(owner_clan.id), 0, 0);
        let now_sec = state.epoch_now_ms() / 1000;
        runtime
            .store
            .lock()
            .unwrap()
            .upsert_clan_hall(&crate::persistence::ClanHallRow {
                hall_id: 43,
                owner_clan_id: owner_clan.id,
                state: 0,
                item_level: 2,
                service_due_at: now_sec + 3600,
                ..Default::default()
            })
            .unwrap();

        let talk_npc = |rt: &GameRuntime, st: &mut WorldState, npc_id: u32| {
            let oid = super::super::teleport::tests::spawn_npc_in_world(&rt.world_data, st, npc_id, px, py, pz);
            let name = st.npc_world.npcs[&oid].template.name.clone();
            let title = st.npc_world.npcs[&oid].template.title.clone();
            st.sessions.get_mut(&conn_id).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                self_id: npc_id,
                object_id: oid,
                name,
                title,
            });
        };

        for npc_id in [12833u32, 12316u32, 7002u32] {
            talk_npc(&runtime, &mut state, npc_id);
            let mut out = Vec::new();
            runtime.on_html_link(&mut state, conn_id, "buy-shop npc", &mut out);
            let pkts = packets_from(&out);
            assert_eq!(
                pkts.iter().map(|p| p[0]).collect::<Vec<_>>(),
                vec![0x11, 0x25],
                "expected PurchaseList for npc {npc_id}"
            );
            let mut r = PacketReader::new(&pkts[0]);
            let _adena = r.read_d().unwrap();
            let _list_id = r.read_d().unwrap();
            let count = r.read_h().unwrap() as usize;
            let mut seen = HashSet::new();
            let mut ordered = Vec::with_capacity(count);
            for _ in 0..count {
                let _class1 = r.read_h().unwrap();
                let _temp_id = r.read_d().unwrap();
                let self_id = r.read_d().unwrap() as u32;
                let _amount = r.read_d().unwrap();
                let _class2 = r.read_h().unwrap();
                let _unknown = r.read_h().unwrap();
                let _body = r.read_d().unwrap();
                let _enchant = r.read_h().unwrap();
                let _pad1 = r.read_h().unwrap();
                let _pad2 = r.read_h().unwrap();
                let _price = r.read_d().unwrap();
                assert!(
                    seen.insert(self_id),
                    "duplicate self_id {self_id} in PurchaseList (0x11) for npc {npc_id}"
                );
                ordered.push(self_id);
            }
            assert!(!ordered.is_empty(), "empty PurchaseList for npc {npc_id}");
        }

        // Unassigned mercenary manager 12321 is blocked on buy-shop, so verify its catalog dedup directly.
        talk_npc(&runtime, &mut state, 12321);
        let mut out_12321 = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "buy-shop npc", &mut out_12321);
        assert!(packets_from(&out_12321).iter().all(|p| p[0] != 0x11));
        let entries_12321 = npc_shop_buy_lists::fetch_for_npc(12321);
        let mut seen_12321 = HashSet::new();
        for entry in &entries_12321 {
            assert!(
                seen_12321.insert(entry.self_id),
                "duplicate self_id {} in shop catalog for npc 12321",
                entry.self_id
            );
        }
        assert!(!entries_12321.is_empty());
    }
}
