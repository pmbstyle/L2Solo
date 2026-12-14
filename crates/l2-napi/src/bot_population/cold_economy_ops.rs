//! Thin, `worker_threads`-safe Node-API bindings for
//! `l2_bot_population_core::cold_economy_ops`.

use l2_bot_population_core::cold_economy_ops::{
    self, BuyBatchRowIn, CapturePackInput, CaptureWatchIn, ClanRowIn, MaterialRowIn,
    OwnBoardLineIn, OwnerSellLineIn, PackCardInput, SellListingIn, UsefulnessVersion, WatchRowIn,
    WishRowIn,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

// ---------------------------------------------------------------------------
// 1. ColdEconomyDecision (`bot_pop_cold_econ_dec_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsWatchIn {
    pub item_id: f64,
    pub amount: f64,
    pub worth: f64,
    pub kind_code: u32,
}

#[napi(object)]
pub struct JsMaterialIn {
    pub item_id: f64,
    pub amount: f64,
}

#[napi(object)]
pub struct JsWishIn {
    pub byte0: u32,
    pub amount: f64,
    pub price: f64,
}

#[napi(object)]
pub struct JsClanIn {
    pub horizon_hours: f64,
    pub hunt_per_hour: f64,
    pub item_id: f64,
    pub value_hours: f64,
}

#[napi(object)]
pub struct JsPackCardIn {
    pub echo_json_len: u32,
    pub updated_at: f64,
    pub risk_weight: f64,
    pub input_hash: u32,
    pub usefulness_pairs: Vec<f64>,
    pub watch: Vec<JsWatchIn>,
    pub materials: Vec<JsMaterialIn>,
    pub wish: Option<JsWishIn>,
    pub clan: Option<JsClanIn>,
    pub shot_json: Option<String>,
    pub activity_json: Option<String>,
    pub weapon_bridge: bool,
    pub max_shot_payload_bytes: u32,
}

#[napi(object)]
pub struct JsCaptureWatchIn {
    pub item_id: f64,
    pub amount: f64,
    pub worth: f64,
    pub value_hours: f64,
    pub kind_present: bool,
    pub kind: Option<String>,
    pub shot_recipe_investment: bool,
}

#[napi(object)]
pub struct JsCapturePairIn {
    pub id: f64,
    pub value: f64,
}

#[napi(object)]
pub struct JsCapturePackIn {
    pub echo_json_len: u32,
    pub updated_at: f64,
    pub risk_weight: f64,
    pub input_key: String,
    pub urgent_key: Option<String>,
    pub wish_present: bool,
    pub wish_kind_present: bool,
    pub wish_kind: Option<String>,
    pub wish_amount: f64,
    pub wish_price: f64,
    pub projection_pairs: Vec<JsCapturePairIn>,
    pub demand_pairs: Vec<JsCapturePairIn>,
    pub watch_list: Vec<JsCaptureWatchIn>,
    pub missing_pairs: Vec<JsCapturePairIn>,
    pub filled_pairs: Vec<JsCapturePairIn>,
    pub clan: Option<JsClanIn>,
    pub shot_json: Option<String>,
    pub activity_json: Option<String>,
    pub weapon_bridge: bool,
    pub max_shot_payload_bytes: u32,
}

#[napi(object)]
pub struct JsWatchOut {
    pub item_id: u32,
    pub amount: f64,
    pub worth: f64,
    pub kind_code: u32,
}

#[napi(object)]
pub struct JsMaterialOut {
    pub item_id: u32,
    pub amount: f64,
}

#[napi(object)]
pub struct JsWishOut {
    pub kind: u32,
    pub amount: f64,
    pub price: f64,
}

#[napi(object)]
pub struct JsClanPlanOut {
    pub item_id: f64,
    pub value_hours: f64,
}

#[napi(object)]
pub struct JsClanOut {
    pub horizon_hours: f64,
    pub hunt_per_hour: f64,
    pub plan: Option<JsClanPlanOut>,
}

#[napi(object)]
pub struct JsActivityJsonOut {
    pub json: String,
    pub weapon_bridge: bool,
}

#[napi(object)]
pub struct JsUsefulnessVersionOut {
    pub kind: String,
    pub hash: Option<f64>,
}

#[napi]
pub fn bot_pop_cold_econ_dec_kind_code(kind: Option<String>) -> u32 {
    u32::from(cold_economy_ops::kind_code(kind.as_deref()))
}

