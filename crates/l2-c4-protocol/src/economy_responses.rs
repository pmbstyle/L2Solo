//! Lineage 2 Chronicle 4 economy, inventory, trade, warehouse, private store, multisell,
//! and recipe response packet encoders (`#![forbid(unsafe_code)]`).

use crate::wire::{js_num_to_wire_i16, js_num_to_wire_i32, wire_d_bounded, wire_h_bounded, PacketWriter};

/// Row stride for `encode_items_list` / `encode_pet_item_list` (`ITEM_LIST_F64_STRIDE = 8`):
/// `[class1, id, self_id, amount, class2, equipped, body_part, enchant]`.
pub const ITEM_LIST_F64_STRIDE: usize = 8;

pub fn encode_items_list(popup: bool, rows: &[f64]) -> Vec<u8> {
    let chunks = rows.as_chunks::<ITEM_LIST_F64_STRIDE>().0;
    let count = chunks.len().min(i16::MAX as usize);
    let mut w = PacketWriter::with_capacity(0x1b, 16 + count * 28);
    w.write_h(i16::from(popup)).write_h(count as i16);
    for row in &chunks[..count] {
        w.write_h(js_num_to_wire_i16(row[0]))
            .write_d(js_num_to_wire_i32(row[1]))
            .write_d(js_num_to_wire_i32(row[2]))
            .write_d_u32(wire_d_bounded(row[3]))
            .write_h(js_num_to_wire_i16(row[4]))
            .write_h(0x00)
            .write_h(js_num_to_wire_i16(row[5]))
            .write_d_u32(wire_d_bounded(row[6]))
            .write_h(wire_h_bounded(row[7]))
            .write_h(0x00);
    }
    w.finish(true)
}

pub fn encode_pet_item_list(rows: &[f64]) -> Vec<u8> {
    let chunks = rows.as_chunks::<ITEM_LIST_F64_STRIDE>().0;
    let count = chunks.len().min(i16::MAX as usize);
    let mut w = PacketWriter::with_capacity(0xb2, 16 + count * 28);
    w.write_h(count as i16);
    for row in &chunks[..count] {
        w.write_h(js_num_to_wire_i16(row[0]))
            .write_d(js_num_to_wire_i32(row[1]))
            .write_d(js_num_to_wire_i32(row[2]))
            .write_d_u32(wire_d_bounded(row[3]))
            .write_h(js_num_to_wire_i16(row[4]))
            .write_h(0xff)
            .write_h(if !row[5].is_nan() && row[5] != 0.0 { 1 } else { 0 })
            .write_d_u32(wire_d_bounded(row[6]))
            .write_h(wire_h_bounded(row[7]))
            .write_h(0x00);
    }
    w.finish(true)
}

/// Row stride for `TradeItemLine` (`TRADE_ITEM_F64_STRIDE = 7`):
/// `[class1, id, self_id, amount, class2, body_part, enchant]`.
pub const TRADE_ITEM_F64_STRIDE: usize = 7;

#[inline]
fn write_trade_item(w: &mut PacketWriter, row: &[f64; TRADE_ITEM_F64_STRIDE]) {
    w.write_h(js_num_to_wire_i16(row[0]))
        .write_d(js_num_to_wire_i32(row[1]))
        .write_d(js_num_to_wire_i32(row[2]))
        .write_d_u32(wire_d_bounded(row[3]))
        .write_h(js_num_to_wire_i16(row[4]))
        .write_h(0x00)
        .write_d_u32(wire_d_bounded(row[5]))
        .write_h(wire_h_bounded(row[6]))
        .write_h(0x00)
        .write_h(0x00);
}

pub fn encode_trade_start(partner_id: i32, rows: &[f64]) -> Vec<u8> {
    let chunks = rows.as_chunks::<TRADE_ITEM_F64_STRIDE>().0;
    let count = chunks.len().min(i16::MAX as usize);
    let mut w = PacketWriter::with_capacity(0x1e, 16 + count * 28);
    w.write_d(partner_id).write_h(count as i16);
    for row in &chunks[..count] {
        write_trade_item(&mut w, row);
    }
    w.finish(true)
}

pub fn encode_trade_own_add(row: &[f64; TRADE_ITEM_F64_STRIDE]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x20, 40);
    w.write_h(1);
    write_trade_item(&mut w, row);
    w.finish(true)
}

pub fn encode_trade_other_add(row: &[f64; TRADE_ITEM_F64_STRIDE]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x21, 40);
    w.write_h(1);
    write_trade_item(&mut w, row);
    w.finish(true)
}

/// Row stride for `TradeUpdate` (`TRADE_UPDATE_F64_STRIDE = 8`):
/// `[kind, class1, id, self_id, available_amount, class2, body_part, enchant]`.
/// `kind` is `3` when a stackable item still has a remainder in the owner's
/// inventory after offering `count`, otherwise `2`.
pub const TRADE_UPDATE_F64_STRIDE: usize = 8;

