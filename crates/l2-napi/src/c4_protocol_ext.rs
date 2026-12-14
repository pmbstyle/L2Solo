//! Thin, stateless, `worker_threads`-safe Node-API bindings for the entity, economy,
//! and social L2 C4 response encoders in `l2-c4-protocol`.
//! Zero global mutable state, `#![forbid(unsafe_code)]` inherited from `l2-napi`,
//! and strict boundary validation on all FFI inputs.

use l2_c4_protocol::{
    door_packets::{encode_door_info, encode_door_status_update},
    economy_responses::{
        encode_items_list, encode_multi_sell_list, encode_pet_item_list,
        encode_private_store_list_buy, encode_private_store_list_sell,
        encode_private_store_manage_list_buy, encode_private_store_manage_list_sell,
        encode_purchase_list, encode_recipe_book_item_list, encode_recipe_item_make_info,
        encode_recipe_shop_item_info, encode_recipe_shop_manage_list,
        encode_recipe_shop_sell_list, encode_sell_list, encode_trade_other_add,
        encode_trade_own_add, encode_trade_start, encode_ware_house_deposit_list,
        encode_ware_house_withdrawal_list, ITEM_LIST_F64_STRIDE, MULTISELL_ENTRY_I32_STRIDE,
        MULTISELL_ING_I32_STRIDE, PS_LIST_BUY_F64_STRIDE, PS_LIST_SELL_F64_STRIDE,
        PS_MANAGE_BUY_CAND_STRIDE, PS_MANAGE_BUY_ROW_STRIDE, PS_MANAGE_SELL_AVAIL_STRIDE,
        PS_MANAGE_SELL_CUR_STRIDE, PURCHASE_LIST_F64_STRIDE, SELL_LIST_F64_STRIDE,
        TRADE_ITEM_F64_STRIDE, WAREHOUSE_ITEM_F64_STRIDE,
    },
    entity_responses::{
        encode_char_info, encode_char_select_info, encode_char_selected, encode_npc_info,
        encode_pet_info, encode_pet_status_update, encode_user_info, CHAR_INFO_F64S_LEN,
        CHAR_INFO_INTS_LEN, CHAR_SELECTED_INTS_LEN, CHAR_SELECT_F64_STRIDE, CHAR_SELECT_INT_STRIDE,
        NPC_INFO_F64S_LEN, NPC_INFO_INTS_LEN, PET_INFO_INTS_LEN, PET_STATUS_UPDATE_INTS_LEN,
        USER_INFO_F64S_LEN, USER_INFO_INTS_LEN,
    },
    social_responses::{
        encode_abnormal_status_update, encode_etc_status_update, encode_henna_equip_list,
        encode_henna_info, encode_henna_item_info, encode_macro_list, encode_npc_html,
        encode_party_small_window_all, encode_party_small_window_update, encode_party_spelled,
        encode_pledge_show_info_update, encode_pledge_show_member_list_add,
        encode_pledge_show_member_list_all, encode_pledge_show_member_list_update,
        encode_quest_list, encode_relation_changed, encode_shortcut_init, encode_skills_list,
        MacroCommandEntry, MacroPacketEntry, PARTY_WINDOW_INT_STRIDE, PLEDGE_ALL_HEADER_INTS,
        PLEDGE_MEMBER_INT_STRIDE,
    },
    wire::{js_num_to_wire_i16, js_num_to_wire_i32, js_num_to_wire_u8},
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

fn as_exact_array<'a, T, const N: usize>(slice: &'a [T], label: &str) -> Result<&'a [T; N]> {
    slice.try_into().map_err(|_| {
        Error::from_reason(format!(
            "{label} requires exactly {N} elements, got {}",
            slice.len()
        ))
    })
}

fn check_exact_len(actual: usize, expected: usize, label: &str) -> Result<()> {
    if actual != expected {
        return Err(Error::from_reason(format!(
            "{label} requires exactly {expected} elements, got {actual}"
        )));
    }
    Ok(())
}

fn check_stride(actual: usize, stride: usize, label: &str) -> Result<()> {
    if !actual.is_multiple_of(stride) {
        return Err(Error::from_reason(format!(
            "{label} length ({actual}) must be a multiple of {stride}"
        )));
    }
    Ok(())
}

