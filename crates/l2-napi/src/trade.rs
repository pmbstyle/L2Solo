//! Thin, worker-safe Node-API bridge exposing `crates/l2-trade-core` to Node.js.
//! Zero global mutable state, `#![forbid(unsafe_code)]`, strict boundary validation.

use l2_trade_core::board_index::{
    BoardIndex, BoardLine, BoardLineInput, BoardRecordInput,
};
use l2_trade_core::board_rules::{is_bot_account, is_kind, store_type_for};
use l2_trade_core::buy_interest::{
    quantities, BuyInterestIndex, BuyInterestLine, CurvePoint, DemandSnapshot,
};
use l2_trade_core::meeting_anchor::{compatible, compatible_two, same_point, Anchor};
use napi::bindgen_prelude::*;
use napi_derive::napi;

fn to_i64_checked(v: f64, name: &str) -> Result<i64> {
    if !v.is_finite() || v.fract() != 0.0 || v.abs() > 9_007_199_254_740_991.0 {
        return Err(Error::from_reason(format!("{name} must be a safe integer")));
    }
    Ok(v as i64)
}

fn to_u64_checked(v: f64, name: &str) -> Result<u64> {
    if !v.is_finite() || v < 0.0 || v.fract() != 0.0 || v > 9_007_199_254_740_991.0 {
        return Err(Error::from_reason(format!(
            "{name} must be a non-negative safe integer"
        )));
    }
    Ok(v as u64)
}

