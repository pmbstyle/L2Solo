//! Thin, stateless, `worker_threads`-safe Node-API bindings for
//! `l2_bot_policy_core::compact_bytes` (`bot_compact_*`) and
//! `l2_bot_policy_core::price_decision` (`bot_price_*`).

use l2_bot_policy_core::{
    compact_bytes::{
        decode_double, decode_number, decode_signed, decode_text, decode_uint, encode_double,
        encode_number, encode_signed, encode_text, encode_uint, from_base64,
    },
    price_decision::{
        ask_grid_prices, cheaper_asks, choose_ask_plan, choose_bid_plan, choose_by_value_index,
        choose_by_weight_index, choose_slots, evaluate_standing_ask, exit_competition,
        finish_ask_roll, finish_bid_roll, has_finite_value, phi, prepare_ask_grid, purchase_cost,
        sale_outcome, sale_utility, trader_of, wait_rate, willing_units_at, AskChoice,
        AskGridEntry, AskPlan, AskRow, BidPlan, DemandSpec, PreparedAskGrid, PreparedDemand,
        Rival, GRID,
    },
};
use napi::bindgen_prelude::*;
use napi::{JsFunction, JsUnknown, ValueType};
use napi_derive::napi;

// ---------------------------------------------------------------------------
// CompactBytes (`BotCompactWriter`, `BotCompactReader`, `bot_compact_*`)
// ---------------------------------------------------------------------------

#[napi]
pub struct BotCompactWriter {
    buf: Vec<u8>,
}

#[napi]
impl BotCompactWriter {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            buf: Vec::with_capacity(64),
        }
    }

    #[napi]
    pub fn uint(&mut self, value: JsUnknown) -> Result<()> {
        if value.get_type()? != ValueType::Number {
            return Err(Error::from_reason("compact integer"));
        }
        let num = value.coerce_to_number()?.get_double()?;
        let bytes = encode_uint(num).map_err(|e| Error::from_reason(e.as_str()))?;
        self.buf.extend_from_slice(&bytes);
        Ok(())
    }

    #[napi]
    pub fn signed(&mut self, value: JsUnknown) -> Result<()> {
        if value.get_type()? != ValueType::Number {
            return Err(Error::from_reason("compact signed"));
        }
        let num = value.coerce_to_number()?.get_double()?;
        let bytes = encode_signed(num).map_err(|e| Error::from_reason(e.as_str()))?;
        self.buf.extend_from_slice(&bytes);
        Ok(())
    }

    #[napi]
    pub fn double(&mut self, value: f64) {
        self.buf.extend_from_slice(&encode_double(value));
    }

    #[napi]
    pub fn byte(&mut self, value: u32) {
        self.buf.push(value as u8);
    }

    #[napi]
    pub fn raw(&mut self, value: Uint8Array) {
        self.buf.extend_from_slice(value.as_ref());
    }

    #[napi]
    pub fn number(&mut self, value: JsUnknown, nullable: bool) -> Result<()> {
        let opt = match value.get_type()? {
            ValueType::Null if nullable => None,
            ValueType::Number => Some(value.coerce_to_number()?.get_double()?),
            _ => return Err(Error::from_reason("compact number")),
        };
        let bytes = encode_number(opt, nullable).map_err(|e| Error::from_reason(e.as_str()))?;
        self.buf.extend_from_slice(&bytes);
        Ok(())
    }

    #[napi]
    pub fn text(&mut self, value: String) -> Result<()> {
        let bytes = encode_text(&value).map_err(|e| Error::from_reason(e.as_str()))?;
        self.buf.extend_from_slice(&bytes);
        Ok(())
    }

    #[napi]
    pub fn finish(&self) -> Uint8Array {
        Uint8Array::new(self.buf.clone())
    }
}

#[napi]
pub struct BotCompactReader {
    buf: Vec<u8>,
    pos: usize,
}

#[napi]
impl BotCompactReader {
    #[napi(constructor)]
    pub fn new(bytes: Uint8Array) -> Self {
        Self {
            buf: bytes.as_ref().to_vec(),
            pos: 0,
        }
    }