// --- Entity / Login / NPC / Pet Responses ---

#[napi]
pub fn c4_encode_user_info(
    ints: Int32Array,
    f64s: Float64Array,
    name: String,
    title: String,
    cubics: Int32Array,
) -> Result<Buffer> {
    let ints_arr = as_exact_array::<i32, USER_INFO_INTS_LEN>(ints.as_ref(), "user_info ints")?;
    let f64s_arr = as_exact_array::<f64, USER_INFO_F64S_LEN>(f64s.as_ref(), "user_info f64s")?;
    let cubic_ids: Vec<i16> = cubics.iter().map(|&v| v as i16).collect();
    Ok(Buffer::from(encode_user_info(
        ints_arr, f64s_arr, &name, &title, &cubic_ids,
    )))
}

#[napi]
pub fn c4_encode_char_info(
    ints: Int32Array,
    f64s: Float64Array,
    name: String,
    title: String,
    cubics: Int32Array,
) -> Result<Buffer> {
    let ints_arr = as_exact_array::<i32, CHAR_INFO_INTS_LEN>(ints.as_ref(), "char_info ints")?;
    let f64s_arr = as_exact_array::<f64, CHAR_INFO_F64S_LEN>(f64s.as_ref(), "char_info f64s")?;
    let cubic_ids: Vec<i16> = cubics.iter().map(|&v| v as i16).collect();
    Ok(Buffer::from(encode_char_info(
        ints_arr, f64s_arr, &name, &title, &cubic_ids,
    )))
}

#[napi]
pub fn c4_encode_npc_info(
    ints: Int32Array,
    f64s: Float64Array,
    name: String,
    title: String,
) -> Result<Buffer> {
    let ints_arr = as_exact_array::<i32, NPC_INFO_INTS_LEN>(ints.as_ref(), "npc_info ints")?;
    let f64s_arr = as_exact_array::<f64, NPC_INFO_F64S_LEN>(f64s.as_ref(), "npc_info f64s")?;
    Ok(Buffer::from(encode_npc_info(
        ints_arr, f64s_arr, &name, &title,
    )))
}

#[napi]
pub fn c4_encode_pet_info(
    ints: Int32Array,
    radius: f64,
    size: f64,
    name: String,
    title: String,
) -> Result<Buffer> {
    let ints_arr = as_exact_array::<i32, PET_INFO_INTS_LEN>(ints.as_ref(), "pet_info ints")?;
    Ok(Buffer::from(encode_pet_info(
        ints_arr, radius, size, &name, &title,
    )))
}

#[napi]
pub fn c4_encode_pet_status_update(ints: Int32Array) -> Result<Buffer> {
    let ints_arr =
        as_exact_array::<i32, PET_STATUS_UPDATE_INTS_LEN>(ints.as_ref(), "pet_status_update ints")?;
    Ok(Buffer::from(encode_pet_status_update(ints_arr)))
}

#[napi]
pub fn c4_encode_char_select_info(
    names: Vec<String>,
    usernames: Vec<String>,
    ints: Int32Array,
    f64s: Float64Array,
) -> Result<Buffer> {
    let n = names.len();
    check_exact_len(usernames.len(), n, "char_select_info usernames")?;
    check_exact_len(ints.len(), n * CHAR_SELECT_INT_STRIDE, "char_select_info ints")?;
    check_exact_len(f64s.len(), n * CHAR_SELECT_F64_STRIDE, "char_select_info f64s")?;
    let name_refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let user_refs: Vec<&str> = usernames.iter().map(String::as_str).collect();
    Ok(Buffer::from(encode_char_select_info(
        &name_refs,
        &user_refs,
        ints.as_ref(),
        f64s.as_ref(),
    )))
}

#[napi]
pub fn c4_encode_char_selected(
    ints: Int32Array,
    hp: f64,
    mp: f64,
    name: String,
    title: String,
) -> Result<Buffer> {
    let ints_arr =
        as_exact_array::<i32, CHAR_SELECTED_INTS_LEN>(ints.as_ref(), "char_selected ints")?;
    Ok(Buffer::from(encode_char_selected(
        ints_arr, hp, mp, &name, &title,
    )))
}