#[napi(object)]
pub struct TradeAnchorJs {
    pub unknown: bool,
    pub town: Option<String>,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

impl From<TradeAnchorJs> for Anchor {
    fn from(a: TradeAnchorJs) -> Self {
        Self {
            unknown: a.unknown,
            town: a.town,
            loc_x: a.loc_x,
            loc_y: a.loc_y,
            loc_z: a.loc_z,
        }
    }
}

#[napi]
pub fn trade_meeting_anchor_same_point(a: TradeAnchorJs, b: TradeAnchorJs) -> bool {
    same_point(&a.into(), &b.into())
}

#[napi]
pub fn trade_meeting_anchor_compatible(
    town: Option<String>,
    anchors: Vec<Option<TradeAnchorJs>>,
) -> bool {
    let converted: Vec<Option<Anchor>> = anchors.into_iter().map(|a| a.map(Into::into)).collect();
    compatible(town.as_deref(), &converted)
}

#[napi]
pub fn trade_meeting_anchor_compatible_two(
    town: Option<String>,
    a: Option<TradeAnchorJs>,
    b: Option<TradeAnchorJs>,
) -> bool {
    let anchor_a = a.map(Anchor::from);
    let anchor_b = b.map(Anchor::from);
    compatible_two(town.as_deref(), anchor_a.as_ref(), anchor_b.as_ref())
}

#[napi]
pub fn trade_board_rules_is_kind(kind: String) -> bool {
    is_kind(&kind)
}

#[napi]
pub fn trade_board_rules_store_type_for(kind: String, store_type: i32) -> i32 {
    store_type_for(&kind, store_type)
}

#[napi]
pub fn trade_board_rules_is_bot_account(account: Option<String>) -> bool {
    is_bot_account(account.as_deref())
}

#[napi(object)]
pub struct BuyInterestLineJs {
    pub record_id: f64,
    pub line_id: f64,
    pub revision: Option<f64>,
    pub owner_id: f64,
    pub self_id: i32,
    pub enchant: i32,
    pub town: String,
    pub store_type: i32,
    pub count: f64,
    pub price: f64,
    pub custody_policy: i32,
}

#[napi(object)]
#[derive(Clone)]
pub struct CurvePointJs {
    pub price: f64,
    pub backed: f64,
    pub conditional: f64,
    pub buyers: f64,
}

impl From<CurvePoint> for CurvePointJs {
    fn from(p: CurvePoint) -> Self {
        Self {
            price: p.price,
            backed: p.backed as f64,
            conditional: p.conditional as f64,
            buyers: p.buyers as f64,
        }
    }
}

impl TryFrom<CurvePointJs> for CurvePoint {
    type Error = Error;
    fn try_from(p: CurvePointJs) -> Result<Self> {
        Ok(Self {
            price: p.price,
            backed: to_i64_checked(p.backed, "backed")?,
            conditional: to_i64_checked(p.conditional, "conditional")?,
            buyers: to_i64_checked(p.buyers, "buyers")?,
        })
    }
}

#[napi(object)]
pub struct DemandSnapshotJs {
    pub points: Vec<CurvePointJs>,
    pub own: Vec<CurvePointJs>,
    pub revision: f64,
}

impl From<DemandSnapshot> for DemandSnapshotJs {
    fn from(s: DemandSnapshot) -> Self {
        Self {
            points: s.points.into_iter().map(Into::into).collect(),
            own: s.own.into_iter().map(Into::into).collect(),
            revision: s.revision as f64,
        }
    }
}

#[napi(object)]
pub struct QuantitiesJs {
    pub applicable_units: f64,
    pub backed_units: f64,
    pub conditional_units: f64,
    pub buyers: f64,
}

#[napi]
pub fn trade_buy_interest_quantities(
    points: Vec<CurvePointJs>,
    own: Vec<CurvePointJs>,
    price: f64,
) -> Result<Option<QuantitiesJs>> {
    let pts: Vec<CurvePoint> = points
        .into_iter()
        .map(TryInto::try_into)
        .collect::<Result<_>>()?;
    let own_pts: Vec<CurvePoint> = own
        .into_iter()
        .map(TryInto::try_into)
        .collect::<Result<_>>()?;
    Ok(quantities(&pts, &own_pts, price).map(|q| QuantitiesJs {
        applicable_units: q.applicable_units as f64,
        backed_units: q.backed_units as f64,
        conditional_units: q.conditional_units as f64,
        buyers: q.buyers as f64,
    }))
}

#[napi]
pub struct NativeBuyInterestIndex {
    inner: BuyInterestIndex,
}

#[napi]
impl NativeBuyInterestIndex {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: BuyInterestIndex::new(),
        }
    }

    #[napi]
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    #[napi]
    pub fn change(&mut self, line: BuyInterestLineJs, step: i32) -> Result<()> {
        let converted = BuyInterestLine {
            record_id: to_i64_checked(line.record_id, "record_id")?,
            line_id: to_i64_checked(line.line_id, "line_id")?,
            revision: line
                .revision
                .map(|r| to_i64_checked(r, "revision"))
                .transpose()?,
            owner_id: to_i64_checked(line.owner_id, "owner_id")?,
            self_id: line.self_id,
            enchant: line.enchant,
            town: line.town,
            store_type: line.store_type,
            count: to_i64_checked(line.count, "count")?,
            price: line.price,
            custody_policy: line.custody_policy,
        };
        self.inner.change(&converted, step as i64);
        Ok(())
    }

    #[napi]
    pub fn towns(&self, self_id: i32) -> Vec<String> {
        self.inner.towns(self_id)
    }

    #[napi]
    pub fn item_count(&self) -> i32 {
        self.inner.item_count() as i32
    }

    #[napi]
    pub fn snapshot(
        &mut self,
        self_id: i32,
        town: String,
        exclude_owner: Option<f64>,
    ) -> Result<Option<DemandSnapshotJs>> {
        let excl = match exclude_owner {
            Some(v) => to_i64_checked(v, "exclude_owner")?,
            None => 0,
        };
        Ok(self.inner.snapshot(self_id, &town, excl).map(Into::into))
    }
}

impl Default for NativeBuyInterestIndex {
    fn default() -> Self {
        Self::new()
    }
}

#[napi(object)]
pub struct BoardLineInputJs {
    pub line_id: f64,
    pub self_id: i32,
    pub enchant: i32,
    pub count: f64,
    pub price: f64,
    pub pricing_json: Option<String>,
    pub fills: f64,
    pub group: Option<String>,
}

#[napi(object)]
pub struct BoardRecordInputJs {
    pub id: f64,
    pub kind: String,
    pub store_type: i32,
    pub owner_id: f64,
    pub town: Option<String>,
    pub bot_owned: bool,
    pub revision: Option<f64>,
    pub custody_policy: i32,
    pub lines: Vec<BoardLineInputJs>,
}