/// C4 `TradeUpdate` (0x74): refreshes the owner's tradable inventory view in
/// the trade window after adding an item (`TradeOwnAdd` + `TradeUpdate`).
///
/// Mirrors the C4 reference (`L2JLisvus TradeUpdate.writeImpl`): `count` rows,
/// one per offered item, each with the remaining inventory amount (`kind` 3)
/// or `kind` 2 when nothing remains/non-stackable. aCis/Interlude writes only
/// the just-added row with `count = 1`; both span the same item line layout.
pub fn encode_trade_update(rows: &[f64]) -> Vec<u8> {
    let chunks = rows.as_chunks::<TRADE_UPDATE_F64_STRIDE>().0;
    let count = chunks.len().min(i16::MAX as usize);
    let mut w = PacketWriter::with_capacity(0x74, 16 + count * 44);
    w.write_h(count as i16);
    for row in &chunks[..count] {
        w.write_h(js_num_to_wire_i16(row[0]));
        let item = [row[1], row[2], row[3], row[4], row[5], row[6], row[7]];
        write_trade_item(&mut w, &item);
    }
    w.finish(true)
}

/// Row stride for `WareHouseDepositList` / `WareHouseWithdrawalList` (`WAREHOUSE_ITEM_F64_STRIDE = 7`):
/// `[class1, id, self_id, amount, class2, body_part, enchant]`.
pub const WAREHOUSE_ITEM_F64_STRIDE: usize = 7;

fn encode_warehouse_list(opcode: u8, wh_type: i16, adena: i32, rows: &[f64]) -> Vec<u8> {
    let chunks = rows.as_chunks::<WAREHOUSE_ITEM_F64_STRIDE>().0;
    let count = chunks.len().min(i16::MAX as usize);
    let mut w = PacketWriter::with_capacity(opcode, 16 + count * 32);
    w.write_h(wh_type).write_d(adena).write_h(count as i16);
    for row in &chunks[..count] {
        let id = js_num_to_wire_i32(row[1]);
        w.write_h(js_num_to_wire_i16(row[0]))
            .write_d(id)
            .write_d(js_num_to_wire_i32(row[2]))
            .write_d_u32(wire_d_bounded(row[3]))
            .write_h(js_num_to_wire_i16(row[4]))
            .write_h(0)
            .write_d_u32(wire_d_bounded(row[5]))
            .write_h(wire_h_bounded(row[6]))
            .write_h(0)
            .write_h(0)
            .write_d(id);
    }
    w.finish(true)
}

pub fn encode_ware_house_deposit_list(wh_type: i16, adena: i32, rows: &[f64]) -> Vec<u8> {
    encode_warehouse_list(0x41, wh_type, adena, rows)
}

pub fn encode_ware_house_withdrawal_list(wh_type: i16, adena: i32, rows: &[f64]) -> Vec<u8> {
    encode_warehouse_list(0x42, wh_type, adena, rows)
}

/// Encodes C4 `PackageToList` (opcode `0xc2`): eligible same-account freight recipients.
pub fn encode_package_to_list(recipients: &[(i32, &str)]) -> Vec<u8> {
    let cap = 8 + recipients.iter().map(|(_, n)| 6 + n.len() * 2).sum::<usize>();
    let mut w = PacketWriter::with_capacity(0xc2, cap);
    w.write_d(recipients.len().min(i32::MAX as usize) as i32);
    for &(char_id, name) in recipients {
        w.write_d(char_id).write_s(name);
    }
    w.finish(true)
}

/// Encodes C4 `PackageSendableList` (opcode `0xc3`): inventory items eligible to send via freight.
/// Uses the same 7-element row stride as `WareHouseDepositList` (`WAREHOUSE_ITEM_F64_STRIDE`).
pub fn encode_package_sendable_list(target_char_id: i32, adena: i32, rows: &[f64]) -> Vec<u8> {
    let chunks = rows.as_chunks::<WAREHOUSE_ITEM_F64_STRIDE>().0;
    let count = chunks.len().min(i32::MAX as usize);
    let mut w = PacketWriter::with_capacity(0xc3, 16 + count * 32);
    w.write_d(target_char_id)
        .write_d(adena)
        .write_d(count as i32);
    for row in &chunks[..count] {
        let id = js_num_to_wire_i32(row[1]);
        w.write_h(js_num_to_wire_i16(row[0]))
            .write_d(id)
            .write_d(js_num_to_wire_i32(row[2]))
            .write_d_u32(wire_d_bounded(row[3]))
            .write_h(js_num_to_wire_i16(row[4]))
            .write_h(0)
            .write_d_u32(wire_d_bounded(row[5]))
            .write_h(wire_h_bounded(row[6]))
            .write_h(0)
            .write_h(0)
            .write_d(id);
    }
    w.finish(true)
}

/// Row stride for `SellList` (`SELL_LIST_F64_STRIDE = 7`):
/// `[class1, id, self_id, amount, class2, body_part, price]`.
pub const SELL_LIST_F64_STRIDE: usize = 7;