// --- Economy / Inventory / Trade / Warehouse / Private Store / Recipe Responses ---

#[napi]
pub fn c4_encode_items_list(popup: bool, rows: Float64Array) -> Result<Buffer> {
    check_stride(rows.len(), ITEM_LIST_F64_STRIDE, "items_list rows")?;
    Ok(Buffer::from(encode_items_list(popup, rows.as_ref())))
}

#[napi]
pub fn c4_encode_pet_item_list(rows: Float64Array) -> Result<Buffer> {
    check_stride(rows.len(), ITEM_LIST_F64_STRIDE, "pet_item_list rows")?;
    Ok(Buffer::from(encode_pet_item_list(rows.as_ref())))
}

#[napi]
pub fn c4_encode_trade_start(partner_id: f64, rows: Float64Array) -> Result<Buffer> {
    check_stride(rows.len(), TRADE_ITEM_F64_STRIDE, "trade_start rows")?;
    Ok(Buffer::from(encode_trade_start(
        js_num_to_wire_i32(partner_id),
        rows.as_ref(),
    )))
}

#[napi]
pub fn c4_encode_trade_own_add(row: Float64Array) -> Result<Buffer> {
    let arr = as_exact_array::<f64, TRADE_ITEM_F64_STRIDE>(row.as_ref(), "trade_own_add row")?;
    Ok(Buffer::from(encode_trade_own_add(arr)))
}

#[napi]
pub fn c4_encode_trade_other_add(row: Float64Array) -> Result<Buffer> {
    let arr = as_exact_array::<f64, TRADE_ITEM_F64_STRIDE>(row.as_ref(), "trade_other_add row")?;
    Ok(Buffer::from(encode_trade_other_add(arr)))
}

#[napi]
pub fn c4_encode_warehouse_deposit_list(
    wh_type: f64,
    adena: f64,
    rows: Float64Array,
) -> Result<Buffer> {
    check_stride(rows.len(), WAREHOUSE_ITEM_F64_STRIDE, "warehouse_deposit rows")?;
    Ok(Buffer::from(encode_ware_house_deposit_list(
        js_num_to_wire_i16(wh_type),
        js_num_to_wire_i32(adena),
        rows.as_ref(),
    )))
}

#[napi]
pub fn c4_encode_warehouse_withdrawal_list(
    wh_type: f64,
    adena: f64,
    rows: Float64Array,
) -> Result<Buffer> {
    check_stride(rows.len(), WAREHOUSE_ITEM_F64_STRIDE, "warehouse_withdrawal rows")?;
    Ok(Buffer::from(encode_ware_house_withdrawal_list(
        js_num_to_wire_i16(wh_type),
        js_num_to_wire_i32(adena),
        rows.as_ref(),
    )))
}

#[napi]
pub fn c4_encode_sell_list(adena: f64, rows: Float64Array) -> Result<Buffer> {
    check_stride(rows.len(), SELL_LIST_F64_STRIDE, "sell_list rows")?;
    Ok(Buffer::from(encode_sell_list(adena, rows.as_ref())))
}

#[napi]
pub fn c4_encode_purchase_list(adena: f64, list_id: f64, rows: Float64Array) -> Result<Buffer> {
    check_stride(rows.len(), PURCHASE_LIST_F64_STRIDE, "purchase_list rows")?;
    Ok(Buffer::from(encode_purchase_list(adena, list_id, rows.as_ref())))
}