#[napi(object)]
pub struct BoardLineJs {
    pub record_id: f64,
    pub revision: Option<f64>,
    pub custody_policy: i32,
    pub line_id: f64,
    pub kind: String,
    pub store_type: i32,
    pub owner_id: f64,
    pub town: Option<String>,
    pub bot_owned: bool,
    pub self_id: i32,
    pub enchant: i32,
    pub count: f64,
    pub price: f64,
    pub pricing_json: Option<String>,
    pub fills: f64,
}

impl From<BoardLine> for BoardLineJs {
    fn from(l: BoardLine) -> Self {
        Self {
            record_id: l.record_id as f64,
            revision: l.revision.map(|r| r as f64),
            custody_policy: l.custody_policy,
            line_id: l.line_id as f64,
            kind: l.kind,
            store_type: l.store_type,
            owner_id: l.owner_id as f64,
            town: l.town,
            bot_owned: l.bot_owned,
            self_id: l.self_id,
            enchant: l.enchant,
            count: l.count as f64,
            price: l.price,
            pricing_json: l.pricing_json,
            fills: l.fills as f64,
        }
    }
}

#[napi(object)]
pub struct PutOutcomeJs {
    pub previous: Vec<BoardLineJs>,
    pub next: Vec<BoardLineJs>,
}

#[napi(object)]
pub struct BoardCursorJs {
    pub self_id: i32,
    pub n: i32,
}

#[napi(object)]
pub struct PageItemJs {
    pub line: BoardLineJs,
    pub self_id: i32,
    pub n: i32,
}

#[napi]
pub struct NativeBoardIndex {
    inner: BoardIndex,
}

#[napi]
impl NativeBoardIndex {
    #[napi(constructor)]
    pub fn new(serial: f64, has_group_fn: bool) -> Result<Self> {
        let s = to_u64_checked(serial, "serial")?;
        Ok(Self {
            inner: BoardIndex::new(s, has_group_fn),
        })
    }

    #[napi]
    pub fn clear(&mut self, next_serial: Option<f64>) -> Result<()> {
        let s = next_serial
            .map(|v| to_u64_checked(v, "next_serial"))
            .transpose()?;
        self.inner.clear(s);
        Ok(())
    }

    #[napi]
    pub fn put(&mut self, record: BoardRecordInputJs) -> Result<PutOutcomeJs> {
        let mut lines = Vec::with_capacity(record.lines.len());
        for l in record.lines {
            lines.push(BoardLineInput {
                line_id: to_i64_checked(l.line_id, "line_id")?,
                self_id: l.self_id,
                enchant: l.enchant,
                count: to_i64_checked(l.count, "count")?,
                price: l.price,
                pricing_json: l.pricing_json,
                fills: to_i64_checked(l.fills, "fills")?,
                group: l.group,
            });
        }
        let converted = BoardRecordInput {
            id: to_i64_checked(record.id, "id")?,
            kind: record.kind,
            store_type: record.store_type,
            owner_id: to_i64_checked(record.owner_id, "owner_id")?,
            town: record.town,
            bot_owned: record.bot_owned,
            revision: record
                .revision
                .map(|r| to_i64_checked(r, "revision"))
                .transpose()?,
            custody_policy: record.custody_policy,
            lines,
        };
        let (prev, next) = self
            .inner
            .put(converted)
            .map_err(|e| Error::from_reason(e.to_string()))?;
        Ok(PutOutcomeJs {
            previous: prev.into_iter().map(Into::into).collect(),
            next: next.into_iter().map(Into::into).collect(),
        })
    }

    #[napi]
    pub fn remove(
        &mut self,
        record_id: f64,
        replacing: Option<bool>,
    ) -> Result<Option<Vec<BoardLineJs>>> {
        let id = to_i64_checked(record_id, "record_id")?;
        let removed = self
            .inner
            .remove(id, replacing.unwrap_or(false))
            .map_err(|e| Error::from_reason(e.to_string()))?;
        Ok(removed.map(|v| v.into_iter().map(Into::into).collect()))
    }

    #[napi]
    pub fn item_revision(&self, self_id: i32) -> String {
        self.inner.item_revision(self_id)
    }