    #[napi]
    pub fn byte(&mut self) -> Result<u32> {
        if self.pos >= self.buf.len() {
            return Err(Error::from_reason("compact truncation"));
        }
        let b = self.buf[self.pos] as u32;
        self.pos += 1;
        Ok(b)
    }

    #[napi]
    pub fn raw(&mut self, size: f64) -> Result<Buffer> {
        let rem = self.buf.len() - self.pos;
        if !(size.is_finite() && size >= 0.0 && size <= rem as f64) {
            return Err(Error::from_reason("compact truncation"));
        }
        let n = size as usize;
        let out = Buffer::from(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        Ok(out)
    }

    #[napi]
    pub fn uint(&mut self) -> Result<f64> {
        let (v, next) =
            decode_uint(&self.buf, self.pos).map_err(|e| Error::from_reason(e.as_str()))?;
        self.pos = next;
        Ok(v)
    }

    #[napi]
    pub fn signed(&mut self) -> Result<f64> {
        let (v, next) =
            decode_signed(&self.buf, self.pos).map_err(|e| Error::from_reason(e.as_str()))?;
        self.pos = next;
        Ok(v)
    }

    #[napi]
    pub fn double(&mut self) -> Result<f64> {
        let (v, next) =
            decode_double(&self.buf, self.pos).map_err(|e| Error::from_reason(e.as_str()))?;
        self.pos = next;
        Ok(v)
    }

    #[napi]
    pub fn number(&mut self, nullable: bool) -> Result<Option<f64>> {
        let (v, next) = decode_number(&self.buf, self.pos, nullable)
            .map_err(|e| Error::from_reason(e.as_str()))?;
        self.pos = next;
        Ok(v)
    }

    #[napi]
    pub fn text(&mut self) -> Result<String> {
        let (v, next) =
            decode_text(&self.buf, self.pos).map_err(|e| Error::from_reason(e.as_str()))?;
        self.pos = next;
        Ok(v)
    }

    #[napi]
    pub fn list_count(&mut self) -> Result<u32> {
        let count = self.uint()?;
        let rem = self.buf.len() - self.pos;
        if count > rem as f64 {
            return Err(Error::from_reason("compact list"));
        }
        Ok(count as u32)
    }

    #[napi]
    pub fn rest(&mut self) -> Buffer {
        let out = Buffer::from(&self.buf[self.pos..]);
        self.pos = self.buf.len();
        out
    }

    #[napi]
    pub fn done(&self) -> bool {
        self.pos == self.buf.len()
    }
}

#[napi]
pub fn bot_compact_from_base64(text: JsUnknown, max_bytes: f64) -> Result<Option<Uint8Array>> {
    if text.get_type()? != ValueType::String {
        return Ok(None);
    }
    let s = text.coerce_to_string()?.into_utf8()?.into_owned()?;
    Ok(from_base64(&s, max_bytes).map(Uint8Array::new))
}

// ---------------------------------------------------------------------------
// PriceDecision (`bot_price_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsTrader {
    pub wait: f64,
    pub assertiveness: f64,
    pub caution: f64,
    pub understanding: f64,
}

#[napi(object)]
pub struct JsSaleOutcome {
    pub known: bool,
    pub sold: f64,
    pub residual: f64,
    pub receipts: f64,
    pub residual_value: f64,
}

#[napi(object)]
pub struct JsCheaperAsks {
    pub cheaper_units: f64,
    pub tail: bool,
}

#[napi(object)]
pub struct JsExitCompetition {
    pub cheaper_units: f64,
    pub limit: bool,
}

#[napi(object)]
pub struct JsPreparedAskGrid {
    pub width: f64,
    pub reference: f64,
    pub npc_value: f64,
    pub keep: f64,
    pub keep_value: f64,
    pub known: bool,
    pub has_demand_meta: bool,
    pub packed: Float64Array,
}