#[napi]
pub fn c4_encode_multi_sell_list(
    list_id: f64,
    page: f64,
    finished: bool,
    page_size: f64,
    entries: Int32Array,
    ingredients: Int32Array,
) -> Result<Buffer> {
    check_stride(entries.len(), MULTISELL_ENTRY_I32_STRIDE, "multi_sell entries")?;
    check_stride(ingredients.len(), MULTISELL_ING_I32_STRIDE, "multi_sell ingredients")?;
    let mut expected_ings = 0usize;
    for e in entries.as_ref().as_chunks::<MULTISELL_ENTRY_I32_STRIDE>().0 {
        if e[5] < 0 {
            return Err(Error::from_reason("multi_sell ingredient count must be non-negative"));
        }
        expected_ings = expected_ings
            .checked_add(e[5] as usize)
            .ok_or_else(|| Error::from_reason("multi_sell ingredient count overflow"))?;
    }
    let actual_ings = ingredients.len() / MULTISELL_ING_I32_STRIDE;
    if expected_ings != actual_ings {
        return Err(Error::from_reason(format!(
            "multi_sell ingredients count mismatch: expected {expected_ings}, got {actual_ings}"
        )));
    }
    Ok(Buffer::from(encode_multi_sell_list(
        js_num_to_wire_i32(list_id),
        js_num_to_wire_i32(page),
        finished,
        js_num_to_wire_i32(page_size),
        entries.as_ref(),
        ingredients.as_ref(),
    )))
}

#[napi]
pub fn c4_encode_private_store_list_buy(
    merchant_id: f64,
    adena: f64,
    rows: Float64Array,
) -> Result<Buffer> {
    check_stride(rows.len(), PS_LIST_BUY_F64_STRIDE, "private_store_list_buy rows")?;
    Ok(Buffer::from(encode_private_store_list_buy(
        merchant_id,
        adena,
        rows.as_ref(),
    )))
}

#[napi]
pub fn c4_encode_private_store_list_sell(
    seller_id: f64,
    package_sale: bool,
    adena: f64,
    rows: Float64Array,
) -> Result<Buffer> {
    check_stride(rows.len(), PS_LIST_SELL_F64_STRIDE, "private_store_list_sell rows")?;
    Ok(Buffer::from(encode_private_store_list_sell(
        js_num_to_wire_i32(seller_id),
        package_sale,
        adena,
        rows.as_ref(),
    )))
}

#[napi]
pub fn c4_encode_private_store_manage_list_buy(
    actor_id: f64,
    adena: f64,
    candidates: Float64Array,
    rows: Float64Array,
) -> Result<Buffer> {
    check_stride(candidates.len(), PS_MANAGE_BUY_CAND_STRIDE, "ps_manage_buy candidates")?;
    check_stride(rows.len(), PS_MANAGE_BUY_ROW_STRIDE, "ps_manage_buy rows")?;
    Ok(Buffer::from(encode_private_store_manage_list_buy(
        js_num_to_wire_i32(actor_id),
        adena,
        candidates.as_ref(),
        rows.as_ref(),
    )))
}

#[napi]
pub fn c4_encode_private_store_manage_list_sell(
    actor_id: f64,
    package_sale: bool,
    adena: f64,
    available: Float64Array,
    current: Float64Array,
) -> Result<Buffer> {
    check_stride(available.len(), PS_MANAGE_SELL_AVAIL_STRIDE, "ps_manage_sell available")?;
    check_stride(current.len(), PS_MANAGE_SELL_CUR_STRIDE, "ps_manage_sell current")?;
    Ok(Buffer::from(encode_private_store_manage_list_sell(
        js_num_to_wire_i32(actor_id),
        package_sale,
        adena,
        available.as_ref(),
        current.as_ref(),
    )))
}

#[napi]
pub fn c4_encode_recipe_book_item_list(
    dwarven: bool,
    max_mp: f64,
    recipe_ids: Int32Array,
) -> Buffer {
    Buffer::from(encode_recipe_book_item_list(
        dwarven,
        js_num_to_wire_i32(max_mp),
        recipe_ids.as_ref(),
    ))
}

#[napi]
pub fn c4_encode_recipe_item_make_info(
    recipe_id: f64,
    dwarven: bool,
    mp: f64,
    max_mp: f64,
    status: f64,
) -> Buffer {
    Buffer::from(encode_recipe_item_make_info(
        js_num_to_wire_i32(recipe_id),
        dwarven,
        js_num_to_wire_i32(mp),
        js_num_to_wire_i32(max_mp),
        js_num_to_wire_i32(status),
    ))
}

#[napi]
pub fn c4_encode_recipe_shop_manage_list(
    dwarven: bool,
    mp: f64,
    max_mp: f64,
    recipe_ids: Float64Array,
    entries: Float64Array,
) -> Result<Buffer> {
    check_stride(entries.len(), 2, "recipe_shop_manage entries")?;
    Ok(Buffer::from(encode_recipe_shop_manage_list(
        dwarven,
        mp,
        max_mp,
        recipe_ids.as_ref(),
        entries.as_ref(),
    )))
}