    #[napi]
    pub fn item_revision_parts(&self, self_id: i32) -> Vec<f64> {
        self.inner
            .item_revision_parts(self_id)
            .into_iter()
            .map(|v| v as f64)
            .collect()
    }

    #[napi]
    pub fn item_fingerprint(&self, self_id: i32) -> String {
        self.inner.item_fingerprint(self_id)
    }

    #[napi]
    pub fn item_ids_fingerprint(&self, store_type: i32) -> String {
        self.inner.item_ids_fingerprint(store_type)
    }

    #[napi]
    pub fn group_fingerprint(&self, scope: String) -> String {
        self.inner.group_fingerprint(&scope)
    }

    #[napi]
    pub fn list(&self, self_id: i32, store_type: i32, town: Option<String>) -> Vec<BoardLineJs> {
        self.inner
            .list(self_id, store_type, town.as_deref())
            .into_iter()
            .map(Into::into)
            .collect()
    }

    #[napi]
    pub fn town_lines(
        &self,
        self_id: i32,
        store_type: i32,
        town: Option<String>,
    ) -> Vec<BoardLineJs> {
        self.inner
            .town_lines(self_id, store_type, town.as_deref())
            .into_iter()
            .map(Into::into)
            .collect()
    }

    #[napi]
    pub fn line_lists(
        &self,
        self_id: i32,
        store_type: i32,
        town: Option<String>,
    ) -> Vec<Vec<BoardLineJs>> {
        let (left, right) = self.inner.line_lists(self_id, store_type, town.as_deref());
        vec![
            left.iter().cloned().map(Into::into).collect(),
            right.iter().cloned().map(Into::into).collect(),
        ]
    }

    #[napi]
    pub fn item_ids(
        &self,
        store_type: i32,
        town: Option<String>,
        start: Option<i32>,
        reverse: Option<bool>,
    ) -> Vec<i32> {
        self.inner.item_ids(
            store_type,
            town.as_deref(),
            start.unwrap_or(0),
            reverse.unwrap_or(false),
        )
    }

    #[napi]
    pub fn page_slice(
        &self,
        store_type: i32,
        town: Option<String>,
        self_id: Option<i32>,
        cursor_self_id: Option<i32>,
        cursor_n: Option<i32>,
        limit: Option<i32>,
    ) -> Vec<PageItemJs> {
        let cur_id = cursor_self_id.unwrap_or(0);
        let cur_n = cursor_n.unwrap_or(0).max(0) as usize;
        let lim = limit.unwrap_or(0).max(0) as usize;
        self.inner
            .page_slice(
                store_type,
                town.as_deref(),
                self_id.unwrap_or(0),
                cur_id,
                cur_n,
                lim,
            )
            .into_iter()
            .map(|p| PageItemJs {
                line: p.line.into(),
                self_id: p.self_id,
                n: p.n as i32,
            })
            .collect()
    }

    #[napi]
    pub fn previous_cursor(
        &self,
        store_type: i32,
        town: Option<String>,
        self_id: Option<i32>,
        cursor_self_id: i32,
        cursor_n: i32,
        count: i32,
    ) -> Option<BoardCursorJs> {
        self.inner
            .previous_cursor(
                store_type,
                town.as_deref(),
                self_id.unwrap_or(0),
                cursor_self_id,
                cursor_n.max(0) as usize,
                count.max(1) as usize,
            )
            .map(|(sid, n)| BoardCursorJs {
                self_id: sid,
                n: n as i32,
            })
    }

    #[napi]
    pub fn first_filtered(
        &self,
        self_id: i32,
        store_type: i32,
        town: Option<String>,
        exclude_owner: Option<f64>,
        enchant: Option<i32>,
    ) -> Result<Option<BoardLineJs>> {
        let excl = match exclude_owner {
            Some(v) => to_i64_checked(v, "exclude_owner")?,
            None => 0,
        };
        Ok(self
            .inner
            .first_filtered(self_id, store_type, town.as_deref(), excl, enchant)
            .map(Into::into))
    }