#[napi(object)]
pub struct JsAskChoice {
    pub price: f64,
    pub value: f64,
    pub money: f64,
    pub sold: Option<f64>,
    pub residual: Option<f64>,
    pub npc: bool,
    pub npc_value: f64,
    pub known: bool,
    pub source_idx: Option<u32>,
    pub applicable_units: Option<f64>,
    pub willing_units: Option<f64>,
    pub delay_hours: Option<f64>,
}

#[napi(object)]
pub struct JsBidChoice {
    pub price: f64,
    pub value: f64,
}

#[inline]
fn call_roll(roll_fn: &JsFunction) -> Result<f64> {
    roll_fn
        .call_without_args(None)?
        .coerce_to_number()?
        .get_double()
}

fn parse_asks(asks_flat: &[f64]) -> Result<Vec<AskRow>> {
    if !asks_flat.len().is_multiple_of(4) {
        return Err(Error::from_reason("asks_flat length must be a multiple of 4"));
    }
    let mut rows = Vec::with_capacity(asks_flat.len() / 4);
    for chunk in asks_flat.chunks_exact(4) {
        rows.push(AskRow {
            owner_id: chunk[0],
            enchant: chunk[1],
            price: chunk[2],
            count: chunk[3],
        });
    }
    Ok(rows)
}

fn parse_rivals(rivals_flat: &[f64]) -> Result<Vec<Rival>> {
    if !rivals_flat.len().is_multiple_of(2) {
        return Err(Error::from_reason("rivals_flat length must be a multiple of 2"));
    }
    let mut rivals = Vec::with_capacity(rivals_flat.len() / 2);
    for chunk in rivals_flat.chunks_exact(2) {
        rivals.push(Rival {
            landed: chunk[0],
            units: chunk[1],
        });
    }
    Ok(rivals)
}

fn parse_demands(demands_flat: &[f64], price_count: usize) -> Result<(Vec<Vec<DemandSpec>>, Vec<DemandSpec>)> {
    if !demands_flat.len().is_multiple_of(7) {
        return Err(Error::from_reason("demands_flat length must be a multiple of 7"));
    }
    if price_count == 0 {
        let mut shared = Vec::with_capacity(demands_flat.len() / 7);
        for chunk in demands_flat.chunks_exact(7) {
            shared.push(DemandSpec {
                source_idx: chunk[1] as u32,
                applicable_units: chunk[2],
                delay_hours: chunk[3],
                conditional_units: if chunk[4] != 0.0 { Some(chunk[5]) } else { None },
                backed_units: chunk[6],
            });
        }
        Ok((Vec::new(), shared))
    } else {
        if price_count > GRID.len() {
            return Err(Error::from_reason("price_count exceeds ask grid size"));
        }
        let mut per_price = vec![Vec::new(); price_count];
        for chunk in demands_flat.chunks_exact(7) {
            let p_f = chunk[0];
            if p_f.is_finite() && p_f.fract() == 0.0 && p_f >= 0.0 && p_f < price_count as f64 {
                per_price[p_f as usize].push(DemandSpec {
                    source_idx: chunk[1] as u32,
                    applicable_units: chunk[2],
                    delay_hours: chunk[3],
                    conditional_units: if chunk[4] != 0.0 { Some(chunk[5]) } else { None },
                    backed_units: chunk[6],
                });
            }
        }
        Ok((per_price, Vec::new()))
    }
}

fn pack_entries(entries: &[AskGridEntry]) -> Vec<f64> {
    let mut total = 0usize;
    for entry in entries {
        total += 3 + entry.demands.len() * 6;
    }
    let mut out = Vec::with_capacity(total);
    for entry in entries {
        out.push(entry.price);
        out.push(entry.raw_utility);
        out.push(entry.demands.len() as f64);
        for d in &entry.demands {
            out.push(d.source_idx as f64);
            out.push(d.applicable_units);
            out.push(d.willing_units);
            out.push(d.delay_hours);
            out.push(d.net_demand);
            out.push(d.discount);
        }
    }
    out
}