#[napi]
pub fn c4_encode_recipe_shop_sell_list(
    crafter_id: f64,
    mp: f64,
    max_mp: f64,
    adena: f64,
    entries: Float64Array,
) -> Result<Buffer> {
    check_stride(entries.len(), 2, "recipe_shop_sell entries")?;
    Ok(Buffer::from(encode_recipe_shop_sell_list(
        crafter_id,
        mp,
        max_mp,
        adena,
        entries.as_ref(),
    )))
}

#[napi]
pub fn c4_encode_recipe_shop_item_info(
    crafter_id: f64,
    recipe_id: f64,
    mp: f64,
    max_mp: f64,
    status: f64,
) -> Buffer {
    Buffer::from(encode_recipe_shop_item_info(
        js_num_to_wire_i32(crafter_id),
        js_num_to_wire_i32(recipe_id),
        js_num_to_wire_i32(mp),
        js_num_to_wire_i32(max_mp),
        js_num_to_wire_i32(status),
    ))
}

// --- Social / Clan / Party / Skill / Buff / Quest / Henna / Macro / HTML Responses ---

#[napi]
pub fn c4_encode_abnormal_status_update(entries: Int32Array) -> Result<Buffer> {
    check_stride(entries.len(), 3, "abnormal_status_update entries")?;
    Ok(Buffer::from(encode_abnormal_status_update(entries.as_ref())))
}

#[napi]
pub fn c4_encode_party_spelled(summon: f64, object_id: f64, entries: Int32Array) -> Result<Buffer> {
    check_stride(entries.len(), 3, "party_spelled entries")?;
    Ok(Buffer::from(encode_party_spelled(
        js_num_to_wire_i32(summon),
        js_num_to_wire_i32(object_id),
        entries.as_ref(),
    )))
}

#[napi]
pub fn c4_encode_etc_status_update(
    charges: f64,
    weight_penalty: f64,
    msg_refusal: f64,
    danger_area: f64,
    expertise_penalty: f64,
) -> Buffer {
    Buffer::from(encode_etc_status_update(
        js_num_to_wire_i32(charges),
        js_num_to_wire_i32(weight_penalty),
        js_num_to_wire_i32(msg_refusal),
        js_num_to_wire_i32(danger_area),
        js_num_to_wire_i32(expertise_penalty),
    ))
}

#[napi]
pub fn c4_encode_henna_equip_list(adena: f64, rows: Int32Array) -> Result<Buffer> {
    check_stride(rows.len(), 5, "henna_equip_list rows")?;
    Ok(Buffer::from(encode_henna_equip_list(
        js_num_to_wire_i32(adena),
        rows.as_ref(),
    )))
}