#[napi]
pub fn bot_pop_cold_econ_dec_kind_for(code: f64) -> Option<String> {
    let c = cold_economy_ops::js_to_uint8(code);
    if !code.is_finite() || code.fract() != 0.0 || code < 0.0 || code > 255.0 {
        return None;
    }
    cold_economy_ops::kind_for(c).map(str::to_string)
}

#[napi]
pub fn bot_pop_cold_econ_dec_compact_pack(input: JsPackCardIn) -> Uint8Array {
    let watch: Vec<WatchRowIn> = input
        .watch
        .iter()
        .map(|w| WatchRowIn {
            item_id: w.item_id,
            amount: w.amount,
            worth: w.worth,
            kind_code: (w.kind_code & 0xFF) as u8,
        })
        .collect();
    let materials: Vec<MaterialRowIn> = input
        .materials
        .iter()
        .map(|m| MaterialRowIn {
            item_id: m.item_id,
            amount: m.amount,
        })
        .collect();
    let wish = input.wish.as_ref().map(|w| WishRowIn {
        byte0: (w.byte0 & 0xFF) as u8,
        amount: w.amount,
        price: w.price,
    });
    let clan = input.clan.as_ref().map(|c| ClanRowIn {
        horizon_hours: c.horizon_hours,
        hunt_per_hour: c.hunt_per_hour,
        item_id: c.item_id,
        value_hours: c.value_hours,
    });
    let activity_bytes = input
        .activity_json
        .as_deref()
        .map_or(&[][..], str::as_bytes);
    Uint8Array::new(cold_economy_ops::pack_card(&PackCardInput {
        echo_json_len: input.echo_json_len as usize,
        updated_at: input.updated_at,
        risk_weight: input.risk_weight,
        input_hash: input.input_hash,
        usefulness_pairs: &input.usefulness_pairs,
        watch: &watch,
        materials: &materials,
        wish: wish.as_ref(),
        clan: clan.as_ref(),
        shot_json: input.shot_json.as_deref(),
        activity_bytes,
        weapon_bridge: input.weapon_bridge,
        max_shot_payload_bytes: input.max_shot_payload_bytes as usize,
    }))
}

#[napi]
pub fn bot_pop_cold_econ_dec_capture_pack(input: JsCapturePackIn) -> Uint8Array {
    let projection_pairs: Vec<(f64, f64)> = input
        .projection_pairs
        .iter()
        .map(|p| (p.id, p.value))
        .collect();
    let demand_pairs: Vec<(f64, f64)> = input
        .demand_pairs
        .iter()
        .map(|p| (p.id, p.value))
        .collect();
    let watch_list: Vec<CaptureWatchIn> = input
        .watch_list
        .into_iter()
        .map(|w| CaptureWatchIn {
            item_id: w.item_id,
            amount: w.amount,
            worth: w.worth,
            value_hours: w.value_hours,
            kind_present: w.kind_present,
            kind: w.kind,
            shot_recipe_investment: w.shot_recipe_investment,
        })
        .collect();
    let missing_pairs: Vec<(f64, f64)> = input
        .missing_pairs
        .iter()
        .map(|p| (p.id, p.value))
        .collect();
    let filled_pairs: Vec<(f64, f64)> = input
        .filled_pairs
        .iter()
        .map(|p| (p.id, p.value))
        .collect();
    let clan = input.clan.as_ref().map(|c| ClanRowIn {
        horizon_hours: c.horizon_hours,
        hunt_per_hour: c.hunt_per_hour,
        item_id: c.item_id,
        value_hours: c.value_hours,
    });
    let activity_bytes = input
        .activity_json
        .as_deref()
        .map_or(&[][..], str::as_bytes);
    Uint8Array::new(cold_economy_ops::capture_pack(&CapturePackInput {
        echo_json_len: input.echo_json_len as usize,
        updated_at: input.updated_at,
        risk_weight: input.risk_weight,
        input_key: &input.input_key,
        urgent_key: input.urgent_key.as_deref(),
        wish_present: input.wish_present,
        wish_kind_present: input.wish_kind_present,
        wish_kind: input.wish_kind.as_deref(),
        wish_amount: input.wish_amount,
        wish_price: input.wish_price,
        projection_pairs: &projection_pairs,
        demand_pairs: &demand_pairs,
        watch_list: &watch_list,
        missing_pairs: &missing_pairs,
        filled_pairs: &filled_pairs,
        clan: clan.as_ref(),
        shot_json: input.shot_json.as_deref(),
        activity_bytes,
        weapon_bridge: input.weapon_bridge,
        max_shot_payload_bytes: input.max_shot_payload_bytes as usize,
    }))
}