pub fn encode_sell_list(adena: f64, rows: &[f64]) -> Vec<u8> {
    let chunks = rows.as_chunks::<SELL_LIST_F64_STRIDE>().0;
    let count = chunks.len().min(i16::MAX as usize);
    let mut w = PacketWriter::with_capacity(0x10, 24 + count * 32);
    w.write_d_u32(wire_d_bounded(adena))
        .write_d(0)
        .write_h(count as i16);
    for row in &chunks[..count] {
        w.write_h(js_num_to_wire_i16(row[0]))
            .write_d(js_num_to_wire_i32(row[1]))
            .write_d(js_num_to_wire_i32(row[2]))
            .write_d_u32(wire_d_bounded(row[3]))
            .write_h(js_num_to_wire_i16(row[4]))
            .write_h(0)
            .write_d_u32(wire_d_bounded(row[5]))
            .write_h(0)
            .write_h(0)
            .write_h(0)
            .write_d_u32(wire_d_bounded(row[6]));
    }
    w.finish(true)
}

/// Row stride for `PurchaseList` (`PURCHASE_LIST_F64_STRIDE = 8`):
/// `[class1, id, self_id, amount, class2, body_part, enchant, price]`.
pub const PURCHASE_LIST_F64_STRIDE: usize = 8;

pub fn encode_purchase_list(adena: f64, list_id: f64, rows: &[f64]) -> Vec<u8> {
    let chunks = rows.as_chunks::<PURCHASE_LIST_F64_STRIDE>().0;
    let count = chunks.len().min(i16::MAX as usize);
    let mut w = PacketWriter::with_capacity(0x11, 24 + count * 32);
    w.write_d_u32(wire_d_bounded(adena))
        .write_d_u32(wire_d_bounded(list_id))
        .write_h(count as i16);
    for row in &chunks[..count] {
        w.write_h(js_num_to_wire_i16(row[0]))
            .write_d(js_num_to_wire_i32(row[1]))
            .write_d(js_num_to_wire_i32(row[2]))
            .write_d_u32(wire_d_bounded(row[3]))
            .write_h(js_num_to_wire_i16(row[4]))
            .write_h(0)
            .write_d_u32(wire_d_bounded(row[5]))
            .write_h(wire_h_bounded(row[6]))
            .write_h(0)
            .write_h(0)
            .write_d_u32(wire_d_bounded(row[7]));
    }
    w.finish(true)
}

/// Entry stride for `MultiSellList` (`MULTISELL_ENTRY_I32_STRIDE = 6`):
/// `[entry_id, prod_self_id, prod_body_part, prod_class2, prod_amount, ing_count]`.
pub const MULTISELL_ENTRY_I32_STRIDE: usize = 6;
/// Header stride for multi-product `MultiSellList` (`MULTISELL_MULTI_ENTRY_I32_STRIDE = 3`):
/// `[entry_id, prod_count, ing_count]`.
pub const MULTISELL_MULTI_ENTRY_I32_STRIDE: usize = 3;
/// Product stride (`MULTISELL_PROD_I32_STRIDE = 4`): `[self_id, body_part, class2, amount]`.
pub const MULTISELL_PROD_I32_STRIDE: usize = 4;
/// Ingredient stride (`MULTISELL_ING_I32_STRIDE = 3`): `[self_id, class2, amount]`.
pub const MULTISELL_ING_I32_STRIDE: usize = 3;

pub fn encode_multi_sell_list(
    list_id: i32,
    page: i32,
    finished: bool,
    page_size: i32,
    entries: &[i32],
    ingredients: &[i32],
) -> Vec<u8> {
    encode_multi_sell_list_with_enchants(list_id, page, finished, page_size, entries, &[], ingredients, &[])
}

/// Encodes `MultiSellList` (`0xd0`) preserving per-product and per-ingredient enchant levels
/// for `maintainEnchantment` (`keep_enchanted`) lists. Missing trailing enchant entries default to `0`.
#[allow(clippy::too_many_arguments)]
pub fn encode_multi_sell_list_with_enchants(
    list_id: i32,
    page: i32,
    finished: bool,
    page_size: i32,
    entries: &[i32],
    product_enchants: &[i16],
    ingredients: &[i32],
    ingredient_enchants: &[i16],
) -> Vec<u8> {
    let entry_chunks = entries.as_chunks::<MULTISELL_ENTRY_I32_STRIDE>().0;
    let mut headers = Vec::with_capacity(entry_chunks.len() * MULTISELL_MULTI_ENTRY_I32_STRIDE);
    let mut products = Vec::with_capacity(entry_chunks.len() * MULTISELL_PROD_I32_STRIDE);
    for entry in entry_chunks {
        headers.extend_from_slice(&[entry[0], 1, entry[5]]);
        products.extend_from_slice(&[entry[1], entry[2], entry[3], entry[4]]);
    }
    encode_multi_sell_list_with_products(
        list_id,
        page,
        finished,
        page_size,
        &headers,
        &products,
        product_enchants,
        ingredients,
        ingredient_enchants,
    )
}