fn unpack_entries(packed: &[f64]) -> Result<Vec<AskGridEntry>> {
    let mut entries = Vec::new();
    let mut at = 0usize;
    while at < packed.len() {
        if at + 3 > packed.len() {
            return Err(Error::from_reason("invalid packed ask grid header"));
        }
        let price = packed[at];
        let raw_utility = packed[at + 1];
        let count_f = packed[at + 2];
        if !count_f.is_finite() || count_f < 0.0 || count_f.fract() != 0.0 {
            return Err(Error::from_reason("invalid packed ask grid demand count"));
        }
        at += 3;
        let max_demands = (packed.len() - at) / 6;
        if count_f > max_demands as f64 {
            return Err(Error::from_reason("truncated packed ask grid entries"));
        }
        let count = count_f as usize;
        let mut demands = Vec::with_capacity(count);
        for _ in 0..count {
            demands.push(PreparedDemand {
                source_idx: packed[at] as u32,
                applicable_units: packed[at + 1],
                willing_units: packed[at + 2],
                delay_hours: packed[at + 3],
                net_demand: packed[at + 4],
                discount: packed[at + 5],
            });
            at += 6;
        }
        entries.push(AskGridEntry {
            price,
            raw_utility,
            demands,
        });
    }
    Ok(entries)
}

fn map_ask_choice(c: AskChoice) -> JsAskChoice {
    JsAskChoice {
        price: c.price,
        value: c.value,
        money: c.money,
        sold: c.sold,
        residual: c.residual,
        npc: c.npc,
        npc_value: c.npc_value,
        known: c.known,
        source_idx: c.source_idx,
        applicable_units: c.applicable_units,
        willing_units: c.willing_units,
        delay_hours: c.delay_hours,
    }
}

#[napi]
pub fn bot_price_wait_rate(hour_adena: f64, money_price: f64, gap_horizon_hours: f64) -> f64 {
    wait_rate(hour_adena, money_price, gap_horizon_hours)
}

#[napi]
pub fn bot_price_trader_of(
    hour_adena: f64,
    money_price: f64,
    gap_horizon_hours: f64,
    commitment: f64,
    assertiveness: f64,
    caution: f64,
    understanding: f64,
) -> JsTrader {
    let t = trader_of(
        hour_adena,
        money_price,
        gap_horizon_hours,
        commitment,
        assertiveness,
        caution,
        understanding,
    );
    JsTrader {
        wait: t.wait,
        assertiveness: t.assertiveness,
        caution: t.caution,
        understanding: t.understanding,
    }
}

#[napi]
pub fn bot_price_phi(z: f64) -> f64 {
    phi(z)
}

#[napi]
pub fn bot_price_sale_utility(price: f64, reference: f64, caution: f64) -> f64 {
    sale_utility(price, reference, caution)
}