#[napi]
pub fn bot_pop_cold_econ_dec_card_with_shot(
    before: Uint8Array,
    echo_json_len: u32,
    shot_json: Option<String>,
    max_shot_payload_bytes: u32,
) -> Option<Uint8Array> {
    cold_economy_ops::card_with_shot(
        before.as_ref(),
        echo_json_len as usize,
        shot_json.as_deref(),
        max_shot_payload_bytes as usize,
    )
    .map(Uint8Array::new)
}

#[napi]
pub fn bot_pop_cold_econ_dec_same_economic_output(
    left: Uint8Array,
    right: Uint8Array,
) -> Option<bool> {
    cold_economy_ops::same_economic_output(left.as_ref(), right.as_ref())
}

#[napi]
pub fn bot_pop_cold_econ_dec_validate_card(data: Uint8Array) -> bool {
    cold_economy_ops::validate_card_header_and_ranges(data.as_ref())
}

#[napi]
pub fn bot_pop_cold_econ_dec_watch(data: Uint8Array) -> Result<Vec<JsWatchOut>> {
    let rows = cold_economy_ops::decode_watch(data.as_ref())
        .ok_or_else(|| Error::from_reason("invalid compact card watch range"))?;
    Ok(rows
        .into_iter()
        .map(|r| JsWatchOut {
            item_id: r.item_id,
            amount: r.amount,
            worth: r.worth,
            kind_code: u32::from(r.kind_code),
        })
        .collect())
}

#[napi]
pub fn bot_pop_cold_econ_dec_materials(data: Uint8Array) -> Result<Vec<JsMaterialOut>> {
    let rows = cold_economy_ops::decode_materials(data.as_ref())
        .ok_or_else(|| Error::from_reason("invalid compact card materials range"))?;
    Ok(rows
        .into_iter()
        .map(|r| JsMaterialOut {
            item_id: r.item_id,
            amount: r.amount,
        })
        .collect())
}

#[napi]
pub fn bot_pop_cold_econ_dec_wish(data: Uint8Array) -> Option<JsWishOut> {
    cold_economy_ops::decode_wish(data.as_ref()).map(|w| JsWishOut {
        kind: u32::from(w.kind),
        amount: w.amount,
        price: w.price,
    })
}

#[napi]
pub fn bot_pop_cold_econ_dec_urgency(data: Uint8Array) -> u32 {
    cold_economy_ops::decode_urgency(data.as_ref())
}

#[napi]
pub fn bot_pop_cold_econ_dec_clan(data: Uint8Array) -> Option<JsClanOut> {
    cold_economy_ops::decode_clan(data.as_ref()).map(|c| JsClanOut {
        horizon_hours: c.horizon_hours,
        hunt_per_hour: c.hunt_per_hour,
        plan: c.plan.map(|p| JsClanPlanOut {
            item_id: p.item_id,
            value_hours: p.value_hours,
        }),
    })
}

#[napi]
pub fn bot_pop_cold_econ_dec_shot_json(data: Uint8Array, stale_or_held: bool) -> Option<String> {
    cold_economy_ops::decode_shot_json(data.as_ref(), stale_or_held)
}

#[napi]
pub fn bot_pop_cold_econ_dec_activity_json(data: Uint8Array) -> Option<JsActivityJsonOut> {
    cold_economy_ops::decode_activity_json(data.as_ref()).map(|a| JsActivityJsonOut {
        json: a.json,
        weapon_bridge: a.weapon_bridge,
    })
}

#[napi]
pub fn bot_pop_cold_econ_dec_personal_usefulness(
    value: f64,
    char_id_str: String,
    item_id_str: String,
    understanding: f64,
    enabled: bool,
) -> f64 {
    cold_economy_ops::personal_usefulness(value, &char_id_str, &item_id_str, understanding, enabled)
}

#[napi]
pub fn bot_pop_cold_econ_dec_prepared_card_worth(
    data: Uint8Array,
    id: f64,
    money_price: f64,
    char_id_str: String,
    id_str: String,
    understanding: f64,
    enabled: bool,
) -> f64 {
    cold_economy_ops::prepared_card_worth(
        data.as_ref(),
        id,
        money_price,
        &char_id_str,
        &id_str,
        understanding,
        enabled,
    )
}