/// Encodes `MultiSellList` (`0xd0`) with arbitrary product counts per entry
/// (`headers`: `[entry_id, prod_count, ing_count]`, `products`: `[self_id, body_part, class2, amount]`,
/// `ingredients`: `[self_id, class2, amount]`). Missing trailing enchant entries default to `0`.
#[allow(clippy::too_many_arguments)]
pub fn encode_multi_sell_list_with_products(
    list_id: i32,
    page: i32,
    finished: bool,
    page_size: i32,
    headers: &[i32],
    products: &[i32],
    product_enchants: &[i16],
    ingredients: &[i32],
    ingredient_enchants: &[i16],
) -> Vec<u8> {
    let header_chunks = headers.as_chunks::<MULTISELL_MULTI_ENTRY_I32_STRIDE>().0;
    let prod_chunks = products.as_chunks::<MULTISELL_PROD_I32_STRIDE>().0;
    let ing_chunks = ingredients.as_chunks::<MULTISELL_ING_I32_STRIDE>().0;
    let mut w = PacketWriter::with_capacity(
        0xd0,
        32 + header_chunks.len() * 10 + prod_chunks.len() * 14 + ing_chunks.len() * 10,
    );
    w.write_d(list_id)
        .write_d(page)
        .write_d(i32::from(finished))
        .write_d(page_size)
        .write_d(header_chunks.len() as i32);

    let mut prod_pos = 0usize;
    let mut ing_pos = 0usize;
    for header in header_chunks {
        let prod_len = (header[1].max(0) as usize)
            .min(i16::MAX as usize)
            .min(prod_chunks.len().saturating_sub(prod_pos));
        let req_len = (header[2].max(0) as usize)
            .min(i16::MAX as usize)
            .min(ing_chunks.len().saturating_sub(ing_pos));
        w.write_d(header[0])
            .write_c(1)
            .write_h(prod_len as i16)
            .write_h(req_len as i16);
        for (offset, prod) in prod_chunks[prod_pos..prod_pos + prod_len].iter().enumerate() {
            let prod_enchant = product_enchants
                .get(prod_pos + offset)
                .copied()
                .unwrap_or(0);
            w.write_h_u16(u16::try_from(prod[0].clamp(0, i32::from(u16::MAX))).unwrap_or(0))
                .write_d(prod[1])
                .write_h(prod[2] as i16)
                .write_d(prod[3])
                .write_h(prod_enchant);
        }
        for (offset, ing) in ing_chunks[ing_pos..ing_pos + req_len].iter().enumerate() {
            let ing_enchant = ingredient_enchants
                .get(ing_pos + offset)
                .copied()
                .unwrap_or(0);
            w.write_h_u16(u16::try_from(ing[0].clamp(0, i32::from(u16::MAX))).unwrap_or(0))
                .write_h(ing[1] as i16)
                .write_d(ing[2])
                .write_h(ing_enchant);
        }
        prod_pos += prod_len;
        ing_pos += req_len;
    }
    w.finish(true)
}

/// Row stride for `PrivateStoreListBuy` (`PS_LIST_BUY_F64_STRIDE = 8`):
/// `[id, self_id, enchant, amount, ref_price, body_part, class2, price]`.
pub const PS_LIST_BUY_F64_STRIDE: usize = 8;

pub fn encode_private_store_list_buy(merchant_id: f64, adena: f64, rows: &[f64]) -> Vec<u8> {
    let count = rows.len() / PS_LIST_BUY_F64_STRIDE;
    let mut w = PacketWriter::with_capacity(0xb8, 24 + count * 34);
    w.write_d_u32(wire_d_bounded(merchant_id))
        .write_d_u32(wire_d_bounded(adena))
        .write_d(count as i32);
    for row in rows.as_chunks::<PS_LIST_BUY_F64_STRIDE>().0 {
        let amount = wire_d_bounded(row[3]);
        w.write_d(js_num_to_wire_i32(row[0]))
            .write_d(js_num_to_wire_i32(row[1]))
            .write_h(wire_h_bounded(row[2]))
            .write_d_u32(amount)
            .write_d_u32(wire_d_bounded(row[4]))
            .write_h(0)
            .write_d_u32(wire_d_bounded(row[5]))
            .write_h(js_num_to_wire_i16(row[6]))
            .write_d_u32(wire_d_bounded(row[7]))
            .write_d_u32(amount);
    }
    w.finish(true)
}

/// Row stride for `PrivateStoreListSell` (`PS_LIST_SELL_F64_STRIDE = 8`):
/// `[class2, id, self_id, count, enchant, body_part, price, ref_price]`.
pub const PS_LIST_SELL_F64_STRIDE: usize = 8;