#[napi]
pub fn bot_price_purchase_cost(price: f64, reference: f64, caution: f64) -> f64 {
    purchase_cost(price, reference, caution)
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_price_sale_outcome(
    units: f64,
    applicable_units: f64,
    willing_units: f64,
    cheaper_units: f64,
    price: f64,
    residual_unit_value: f64,
    delay_hours: f64,
    discount_rate: f64,
) -> JsSaleOutcome {
    let out = sale_outcome(
        units,
        applicable_units,
        willing_units,
        cheaper_units,
        price,
        residual_unit_value,
        delay_hours,
        discount_rate,
    );
    JsSaleOutcome {
        known: out.known,
        sold: out.sold,
        residual: out.residual,
        receipts: out.receipts,
        residual_value: out.residual_value,
    }
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_price_willing_units_at(
    mu: f64,
    width: f64,
    assertiveness: f64,
    price: f64,
    applicable_units: f64,
    landed: f64,
    npc_landed: f64,
    quoted_bid: bool,
) -> f64 {
    willing_units_at(
        mu,
        width,
        assertiveness,
        price,
        applicable_units,
        landed,
        npc_landed,
        quoted_bid,
    )
}

#[napi]
pub fn bot_price_cheaper_asks(
    asks_flat: Float64Array,
    owner_id: f64,
    price: f64,
    enchant: f64,
) -> Result<JsCheaperAsks> {
    let rows = parse_asks(&asks_flat)?;
    let (cheaper_units, tail) = cheaper_asks(&rows, owner_id, price, enchant);
    Ok(JsCheaperAsks { cheaper_units, tail })
}

#[napi]
pub fn bot_price_exit_competition(
    asks_flat: Float64Array,
    owner_id: f64,
    price: f64,
    enchant: f64,
    count: f64,
) -> Result<JsExitCompetition> {
    let rows = parse_asks(&asks_flat)?;
    let (cheaper_units, limit) = exit_competition(&rows, owner_id, price, enchant, count);
    Ok(JsExitCompetition {
        cheaper_units,
        limit,
    })
}

#[napi]
pub fn bot_price_ask_grid_prices(mu: f64, width: f64, buyback: f64) -> Float64Array {
    Float64Array::new(ask_grid_prices(mu, width, buyback))
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_price_prepare_ask_grid(
    mu: f64,
    width: f64,
    buyback: f64,
    keep_value_in: f64,
    own_trip: f64,
    npc_landed: f64,
    market_known: bool,
    applicable_units: f64,
    delay_hours: f64,
    truncated: bool,
    has_demand_meta: bool,
    trader_wait: f64,
    trader_assertiveness: f64,
    trader_caution: f64,
    rivals_flat: Float64Array,
    demands_flat: Float64Array,
    price_count: u32,
) -> Result<JsPreparedAskGrid> {
    let rivals = parse_rivals(&rivals_flat)?;
    let (per_price_vecs, shared) = parse_demands(&demands_flat, price_count as usize)?;
    let per_price_refs: Vec<&[DemandSpec]> =
        per_price_vecs.iter().map(|v| v.as_slice()).collect();
    let grid = prepare_ask_grid(
        mu,
        width,
        buyback,
        keep_value_in,
        own_trip,
        npc_landed,
        market_known,
        applicable_units,
        delay_hours,
        truncated,
        has_demand_meta,
        trader_wait,
        trader_assertiveness,
        trader_caution,
        &rivals,
        &per_price_refs,
        &shared,
    );
    let packed = Float64Array::new(pack_entries(&grid.entries));
    Ok(JsPreparedAskGrid {
        width: grid.width,
        reference: grid.reference,
        npc_value: grid.npc_value,
        keep: grid.keep,
        keep_value: grid.keep_value,
        known: grid.known,
        has_demand_meta: grid.has_demand_meta,
        packed,
    })
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_price_choose_ask(
    mu: f64,
    width: f64,
    buyback: f64,
    keep_value_in: f64,
    own_trip: f64,
    npc_landed: f64,
    market_known: bool,
    applicable_units: f64,
    delay_hours: f64,
    truncated: bool,
    has_demand_meta: bool,
    trader_wait: f64,
    trader_assertiveness: f64,
    trader_caution: f64,
    units: f64,
    current: f64,
    rivals_flat: Float64Array,
    demands_flat: Float64Array,
    price_count: u32,
    standing_demands_flat: Option<Float64Array>,
    packed_grid_opt: Option<Float64Array>,
    grid_meta_opt: Option<Float64Array>,
    roll_fn: JsFunction,
    standing_fn: Option<JsFunction>,
) -> Result<JsAskChoice> {
    let rivals = parse_rivals(&rivals_flat)?;
    let standing_specs_opt = match standing_demands_flat {
        Some(flat) => Some(parse_demands(&flat, 0)?.1),
        None => None,
    };

    let grid = match (packed_grid_opt, grid_meta_opt) {
        (Some(packed), Some(meta)) => {
            if meta.len() < 7 {
                return Err(Error::from_reason("grid_meta_opt length must be >= 7"));
            }
            PreparedAskGrid {
                width: meta[0],
                reference: meta[1],
                npc_value: meta[2],
                keep: meta[3],
                keep_value: meta[4],
                known: meta[5] != 0.0,
                has_demand_meta: meta[6] != 0.0,
                entries: unpack_entries(&packed)?,
            }
        }
        _ => {
            let (per_price_vecs, shared) = parse_demands(&demands_flat, price_count as usize)?;
            let per_price_refs: Vec<&[DemandSpec]> =
                per_price_vecs.iter().map(|v| v.as_slice()).collect();
            prepare_ask_grid(
                mu,
                width,
                buyback,
                keep_value_in,
                own_trip,
                npc_landed,
                market_known,
                applicable_units,
                delay_hours,
                truncated,
                has_demand_meta,
                trader_wait,
                trader_assertiveness,
                trader_caution,
                &rivals,
                &per_price_refs,
                &shared,
            )
        }
    };

    let plan = choose_ask_plan(
        &grid,
        units,
        buyback,
        current,
        standing_specs_opt.as_deref(),
        &rivals,
        own_trip,
        npc_landed,
        mu,
        trader_wait,
        trader_assertiveness,
        trader_caution,
    );

    let choice = match plan {
        AskPlan::Done(c) => c,
        AskPlan::NeedStanding {
            candidates,
            best_value,
            keep_value,
        } => {
            if let Some(sfn) = standing_fn {
                let raw = sfn.call_without_args(None)?;
                let flat: Float64Array = Float64Array::from_unknown(raw)?;
                let (_, lazy_specs) = parse_demands(&flat, 0)?;
                if let Some(s) = evaluate_standing_ask(
                    &grid,
                    units,
                    current,
                    &lazy_specs,
                    &rivals,
                    own_trip,
                    npc_landed,
                    mu,
                    trader_wait,
                    trader_assertiveness,
                    trader_caution,
                    best_value,
                ) {
                    return Ok(map_ask_choice(s));
                }
            }
            let roll = call_roll(&roll_fn)?;
            finish_ask_roll(candidates, keep_value, roll)
                .ok_or_else(|| Error::from_reason("empty ask candidates"))?
        }
        AskPlan::Roll {
            candidates,
            keep_value,
        } => {
            let roll = call_roll(&roll_fn)?;
            finish_ask_roll(candidates, keep_value, roll)
                .ok_or_else(|| Error::from_reason("empty ask candidates"))?
        }
    };
    Ok(map_ask_choice(choice))
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_price_choose_bid(
    mu: f64,
    width: f64,
    assertiveness: f64,
    caution: f64,
    wait: f64,
    worth: f64,
    cap: f64,
    finite_purchase_cap: bool,
    units: f64,
    lot: f64,
    buyers_per_hour: f64,
    current: f64,
    roll_fn: JsFunction,
) -> Result<Option<JsBidChoice>> {
    match choose_bid_plan(
        mu,
        width,
        assertiveness,
        caution,
        wait,
        worth,
        cap,
        finite_purchase_cap,
        units,
        lot,
        buyers_per_hour,
        current,
    ) {
        BidPlan::None => Ok(None),
        BidPlan::Done(c) => Ok(Some(JsBidChoice {
            price: c.price,
            value: c.value,
        })),
        BidPlan::Roll(cands) => {
            let roll = call_roll(&roll_fn)?;
            Ok(finish_bid_roll(&cands, roll).map(|c| JsBidChoice {
                price: c.price,
                value: c.value,
            }))
        }
    }
}

#[napi]
pub fn bot_price_choose_by_value(
    values: Float64Array,
    min_weight: f64,
    roll_fn: JsFunction,
) -> Result<Option<u32>> {
    if !has_finite_value(&values) {
        return Ok(None);
    }
    let roll = call_roll(&roll_fn)?;
    Ok(choose_by_value_index(&values, min_weight, roll).map(|i| i as u32))
}

#[napi]
pub fn bot_price_choose_by_weight(
    values: Float64Array,
    min_weight: f64,
    roll_fn: JsFunction,
) -> Result<Option<u32>> {
    if !has_finite_value(&values) {
        return Ok(None);
    }
    let roll = call_roll(&roll_fn)?;
    Ok(choose_by_weight_index(&values, min_weight, roll).map(|i| i as u32))
}

#[napi]
pub fn bot_price_choose_slots(weights: Float64Array, slots: f64, seed: String) -> Uint32Array {
    Uint32Array::new(choose_slots(&weights, slots, &seed))
}