#[napi]
pub fn bot_pop_cold_econ_dec_usefulness_version(
    has_decision: bool,
    stale: bool,
    data: Option<Uint8Array>,
) -> JsUsefulnessVersionOut {
    match cold_economy_ops::usefulness_version(
        has_decision,
        stale,
        data.as_ref().map(|d| d.as_ref()),
    ) {
        UsefulnessVersion::Null => JsUsefulnessVersionOut {
            kind: "null".to_string(),
            hash: None,
        },
        UsefulnessVersion::None => JsUsefulnessVersionOut {
            kind: "none".to_string(),
            hash: None,
        },
        UsefulnessVersion::Hash(h) => JsUsefulnessVersionOut {
            kind: "hash".to_string(),
            hash: Some(h),
        },
    }
}

#[napi]
pub fn bot_pop_cold_econ_dec_held_for(bag_amount: f64, incoming_amount: f64) -> f64 {
    cold_economy_ops::held_for(bag_amount, incoming_amount)
}

#[napi]
pub fn bot_pop_cold_econ_dec_progress_since(
    has_held_at_decision: bool,
    held_at_decision: f64,
    bag_amount: f64,
    incoming_amount: f64,
    decided_bag: f64,
    decided_incoming: f64,
) -> f64 {
    cold_economy_ops::progress_since(
        has_held_at_decision,
        held_at_decision,
        bag_amount,
        incoming_amount,
        decided_bag,
        decided_incoming,
    )
}

#[napi]
pub fn bot_pop_cold_econ_dec_remaining_to_order(
    leaf_amount: f64,
    has_held_at_decision: bool,
    held_at_decision: f64,
    bag_amount: f64,
    incoming_amount: f64,
    decided_bag: f64,
    decided_incoming: f64,
) -> f64 {
    cold_economy_ops::remaining_to_order(
        leaf_amount,
        has_held_at_decision,
        held_at_decision,
        bag_amount,
        incoming_amount,
        decided_bag,
        decided_incoming,
    )
}

#[napi]
pub fn bot_pop_cold_econ_dec_material_hunt(
    activity: Option<String>,
    funding: bool,
    item_id: f64,
    amount: f64,
) -> bool {
    cold_economy_ops::material_hunt(activity.as_deref(), funding, item_id, amount)
}

#[napi]
pub fn bot_pop_cold_econ_dec_own_item_ok(
    activity: Option<String>,
    funding: bool,
    item_id: f64,
    amount: f64,
    improvement_kind: Option<String>,
) -> bool {
    cold_economy_ops::own_item_matches(
        activity.as_deref(),
        funding,
        item_id,
        amount,
        improvement_kind.as_deref(),
    )
}

#[napi]
pub fn bot_pop_cold_econ_dec_valid_echo(
    seq: f64,
    leaf: f64,
    focus_is_null: bool,
    focus: Option<String>,
) -> bool {
    cold_economy_ops::valid_echo(seq, leaf, focus_is_null, focus.as_deref())
}

#[napi]
pub fn bot_pop_cold_econ_dec_advisory_pub_holds(
    matches: bool,
    prev_baseline_at: f64,
    advice_baseline_at: f64,
    state_updated_at: f64,
    card_updated_at: f64,
    state_sections_at: f64,
) -> bool {
    cold_economy_ops::advisory_publication_holds(
        matches,
        prev_baseline_at,
        advice_baseline_at,
        state_updated_at,
        card_updated_at,
        state_sections_at,
    )
}

// ---------------------------------------------------------------------------
// 2. ColdEconomyPlan (`bot_pop_cold_econ_plan_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsBuyBatchRowIn {
    pub survival_cost: f64,
    pub purchase_cap: f64,
}

#[napi(object)]
pub struct JsBuyBatchOut {
    pub limit: u32,
    pub buy_kit: Vec<f64>,
    pub has_buy_kit: bool,
    pub buy_caps: Vec<f64>,
    pub has_buy_caps: bool,
}

#[napi(object)]
pub struct JsOwnBoardLineIn {
    pub line_id: f64,
    pub store_type: f64,
    pub self_id: f64,
    pub enchant: f64,
    pub count: f64,
    pub price: f64,
    pub town: Option<String>,
    pub is_shop: bool,
}