pub fn encode_private_store_list_sell(
    seller_id: i32,
    package_sale: bool,
    adena: f64,
    rows: &[f64],
) -> Vec<u8> {
    let count = rows.len() / PS_LIST_SELL_F64_STRIDE;
    let mut w = PacketWriter::with_capacity(0x9b, 24 + count * 34);
    w.write_d(seller_id)
        .write_d(i32::from(package_sale))
        .write_d_u32(wire_d_bounded(adena))
        .write_d(count as i32);
    for row in rows.as_chunks::<PS_LIST_SELL_F64_STRIDE>().0 {
        w.write_d(js_num_to_wire_i32(row[0]))
            .write_d(js_num_to_wire_i32(row[1]))
            .write_d(js_num_to_wire_i32(row[2]))
            .write_d_u32(wire_d_bounded(row[3]))
            .write_h(0)
            .write_h(wire_h_bounded(row[4]))
            .write_h(0)
            .write_d_u32(wire_d_bounded(row[5]))
            .write_d_u32(wire_d_bounded(row[6]))
            .write_d_u32(wire_d_bounded(row[7]));
    }
    w.finish(true)
}

/// Candidate row stride for `PrivateStoreManageListBuy` (`PS_MANAGE_BUY_CAND_STRIDE = 5`):
/// `[self_id, amount, price, body_part, class2]`.
pub const PS_MANAGE_BUY_CAND_STRIDE: usize = 5;
/// Configured demand row stride (`PS_MANAGE_BUY_ROW_STRIDE = 7`):
/// `[self_id, enchant, count, template_price, body_part, class2, price]`.
pub const PS_MANAGE_BUY_ROW_STRIDE: usize = 7;

pub fn encode_private_store_manage_list_buy(
    actor_id: i32,
    adena: f64,
    candidates: &[f64],
    rows: &[f64],
) -> Vec<u8> {
    let cand_count = candidates.len() / PS_MANAGE_BUY_CAND_STRIDE;
    let row_count = rows.len() / PS_MANAGE_BUY_ROW_STRIDE;
    let mut w = PacketWriter::with_capacity(0xb7, 32 + cand_count * 22 + row_count * 30);
    w.write_d(actor_id)
        .write_d_u32(wire_d_bounded(adena))
        .write_d(cand_count as i32);
    for c in candidates.as_chunks::<PS_MANAGE_BUY_CAND_STRIDE>().0 {
        w.write_d(js_num_to_wire_i32(c[0]))
            .write_h(0)
            .write_d_u32(wire_d_bounded(c[1]))
            .write_d_u32(wire_d_bounded(c[2]))
            .write_h(0)
            .write_d_u32(wire_d_bounded(c[3]))
            .write_h(js_num_to_wire_i16(c[4]));
    }
    w.write_d(row_count as i32);
    for r in rows.as_chunks::<PS_MANAGE_BUY_ROW_STRIDE>().0 {
        let tpl_price = wire_d_bounded(r[3]);
        w.write_d(js_num_to_wire_i32(r[0]))
            .write_h(wire_h_bounded(r[1]))
            .write_d_u32(wire_d_bounded(r[2]))
            .write_d_u32(tpl_price)
            .write_h(0)
            .write_d_u32(wire_d_bounded(r[4]))
            .write_h(js_num_to_wire_i16(r[5]))
            .write_d_u32(wire_d_bounded(r[6]))
            .write_d_u32(tpl_price);
    }
    w.finish(true)
}

/// Available row stride for `PrivateStoreManageListSell` (`PS_MANAGE_SELL_AVAIL_STRIDE = 7`):
/// `[class2, id, self_id, amount, enchant, body_part, price]`.
pub const PS_MANAGE_SELL_AVAIL_STRIDE: usize = 7;
/// Current row stride (`PS_MANAGE_SELL_CUR_STRIDE = 8`):
/// `[class2, id, self_id, count, enchant, body_part, price, ref_price]`.
pub const PS_MANAGE_SELL_CUR_STRIDE: usize = 8;

pub fn encode_private_store_manage_list_sell(
    actor_id: i32,
    package_sale: bool,
    adena: f64,
    available: &[f64],
    current: &[f64],
) -> Vec<u8> {
    let avail_count = available.len() / PS_MANAGE_SELL_AVAIL_STRIDE;
    let cur_count = current.len() / PS_MANAGE_SELL_CUR_STRIDE;
    let mut w = PacketWriter::with_capacity(0x9a, 32 + avail_count * 30 + cur_count * 34);
    w.write_d(actor_id)
        .write_d(i32::from(package_sale))
        .write_d_u32(wire_d_bounded(adena))
        .write_d(avail_count as i32);
    for a in available.as_chunks::<PS_MANAGE_SELL_AVAIL_STRIDE>().0 {
        w.write_d(js_num_to_wire_i32(a[0]))
            .write_d(js_num_to_wire_i32(a[1]))
            .write_d(js_num_to_wire_i32(a[2]))
            .write_d_u32(wire_d_bounded(a[3]))
            .write_h(0)
            .write_h(wire_h_bounded(a[4]))
            .write_h(0)
            .write_d_u32(wire_d_bounded(a[5]))
            .write_d_u32(wire_d_bounded(a[6]));
    }
    w.write_d(cur_count as i32);
    for c in current.as_chunks::<PS_MANAGE_SELL_CUR_STRIDE>().0 {
        w.write_d(js_num_to_wire_i32(c[0]))
            .write_d(js_num_to_wire_i32(c[1]))
            .write_d(js_num_to_wire_i32(c[2]))
            .write_d_u32(wire_d_bounded(c[3]))
            .write_h(0)
            .write_h(wire_h_bounded(c[4]))
            .write_h(0)
            .write_d_u32(wire_d_bounded(c[5]))
            .write_d_u32(wire_d_bounded(c[6]))
            .write_d_u32(wire_d_bounded(c[7]));
    }
    w.finish(true)
}