#[napi]
pub fn c4_encode_henna_info(stats: Int32Array, drawn: Int32Array) -> Result<Buffer> {
    check_exact_len(stats.len(), 6, "henna_info stats")?;
    let stat_bytes = [
        (stats[0] & 0xff) as u8,
        (stats[1] & 0xff) as u8,
        (stats[2] & 0xff) as u8,
        (stats[3] & 0xff) as u8,
        (stats[4] & 0xff) as u8,
        (stats[5] & 0xff) as u8,
    ];
    Ok(Buffer::from(encode_henna_info(stat_bytes, drawn.as_ref())))
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn c4_encode_henna_item_info(
    symbol_id: f64,
    dye_self_id: f64,
    dye_amount: f64,
    price: f64,
    adena: f64,
    current_stats: Int32Array,
    projected_bytes: Int32Array,
) -> Result<Buffer> {
    let cur = *as_exact_array::<i32, 6>(current_stats.as_ref(), "henna_item_info current_stats")?;
    let proj_arr =
        as_exact_array::<i32, 6>(projected_bytes.as_ref(), "henna_item_info projected_bytes")?;
    let proj = [
        (proj_arr[0] & 0xff) as u8,
        (proj_arr[1] & 0xff) as u8,
        (proj_arr[2] & 0xff) as u8,
        (proj_arr[3] & 0xff) as u8,
        (proj_arr[4] & 0xff) as u8,
        (proj_arr[5] & 0xff) as u8,
    ];
    Ok(Buffer::from(encode_henna_item_info(
        js_num_to_wire_i32(symbol_id),
        js_num_to_wire_i32(dye_self_id),
        js_num_to_wire_i32(dye_amount),
        js_num_to_wire_i32(price),
        js_num_to_wire_i32(adena),
        cur,
        proj,
    )))
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn c4_encode_macro_list_packet(
    revision: f64,
    count: f64,
    has_macro: bool,
    id: f64,
    name: String,
    descr: String,
    acronym: String,
    icon: f64,
    cmd_ints: Int32Array,
    cmd_strings: Vec<String>,
) -> Result<Buffer> {
    let rev = js_num_to_wire_i32(revision);
    let cnt = js_num_to_wire_u8(count);
    if !has_macro {
        return Ok(Buffer::from(encode_macro_list(rev, cnt, None)));
    }
    check_stride(cmd_ints.len(), 3, "macro_list cmd_ints")?;
    let n = cmd_ints.len() / 3;
    check_exact_len(cmd_strings.len(), n, "macro_list cmd_strings")?;
    let mut cmds = Vec::with_capacity(n);
    for (i, triple) in cmd_ints.as_ref().as_chunks::<3>().0.iter().enumerate() {
        cmds.push(MacroCommandEntry {
            cmd_type: (triple[0] & 0xff) as u8,
            d1: triple[1],
            d2: (triple[2] & 0xff) as u8,
            command: cmd_strings[i].as_str(),
        });
    }
    let entry = MacroPacketEntry {
        id: js_num_to_wire_i32(id),
        name: &name,
        descr: &descr,
        acronym: &acronym,
        icon: js_num_to_wire_u8(icon),
        commands: &cmds,
    };
    Ok(Buffer::from(encode_macro_list(rev, cnt, Some(&entry))))
}

#[napi]
pub fn c4_encode_npc_html(id: f64, html: String) -> Buffer {
    Buffer::from(encode_npc_html(js_num_to_wire_i32(id), &html))
}

#[napi]
pub fn c4_encode_party_small_window_all(
    leader_id: f64,
    distribution: f64,
    member_names: Vec<String>,
    member_ints: Int32Array,
) -> Result<Buffer> {
    check_exact_len(
        member_ints.len(),
        member_names.len() * PARTY_WINDOW_INT_STRIDE,
        "party_small_window_all member_ints",
    )?;
    let refs: Vec<&str> = member_names.iter().map(String::as_str).collect();
    Ok(Buffer::from(encode_party_small_window_all(
        js_num_to_wire_i32(leader_id),
        js_num_to_wire_i32(distribution),
        &refs,
        member_ints.as_ref(),
    )))
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn c4_encode_party_small_window_update(
    id: f64,
    name: String,
    cp: f64,
    max_cp: f64,
    hp: f64,
    max_hp: f64,
    mp: f64,
    max_mp: f64,
    lvl: f64,
    class_id: f64,
) -> Buffer {
    Buffer::from(encode_party_small_window_update(
        js_num_to_wire_i32(id),
        &name,
        js_num_to_wire_i32(cp),
        js_num_to_wire_i32(max_cp),
        js_num_to_wire_i32(hp),
        js_num_to_wire_i32(max_hp),
        js_num_to_wire_i32(mp),
        js_num_to_wire_i32(max_mp),
        js_num_to_wire_i32(lvl),
        js_num_to_wire_i32(class_id),
    ))
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn c4_encode_pledge_show_info_update(
    clan_id: f64,
    crest_id: f64,
    level: f64,
    castle_id: f64,
    clan_hall_id: f64,
    leader_level: f64,
    dissolving: f64,
    ally_id: f64,
    ally_name: String,
    ally_crest_id: f64,
) -> Buffer {
    Buffer::from(encode_pledge_show_info_update(
        js_num_to_wire_i32(clan_id),
        js_num_to_wire_i32(crest_id),
        js_num_to_wire_i32(level),
        js_num_to_wire_i32(castle_id),
        js_num_to_wire_i32(clan_hall_id),
        js_num_to_wire_i32(leader_level),
        js_num_to_wire_i32(dissolving),
        js_num_to_wire_i32(ally_id),
        &ally_name,
        js_num_to_wire_i32(ally_crest_id),
    ))
}

#[napi]
pub fn c4_encode_pledge_show_member_list_add(
    name: String,
    level: f64,
    class_id: f64,
    online_object_id: f64,
) -> Buffer {
    Buffer::from(encode_pledge_show_member_list_add(
        &name,
        js_num_to_wire_i32(level),
        js_num_to_wire_i32(class_id),
        js_num_to_wire_i32(online_object_id),
    ))
}

#[napi]
pub fn c4_encode_pledge_show_member_list_update(
    name: String,
    level: f64,
    class_id: f64,
    online_object_id: f64,
) -> Buffer {
    Buffer::from(encode_pledge_show_member_list_update(
        &name,
        js_num_to_wire_i32(level),
        js_num_to_wire_i32(class_id),
        js_num_to_wire_i32(online_object_id),
    ))
}

#[napi]
pub fn c4_encode_pledge_show_member_list_all(
    header: Int32Array,
    clan_name: String,
    leader_name: String,
    ally_name: String,
    member_names: Vec<String>,
    member_ints: Int32Array,
) -> Result<Buffer> {
    let hdr = as_exact_array::<i32, PLEDGE_ALL_HEADER_INTS>(header.as_ref(), "pledge_all header")?;
    check_exact_len(
        member_ints.len(),
        member_names.len() * PLEDGE_MEMBER_INT_STRIDE,
        "pledge_all member_ints",
    )?;
    let refs: Vec<&str> = member_names.iter().map(String::as_str).collect();
    Ok(Buffer::from(encode_pledge_show_member_list_all(
        hdr,
        &clan_name,
        &leader_name,
        &ally_name,
        &refs,
        member_ints.as_ref(),
    )))
}

#[napi]
pub fn c4_encode_quest_list(entries: Int32Array) -> Result<Buffer> {
    check_stride(entries.len(), 2, "quest_list entries")?;
    Ok(Buffer::from(encode_quest_list(entries.as_ref())))
}

#[napi]
pub fn c4_encode_relation_changed(
    actor_id: f64,
    relation: f64,
    auto_attackable: f64,
    karma: f64,
    pvp_flag: f64,
) -> Buffer {
    Buffer::from(encode_relation_changed(
        js_num_to_wire_i32(actor_id),
        js_num_to_wire_i32(relation),
        js_num_to_wire_i32(auto_attackable),
        js_num_to_wire_i32(karma),
        js_num_to_wire_i32(pvp_flag),
    ))
}

#[napi]
pub fn c4_encode_shortcut_init(entries: Int32Array) -> Result<Buffer> {
    check_stride(entries.len(), 5, "shortcut_init entries")?;
    Ok(Buffer::from(encode_shortcut_init(entries.as_ref())))
}

#[napi]
pub fn c4_encode_skills_list(entries: Int32Array) -> Result<Buffer> {
    check_stride(entries.len(), 3, "skills_list entries")?;
    Ok(Buffer::from(encode_skills_list(entries.as_ref())))
}

#[napi]
pub fn c4_encode_door_info(
    object_id: f64,
    door_id: f64,
    include_state: bool,
    open: bool,
    max_hp: f64,
    hp: f64,
) -> Buffer {
    Buffer::from(encode_door_info(
        js_num_to_wire_i32(object_id),
        js_num_to_wire_i32(door_id),
        include_state,
        open,
        js_num_to_wire_i32(max_hp),
        js_num_to_wire_i32(hp),
    ))
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn c4_encode_door_status_update(
    object_id: f64,
    open: bool,
    damage: f64,
    attackable: bool,
    door_id: f64,
    max_hp: f64,
    hp: f64,
) -> Buffer {
    Buffer::from(encode_door_status_update(
        js_num_to_wire_i32(object_id),
        open,
        js_num_to_wire_i32(damage),
        attackable,
        js_num_to_wire_i32(door_id),
        js_num_to_wire_i32(max_hp),
        js_num_to_wire_i32(hp),
    ))
}