#[napi(object)]
pub struct JsSellListingIn {
    pub self_id: f64,
    pub enchant: f64,
    pub count: f64,
    pub price: f64,
    pub chosen_town: Option<String>,
    pub sigma: f64,
}

#[napi(object)]
pub struct JsItemKeyIn {
    pub self_id: f64,
    pub enchant: f64,
}

#[napi(object)]
pub struct JsSellRowOut {
    pub listing_idx: u32,
    pub self_id: f64,
    pub count: f64,
    pub price: f64,
    pub town: String,
    pub enchant: f64,
    pub sigma: f64,
}

#[napi(object)]
pub struct JsSellWithdrawOut {
    pub sell: Vec<JsSellRowOut>,
    pub withdraw: Vec<f64>,
    pub showcase_rows: u32,
    pub showcase_changed: bool,
    pub shop: Option<String>,
}

#[napi(object)]
pub struct JsBuyShopPolicyOut {
    pub buy_shop: u32,
    pub delete_shop: bool,
}

#[napi(object)]
pub struct JsUnpreparedOut {
    pub defer_flag: bool,
    pub diag_reason: String,
}

#[napi]
pub fn bot_pop_cold_econ_plan_sell_sigma(known_sigma: f64, belief_sigma: f64) -> f64 {
    cold_economy_ops::sell_sigma(known_sigma, belief_sigma)
}

#[napi]
pub fn bot_pop_cold_econ_plan_buy_batch(
    buy_wants: f64,
    rows: Vec<JsBuyBatchRowIn>,
) -> JsBuyBatchOut {
    let mapped: Vec<BuyBatchRowIn> = rows
        .into_iter()
        .map(|r| BuyBatchRowIn {
            survival_cost: r.survival_cost,
            purchase_cap: r.purchase_cap,
        })
        .collect();
    let out = cold_economy_ops::buy_batch(buy_wants, &mapped);
    JsBuyBatchOut {
        limit: out.limit as u32,
        buy_kit: out.buy_kit,
        has_buy_kit: out.has_buy_kit,
        buy_caps: out.buy_caps,
        has_buy_caps: out.has_buy_caps,
    }
}

#[napi]
pub fn bot_pop_cold_econ_plan_sell_withdraw(
    listings: Vec<JsSellListingIn>,
    all_listing_keys: Vec<JsItemKeyIn>,
    own_lines: Vec<JsOwnBoardLineIn>,
    shop_town: Option<String>,
    publish_shop: bool,
) -> JsSellWithdrawOut {
    let ls: Vec<SellListingIn> = listings
        .into_iter()
        .map(|r| SellListingIn {
            self_id: r.self_id,
            enchant: r.enchant,
            count: r.count,
            price: r.price,
            chosen_town: r.chosen_town,
            sigma: r.sigma,
        })
        .collect();
    let keys: Vec<(f64, f64)> = all_listing_keys
        .into_iter()
        .map(|k| (k.self_id, k.enchant))
        .collect();
    let own: Vec<OwnBoardLineIn> = own_lines
        .into_iter()
        .map(|l| OwnBoardLineIn {
            line_id: l.line_id,
            store_type: l.store_type,
            self_id: l.self_id,
            enchant: l.enchant,
            count: l.count,
            price: l.price,
            town: l.town,
            is_shop: l.is_shop,
        })
        .collect();
    let res = cold_economy_ops::build_sell_and_withdraw(
        &ls,
        &keys,
        &own,
        shop_town.as_deref(),
        publish_shop,
    );
    JsSellWithdrawOut {
        sell: res
            .sell
            .into_iter()
            .map(|r| JsSellRowOut {
                listing_idx: r.listing_idx,
                self_id: r.self_id,
                count: r.count,
                price: r.price,
                town: r.town,
                enchant: r.enchant,
                sigma: r.sigma,
            })
            .collect(),
        withdraw: res.withdraw,
        showcase_rows: res.showcase_rows,
        showcase_changed: res.showcase_changed,
        shop: res.shop,
    }
}