pub fn encode_recipe_book_item_list(dwarven: bool, max_mp: i32, recipe_ids: &[i32]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xd6, 24 + recipe_ids.len() * 8);
    w.write_d(if dwarven { 0 } else { 1 })
        .write_d(max_mp)
        .write_d(recipe_ids.len() as i32);
    for (idx, &rid) in recipe_ids.iter().enumerate() {
        w.write_d(rid).write_d((idx + 1) as i32);
    }
    w.finish(true)
}

pub fn encode_recipe_item_make_info(
    recipe_id: i32,
    dwarven: bool,
    mp: i32,
    max_mp: i32,
    status: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xd7, 32);
    w.write_d(recipe_id)
        .write_d(if dwarven { 0 } else { 1 })
        .write_d(mp)
        .write_d(max_mp)
        .write_d(status);
    w.finish(true)
}

/// `entries`: flat `[recipe_id, price, ...]`.
pub fn encode_recipe_shop_manage_list(
    dwarven: bool,
    mp: f64,
    max_mp: f64,
    recipe_ids: &[f64],
    entries: &[f64],
) -> Vec<u8> {
    let entry_count = entries.len() / 2;
    let mut w = PacketWriter::with_capacity(0xd8, 32 + recipe_ids.len() * 8 + entry_count * 12);
    w.write_d(if dwarven { 0 } else { 1 })
        .write_d_u32(wire_d_bounded(mp))
        .write_d_u32(wire_d_bounded(max_mp))
        .write_d(recipe_ids.len() as i32);
    for (idx, &rid) in recipe_ids.iter().enumerate() {
        w.write_d_u32(wire_d_bounded(rid))
            .write_d((idx + 1) as i32);
    }
    w.write_d(entry_count as i32);
    for pair in entries.as_chunks::<2>().0 {
        w.write_d_u32(wire_d_bounded(pair[0]))
            .write_d(0)
            .write_d_u32(wire_d_bounded(pair[1]));
    }
    w.finish(true)
}

/// `entries`: flat `[recipe_id, price, ...]`.
pub fn encode_recipe_shop_sell_list(
    crafter_id: f64,
    mp: f64,
    max_mp: f64,
    adena: f64,
    entries: &[f64],
) -> Vec<u8> {
    let entry_count = entries.len() / 2;
    let mut w = PacketWriter::with_capacity(0xd9, 32 + entry_count * 12);
    w.write_d_u32(wire_d_bounded(crafter_id))
        .write_d_u32(wire_d_bounded(mp))
        .write_d_u32(wire_d_bounded(max_mp))
        .write_d_u32(wire_d_bounded(adena))
        .write_d(entry_count as i32);
    for pair in entries.as_chunks::<2>().0 {
        w.write_d_u32(wire_d_bounded(pair[0]))
            .write_d(0)
            .write_d_u32(wire_d_bounded(pair[1]));
    }
    w.finish(true)
}