    #[napi]
    pub fn heads_filtered(
        &self,
        self_id: i32,
        store_type: i32,
        towns: Option<Vec<String>>,
        exclude_owner: Option<f64>,
        max_inspected: Option<i32>,
    ) -> Result<Vec<BoardLineJs>> {
        let excl = match exclude_owner {
            Some(v) => to_i64_checked(v, "exclude_owner")?,
            None => 0,
        };
        let max_insp = max_inspected.map(|m| m.max(0) as usize);
        Ok(self
            .inner
            .heads_filtered(self_id, store_type, towns.as_deref(), excl, max_insp)
            .into_iter()
            .map(Into::into)
            .collect())
    }

    #[napi]
    pub fn backed_bids(&self, self_id: i32) -> Vec<BoardLineJs> {
        self.inner
            .backed_bids(self_id)
            .into_iter()
            .map(Into::into)
            .collect()
    }

    #[napi]
    pub fn demand_snapshot(
        &mut self,
        self_id: i32,
        town: String,
        exclude_owner: Option<f64>,
    ) -> Result<Option<DemandSnapshotJs>> {
        let excl = match exclude_owner {
            Some(v) => to_i64_checked(v, "exclude_owner")?,
            None => 0,
        };
        Ok(self
            .inner
            .demand_snapshot(self_id, &town, excl)
            .map(Into::into))
    }

    #[napi]
    pub fn demand_towns(&self, self_id: i32) -> Vec<String> {
        self.inner.demand_towns(self_id)
    }

    #[napi]
    pub fn self_ids(&self, store_type: i32) -> Vec<i32> {
        self.inner.self_ids(store_type)
    }

    #[napi]
    pub fn towns(&self, self_id: i32, store_type: i32) -> Vec<Option<String>> {
        self.inner.towns(self_id, store_type)
    }

    #[napi]
    pub fn size(&self) -> i32 {
        self.inner.size() as i32
    }

    #[napi]
    pub fn owner_lines(&self, owner_id: f64) -> Result<Vec<BoardLineJs>> {
        let id = to_i64_checked(owner_id, "owner_id")?;
        Ok(self
            .inner
            .owner_lines(id)
            .into_iter()
            .map(Into::into)
            .collect())
    }

    #[napi]
    pub fn lines_in(&self, group: String) -> f64 {
        self.inner.lines_in(&group) as f64
    }

    #[napi]
    pub fn owners_for_counter(&self, counter: String) -> Vec<f64> {
        self.inner
            .owners_for_counter(&counter)
            .into_iter()
            .map(|id| id as f64)
            .collect()
    }

    #[napi]
    pub fn record_lines(&self, record_id: f64) -> Result<Option<Vec<BoardLineJs>>> {
        let id = to_i64_checked(record_id, "record_id")?;
        Ok(self
            .inner
            .record_lines(id)
            .map(|v| v.into_iter().map(Into::into).collect()))
    }

    #[napi]
    pub fn record_ids(&self) -> Vec<f64> {
        self.inner
            .record_ids()
            .into_iter()
            .map(|id| id as f64)
            .collect()
    }

    #[napi]
    pub fn has_owner(&self, owner_id: f64) -> Result<bool> {
        let id = to_i64_checked(owner_id, "owner_id")?;
        Ok(self.inner.has_owner(id))
    }

    #[napi]
    pub fn owner_record_ids(&self, owner_id: f64) -> Result<Option<Vec<f64>>> {
        let id = to_i64_checked(owner_id, "owner_id")?;
        Ok(self
            .inner
            .owner_record_ids(id)
            .map(|v| v.into_iter().map(|r| r as f64).collect()))
    }

    #[napi]
    pub fn owner_count(&self) -> i32 {
        self.inner.owner_count() as i32
    }

    #[napi]
    pub fn backed_buys_size(&self) -> i32 {
        self.inner.backed_buys_size() as i32
    }

    #[napi]
    pub fn buy_interest_item_count(&self) -> i32 {
        self.inner.buy_interest_item_count() as i32
    }

    #[napi]
    pub fn town_item_keys(&self, store_type: i32) -> Vec<Option<String>> {
        self.inner.town_item_keys(store_type)
    }

    #[napi]
    pub fn town_item_ids_exact(&self, store_type: i32, town: Option<String>) -> Vec<i32> {
        self.inner.town_item_ids_exact(store_type, town.as_deref())
    }
}