#[napi]
pub fn bot_pop_cold_econ_plan_buy_shop_policy(
    goal_type: Option<String>,
    served: bool,
    own_has_active_buy: bool,
    lines_len: u32,
    own_has_buy_shop: bool,
) -> JsBuyShopPolicyOut {
    let out = cold_economy_ops::plan_buy_shop_policy(
        goal_type.as_deref(),
        served,
        own_has_active_buy,
        lines_len,
        own_has_buy_shop,
    );
    JsBuyShopPolicyOut {
        buy_shop: out.buy_shop,
        delete_shop: out.delete_shop,
    }
}

#[napi]
pub fn bot_pop_cold_econ_plan_unprepared(
    intent_pending: bool,
    has_null_buy_ad: bool,
    incoming_pending: bool,
) -> Option<JsUnpreparedOut> {
    cold_economy_ops::plan_unprepared(intent_pending, has_null_buy_ad, incoming_pending).map(|u| {
        JsUnpreparedOut {
            defer_flag: u.defer_flag,
            diag_reason: u.diag_reason.to_string(),
        }
    })
}

#[napi]
pub fn bot_pop_cold_econ_plan_can_act_state(
    intent_pending: bool,
    activity: Option<String>,
    trade_meeting: bool,
    incoming_pending: bool,
) -> bool {
    cold_economy_ops::plan_can_act_state(
        intent_pending,
        activity.as_deref(),
        trade_meeting,
        incoming_pending,
    )
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_pop_cold_econ_plan_learn_recipe_ready(
    phase: Option<String>,
    activity: Option<String>,
    trade_meeting: bool,
    incoming_pending: bool,
    recipe_id: f64,
    recipe_item_id: f64,
    wanted_item_id: f64,
    inventory_amount: f64,
    is_shot_recipe_item: bool,
    can_craft: bool,
) -> Option<f64> {
    cold_economy_ops::plan_learn_recipe_ready(
        phase.as_deref(),
        activity.as_deref(),
        trade_meeting,
        incoming_pending,
        recipe_id,
        recipe_item_id,
        wanted_item_id,
        inventory_amount,
        is_shot_recipe_item,
        can_craft,
    )
}

// ---------------------------------------------------------------------------
// 3. ColdOccupationSources (`bot_pop_occ_src_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsCraftLabourOut {
    pub executor: String,
    pub mp_capacity: f64,
    pub mp_per_hour: f64,
}

#[napi(object)]
pub struct JsOwnerSellLineIn {
    pub store_type: f64,
    pub custody_policy: f64,
    pub self_id: f64,
    pub count: f64,
}

#[napi(object)]
pub struct JsExitStockSummaryOut {
    pub reserve: f64,
    pub existing: f64,
}

#[napi(object)]
pub struct JsBoardTownLineIn {
    pub custody_policy: f64,
    pub town: Option<String>,
}

#[napi]
pub fn bot_pop_occ_src_validate_prepare(
    has_board: bool,
    has_money: bool,
    hour_adena: f64,
    money_price: f64,
) -> Option<String> {
    cold_economy_ops::validate_prepare_inputs(has_board, has_money, hour_adena, money_price)
        .map(str::to_string)
}

#[napi]
pub fn bot_pop_occ_src_craft_labour(
    is_hot: bool,
    stored_max_mp: f64,
    profile_max_mp: f64,
    mp_per_hour: f64,
) -> JsCraftLabourOut {
    let out = cold_economy_ops::craft_labour(is_hot, stored_max_mp, profile_max_mp, mp_per_hour);
    JsCraftLabourOut {
        executor: out.executor.to_string(),
        mp_capacity: out.mp_capacity,
        mp_per_hour: out.mp_per_hour,
    }
}

#[napi]
pub fn bot_pop_occ_src_is_unknown_clan_craft(
    status: Option<String>,
    strategy: Option<String>,
    clan_id: f64,
    recipe_id: f64,
) -> bool {
    cold_economy_ops::is_unknown_clan_craft_plan(
        status.as_deref(),
        strategy.as_deref(),
        clan_id,
        recipe_id,
    )
}

#[napi]
pub fn bot_pop_occ_src_trip_cost(known: bool, hours: f64, fees: f64, hour_adena: f64) -> f64 {
    cold_economy_ops::trip_cost(known, hours, fees, hour_adena)
}

#[napi]
pub fn bot_pop_occ_src_stock_after_target(
    free_amount: f64,
    stock_item_id: f64,
    id: f64,
    stock_target: f64,
) -> f64 {
    cold_economy_ops::stock_after_target(free_amount, stock_item_id, id, stock_target)
}