/// C4 `RecipeShopItemInfo` (`0xda`, `cdddddd`).
pub fn encode_recipe_shop_item_info(
    crafter_id: i32,
    recipe_id: i32,
    mp: i32,
    max_mp: i32,
    status: i32,
    cost: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xda, 36);
    w.write_d(crafter_id)
        .write_d(recipe_id)
        .write_d(mp)
        .write_d(max_mp)
        .write_d(status)
        .write_d(cost);
    w.finish(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::PacketReader;

    #[test]
    fn economy_encoders_roundtrip_and_handle_nan_equipped() {
        let items = encode_items_list(true, &[4.0, 1001.0, 57.0, 5_000_000_000.0, 5.0, 1.0, 0.0, 7.0]);
        let mut ir = PacketReader::new(&items);
        assert_eq!(ir.opcode(), Some(0x1b));
        assert_eq!(ir.read_h().unwrap(), 1);
        assert_eq!(ir.read_h().unwrap(), 1);
        assert_eq!(ir.read_h().unwrap(), 4);
        assert_eq!(ir.read_d().unwrap(), 1001);
        assert_eq!(ir.read_d().unwrap(), 57);
        assert_eq!(ir.read_d().unwrap(), -1); // 0xffffffff saturated u32

        let rsi = encode_recipe_shop_item_info(10, 20, 75, 100, 1, 250);
        let mut rsr = PacketReader::new(&rsi);
        assert_eq!(rsr.opcode(), Some(0xda));
        assert_eq!(rsr.read_d().unwrap(), 10);
        assert_eq!(rsr.read_d().unwrap(), 20);
        assert_eq!(rsr.read_d().unwrap(), 75);
        assert_eq!(rsr.read_d().unwrap(), 100);
        assert_eq!(rsr.read_d().unwrap(), 1);
        assert_eq!(rsr.read_d().unwrap(), 250);
        // 1 (op) + 6*4 = 25 bytes; padded with 4-byte checksum slot to 32 bytes.
        assert_eq!(rsi.len(), 32);
        assert_eq!(rsr.remaining(), 7);
        assert!(rsr.read_b(7).unwrap().iter().all(|&b| b == 0));

        let pet_items = encode_pet_item_list(&[4.0, 1002.0, 1835.0, 10.0, 5.0, f64::NAN, 0.0, 0.0]);
        let mut pr = PacketReader::new(&pet_items);
        assert_eq!(pr.opcode(), Some(0xb2));
        assert_eq!(pr.read_h().unwrap(), 1);
        assert_eq!(pr.read_h().unwrap(), 4);
        assert_eq!(pr.read_d().unwrap(), 1002);
        assert_eq!(pr.read_d().unwrap(), 1835);
        assert_eq!(pr.read_d().unwrap(), 10);
        assert_eq!(pr.read_h().unwrap(), 5);
        assert_eq!(pr.read_h().unwrap(), 0xff);
        assert_eq!(pr.read_h().unwrap(), 0); // NaN equipped -> 0

        let wh = encode_ware_house_deposit_list(1, 500, &[4.0, 2001.0, 1835.0, 3.0, 5.0, 0.0, 5.0]);
        let mut wr = PacketReader::new(&wh);
        assert_eq!(wr.opcode(), Some(0x41));
        assert_eq!(wr.read_h().unwrap(), 1);
        assert_eq!(wr.read_d().unwrap(), 500);
        assert_eq!(wr.read_h().unwrap(), 1);
        let _ = wr.read_h().unwrap();
        assert_eq!(wr.read_d().unwrap(), 2001);

        let ms = encode_multi_sell_list(10, 1, true, 40, &[100_000, 1835, 0, 5, 1, 1], &[57, 5, 500]);
        let mut mr = PacketReader::new(&ms);
        assert_eq!(mr.opcode(), Some(0xd0));
        assert_eq!(mr.read_d().unwrap(), 10);
        assert_eq!(mr.read_d().unwrap(), 1);
        assert_eq!(mr.read_d().unwrap(), 1);
        assert_eq!(mr.read_d().unwrap(), 40);
        assert_eq!(mr.read_d().unwrap(), 1);

        let ms_ench = encode_multi_sell_list_with_enchants(
            1001,
            1,
            true,
            40,
            &[100_003, 156, 128, 0, 1, 2],
            &[3],
            &[123, 0, 1, 57, 5, 1150],
            &[3, 0],
        );
        let mut er = PacketReader::new(&ms_ench);
        assert_eq!(er.opcode(), Some(0xd0));
        assert_eq!(er.read_d().unwrap(), 1001);
        assert_eq!(er.read_d().unwrap(), 1);
        assert_eq!(er.read_d().unwrap(), 1);
        assert_eq!(er.read_d().unwrap(), 40);
        assert_eq!(er.read_d().unwrap(), 1);
        assert_eq!(er.read_d().unwrap(), 100_003);
        assert_eq!(er.read_c().unwrap(), 1);
        assert_eq!(er.read_h().unwrap(), 1);
        assert_eq!(er.read_h().unwrap(), 2);
        assert_eq!(er.read_h().unwrap(), 156);
        let _ = er.read_d().unwrap();
        let _ = er.read_h().unwrap();
        assert_eq!(er.read_d().unwrap(), 1);
        assert_eq!(er.read_h().unwrap(), 3);
        assert_eq!(er.read_h().unwrap(), 123);
        let _ = er.read_h().unwrap();

        let ms_multi = encode_multi_sell_list_with_products(
            511,
            1,
            true,
            40,
            &[1_100_000, 2, 1],
            &[1894, 0, 5, 1, 57, 0, 5, 210],
            &[0, 0],
            &[4407, 5, 6],
            &[0],
        );
        let mut mmr = PacketReader::new(&ms_multi);
        assert_eq!(mmr.opcode(), Some(0xd0));
        assert_eq!(mmr.read_d().unwrap(), 511);
        assert_eq!(mmr.read_d().unwrap(), 1);
        assert_eq!(mmr.read_d().unwrap(), 1);
        assert_eq!(mmr.read_d().unwrap(), 40);
        assert_eq!(mmr.read_d().unwrap(), 1);
        assert_eq!(mmr.read_d().unwrap(), 1_100_000);
        assert_eq!(mmr.read_c().unwrap(), 1);
        assert_eq!(mmr.read_h().unwrap(), 2);
        assert_eq!(mmr.read_h().unwrap(), 1);
        assert_eq!(mmr.read_h().unwrap(), 1894);
        assert_eq!(mmr.read_d().unwrap(), 0);
        assert_eq!(mmr.read_h().unwrap(), 5);
        assert_eq!(mmr.read_d().unwrap(), 1);
        assert_eq!(mmr.read_h().unwrap(), 0);
        assert_eq!(mmr.read_h().unwrap(), 57);
        assert_eq!(mmr.read_d().unwrap(), 0);
        assert_eq!(mmr.read_h().unwrap(), 5);
        assert_eq!(mmr.read_d().unwrap(), 210);
        assert_eq!(mmr.read_h().unwrap(), 0);
        assert_eq!(mmr.read_h().unwrap(), 4407);
        assert_eq!(mmr.read_h().unwrap(), 5);
        assert_eq!(mmr.read_d().unwrap(), 6);
        assert_eq!(mmr.read_h().unwrap(), 0);
        assert_eq!(er.read_d().unwrap(), 1);
        assert_eq!(er.read_h().unwrap(), 3);
        assert_eq!(er.read_h().unwrap(), 57);
        let _ = er.read_h().unwrap();
        assert_eq!(er.read_d().unwrap(), 1150);
        assert_eq!(er.read_h().unwrap(), 0);
    }

    #[test]
    fn trade_update_layout_matches_c4_wire() {
        let rows = [
            3.0, 4.0, 1001.0, 1835.0, 5.0, 5.0, 0.0, 7.0,
            2.0, 0.0, 1002.0, 1060.0, 1.0, 0.0, 1.0, 0.0,
        ];
        let pkt = encode_trade_update(&rows);
        let mut r = PacketReader::new(&pkt);
        assert_eq!(r.opcode(), Some(0x74));
        assert_eq!(r.read_h().unwrap(), 2);
        assert_eq!(r.read_h().unwrap(), 3);
        assert_eq!(r.read_h().unwrap(), 4);
        assert_eq!(r.read_d().unwrap(), 1001);
        assert_eq!(r.read_d().unwrap(), 1835);
        assert_eq!(r.read_d().unwrap(), 5);
        assert_eq!(r.read_h().unwrap(), 5);
        assert_eq!(r.read_h().unwrap(), 0);
        assert_eq!(r.read_d().unwrap(), 0);
        assert_eq!(r.read_h().unwrap(), 7);
        assert_eq!(r.read_h().unwrap(), 0);
        assert_eq!(r.read_h().unwrap(), 0);
        assert_eq!(r.read_h().unwrap(), 2);
        assert_eq!(r.read_h().unwrap(), 0);
        assert_eq!(r.read_d().unwrap(), 1002);
        assert_eq!(r.read_d().unwrap(), 1060);
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_h().unwrap(), 0);
        assert_eq!(r.read_h().unwrap(), 0);
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_h().unwrap(), 0);
        assert_eq!(r.read_h().unwrap(), 0);
        assert_eq!(r.read_h().unwrap(), 0);
    }

    #[test]
    fn freight_package_to_and_sendable_lists_encode_c4_wire_layout() {
        let to_pkt = encode_package_to_list(&[(42, "AltOne"), (99, "AltTwo")]);
        let mut r = PacketReader::new(&to_pkt);
        assert_eq!(r.opcode(), Some(0xc2));
        assert_eq!(r.read_d().unwrap(), 2);
        assert_eq!(r.read_d().unwrap(), 42);
        assert_eq!(r.read_s().unwrap(), "AltOne");
        assert_eq!(r.read_d().unwrap(), 99);
        assert_eq!(r.read_s().unwrap(), "AltTwo");

        let rows = [4.0, 501.0, 1060.0, 5.0, 5.0, 0.0, 0.0];
        let send_pkt = encode_package_sendable_list(42, 12_345, &rows);
        let mut sr = PacketReader::new(&send_pkt);
        assert_eq!(sr.opcode(), Some(0xc3));
        assert_eq!(sr.read_d().unwrap(), 42);
        assert_eq!(sr.read_d().unwrap(), 12_345);
        assert_eq!(sr.read_d().unwrap(), 1);
        assert_eq!(sr.read_h().unwrap(), 4);
        assert_eq!(sr.read_d().unwrap(), 501);
        assert_eq!(sr.read_d().unwrap(), 1060);
        assert_eq!(sr.read_d().unwrap(), 5);
        assert_eq!(sr.read_h().unwrap(), 5);
        assert_eq!(sr.read_h().unwrap(), 0);
        assert_eq!(sr.read_d().unwrap(), 0);
        assert_eq!(sr.read_h().unwrap(), 0);
        assert_eq!(sr.read_h().unwrap(), 0);
        assert_eq!(sr.read_h().unwrap(), 0);
        assert_eq!(sr.read_d().unwrap(), 501);
    }
}