#[napi]
pub fn bot_pop_occ_src_exit_stock_summary(
    stock_item_id: f64,
    product_id: f64,
    stock_target: f64,
    inv_amount: f64,
    incoming_amount: f64,
    own_count: f64,
    owner_lines: Vec<JsOwnerSellLineIn>,
) -> JsExitStockSummaryOut {
    let lines: Vec<OwnerSellLineIn> = owner_lines
        .into_iter()
        .map(|l| OwnerSellLineIn {
            store_type: l.store_type,
            custody_policy: l.custody_policy,
            self_id: l.self_id,
            count: l.count,
        })
        .collect();
    let out = cold_economy_ops::exit_stock_summary(
        stock_item_id,
        product_id,
        stock_target,
        inv_amount,
        incoming_amount,
        own_count,
        &lines,
    );
    JsExitStockSummaryOut {
        reserve: out.reserve,
        existing: out.existing,
    }
}

#[napi]
pub fn bot_pop_occ_src_money_for_town(known: bool, fees: f64, owner_adena: f64) -> f64 {
    cold_economy_ops::money_for_town(known, fees, owner_adena)
}

#[napi]
pub fn bot_pop_occ_src_other_towns(
    here: Option<String>,
    board_lines: Vec<JsBoardTownLineIn>,
    npc_towns: Vec<String>,
) -> Vec<String> {
    let board: Vec<(f64, Option<String>)> = board_lines
        .into_iter()
        .map(|l| (l.custody_policy, l.town))
        .collect();
    let npc: Vec<Option<String>> = npc_towns
        .into_iter()
        .map(|t| if t.is_empty() { None } else { Some(t) })
        .collect();
    cold_economy_ops::collect_other_towns(here.as_deref(), &board, &npc)
}

#[napi]
pub fn bot_pop_occ_src_finalize_exit_value(value: f64) -> f64 {
    cold_economy_ops::finalize_exit_value(value)
}

// ---------------------------------------------------------------------------
// 4. EconomyRestartDecision (`bot_pop_econ_restart_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsRestartUnpackedOut {
    pub data: Uint8Array,
    pub decision_seq: f64,
    pub activity_leaf: f64,
    pub focus: Option<String>,
    pub activity: String,
    pub mp: f64,
    pub event_proof: Uint8Array,
    pub character_id: f64,
}

#[napi]
pub fn bot_pop_econ_restart_card_data(value: String, max_bytes: f64) -> Option<Uint8Array> {
    cold_economy_ops::restart_card_data(&value, max_bytes).map(Uint8Array::new)
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_pop_econ_restart_pack_plain(
    decision_seq: f64,
    activity_leaf: f64,
    focus: Option<String>,
    activity: Option<String>,
    mp: f64,
    character_id: f64,
    card_data: Uint8Array,
    event_proof: Uint8Array,
    baseline_identity: String,
) -> Option<Uint8Array> {
    cold_economy_ops::restart_pack_plain(
        decision_seq,
        activity_leaf,
        focus.as_deref(),
        activity.as_deref(),
        mp,
        character_id,
        card_data.as_ref(),
        event_proof.as_ref(),
        &baseline_identity,
    )
    .map(Uint8Array::new)
}

#[napi]
pub fn bot_pop_econ_restart_wire_fits(b64: String) -> bool {
    cold_economy_ops::restart_wire_fits(&b64)
}

#[napi]
pub fn bot_pop_econ_restart_decode_b64(version: f64, b64: String) -> Option<Uint8Array> {
    cold_economy_ops::restart_decode_b64(version, &b64).map(Uint8Array::new)
}

#[napi]
pub fn bot_pop_econ_restart_unpack_plain(
    plain: Uint8Array,
    timestamp: f64,
    max_card_bytes: f64,
    character_id: f64,
    baseline_at: f64,
    baseline_identity: String,
) -> Option<JsRestartUnpackedOut> {
    cold_economy_ops::restart_unpack_plain(
        plain.as_ref(),
        timestamp,
        max_card_bytes,
        character_id,
        baseline_at,
        &baseline_identity,
    )
    .map(|u| JsRestartUnpackedOut {
        data: Uint8Array::new(u.data),
        decision_seq: u.decision_seq,
        activity_leaf: u.activity_leaf,
        focus: u.focus,
        activity: u.activity,
        mp: u.mp,
        event_proof: Uint8Array::new(u.event_proof),
        character_id: u.character_id,
    })
}
