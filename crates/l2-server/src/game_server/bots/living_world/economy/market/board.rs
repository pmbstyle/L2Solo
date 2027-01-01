//! One bounded view for this group of owners. Only items under review
//! enter the book. Cold and visible stores share the same custody rows.
use super::pricing::{History, Market};
use super::*;
use l2_bot_economy_core::market_counters::TradeDemandEngine;
use l2_bot_policy_core::price_decision::Rival;
use l2_trade_core::buy_interest::{BuyInterestIndex, BuyInterestLine, quantities};
use std::collections::BTreeMap;

const MAX_INSPECTED: usize = 20;
const RIVALS_SEEN: usize = 20;

#[derive(Default)]
pub(in crate::game_server::bots::living_world::economy) struct Vendors(
    HashMap<u32, Vec<(&'static str, Offer)>>,
);
impl Vendors {
    pub(in crate::game_server::bots::living_world::economy) fn add(
        &mut self,
        town: &'static str,
        q: Offer,
    ) {
        let rows = self.0.entry(q.id).or_default();
        if let Some((_, v)) = rows.iter_mut().find(|(name, _)| *name == town) {
            if (q.price, q.npc, q.at) < (v.price, v.npc, v.at) {
                *v = q;
            }
        } else {
            rows.push((town, q));
        }
    }
}

pub(super) fn store(b: &BotState) -> Option<&AfkBotShop> {
    if b.dead || b.activity != "merchant" || l2_world_data::restart::closes_towns(b.karma) {
        return None;
    }
    b.afk_shop.as_ref().filter(|s| {
        s.city.is_none()
            && !s.package_sale
            && matches!(s.store_type, 1 | 3)
            && s.shop_id > 0
            && s.revision > 0
            && !s.lines.is_empty()
    })
}

#[derive(Clone, Copy)]
struct OfferRow<'a> {
    owner: i64,
    town: &'a str,
    at: Point,
    line: &'a AfkTradeLineRow,
}

#[derive(Default)]
struct Sides<'a> {
    asks: Vec<OfferRow<'a>>,
    bids: Vec<OfferRow<'a>>,
}
#[derive(Default)]
pub(super) struct Board<'a> {
    rows: HashMap<u32, Sides<'a>>,
    interest: BuyInterestIndex,
}

impl<'a> Board<'a> {
    pub(super) fn collect(bots: &'a [BotState], items: &HashSet<u32>) -> Self {
        let mut out = Self::default();
        for b in bots {
            let Some(shop) = store(b) else { continue };
            for l in &shop.lines {
                if l.count <= 0 || l.price <= 0 || !items.contains(&l.self_id) {
                    continue;
                }
                let record = OfferRow {
                    owner: b.id,
                    town: &b.town,
                    at: (b.loc_x, b.loc_y, b.loc_z),
                    line: l,
                };
                let side = out.rows.entry(l.self_id).or_default();
                if shop.store_type == 1 {
                    side.asks.push(record);
                } else {
                    side.bids.push(record);
                    if l.enchant == 0 {
                        out.interest.change(
                            &BuyInterestLine {
                                record_id: shop.shop_id,
                                line_id: l.id,
                                revision: Some(shop.revision as i64),
                                owner_id: b.id,
                                self_id: l.self_id as i32,
                                enchant: 0,
                                town: b.town.clone(),
                                store_type: 3,
                                count: l.count,
                                price: l.price as f64,
                                custody_policy: 0,
                            },
                            1,
                        );
                    }
                }
            }
        }
        for side in out.rows.values_mut() {
            side.asks
                .sort_unstable_by_key(|r| (r.line.price, r.line.shop_id, r.line.id));
            side.bids
                .sort_unstable_by_key(|r| (-r.line.price, r.line.shop_id, r.line.id));
        }
        out
    }

    pub(super) fn best(&self, item: u32, owner: i64, side: u8, enchant: i32) -> i64 {
        let Some(s) = self.rows.get(&item) else {
            return 0;
        };
        let lines = if side == 3 { &s.bids } else { &s.asks };
        lines
            .iter()
            .find(|r| r.owner != owner && r.line.enchant == enchant)
            .map_or(0, |r| r.line.price)
    }

    pub(super) fn evaluate(&mut self, ctx: Context<'_>) -> (Market, f64) {
        let Context {
            b,
            line,
            side,
            lot,
            keep,
            buyback,
            hour,
            demand,
            vendors,
            now,
            own_units,
            joint,
        } = ctx;
        let id = line.self_id;
        let plain = line.enchant == 0;
        let money = b
            .adena
            .saturating_add(line.price.saturating_mul(line.count));
        let mut rivals = Vec::new();
        let mut stock = BTreeMap::<&str, Stock>::new();
        let mut npc_landed = f64::INFINITY;
        let mut truncated = false;
        let mut routes = HashMap::new();
        let mut trip = |town, at| {
            *routes
                .entry(town)
                .or_insert_with(|| Trip::quote(b, town, at, hour))
        };
        if let Some(s) = self.rows.get(&id) {
            truncated = s.asks.len() > RIVALS_SEEN * 2;
            for (index, r) in s.asks.iter().take(RIVALS_SEEN * 2).enumerate() {
                if r.owner == b.id || line.enchant != r.line.enchant {
                    continue;
                }
                let route = trip(r.town, r.at);
                if rivals.len() < RIVALS_SEEN {
                    rivals.push(Rival {
                        landed: r.line.price as f64 + route.cost,
                        units: r.line.count as f64,
                    });
                } else {
                    truncated = true;
                }
                if side == 3 && index < MAX_INSPECTED && route.known {
                    let g = stock.entry(r.town).or_default();
                    g.route = route;
                    g.lines.push((r.line.price, r.line.count));
                }
            }
        }
        if plain && let Some(locations) = vendors.0.get(&id) {
            for &(town, q) in locations {
                let route = trip(town, q.at);
                if !route.known {
                    continue;
                }
                npc_landed = npc_landed.min(q.price as f64 + route.cost);
                if side == 3 {
                    let g = stock.entry(town).or_default();
                    g.route = route;
                    g.npc = Some(q.price);
                }
            }
        }
        let cap = stock
            .values()
            .filter_map(|s| s.cap(line.count, money))
            .fold(f64::INFINITY, f64::min);
        let mut history = None;
        let mut interest = None;
        if plain && joint {
            history = demand
                .forecast(id, Some(&b.town), now as f64)
                .map(|q| History {
                    units: q.applicable_units as f64,
                    delay: q.delay_hours,
                    arrivals: q.arrivals_per_hour,
                });
            interest = self
                .interest
                .snapshot(id as i32, &b.town, b.id)
                .filter(|q| quantities(&q.points, &q.own, 1.).is_some());
        }
        (
            Market {
                history,
                interest,
                lot,
                units: own_units as f64,
                rivals,
                npc_landed,
                own_trip: 0.,
                buyback,
                keep: keep.max(buyback),
                truncated,
            },
            cap,
        )
    }
}

pub(super) struct Context<'a> {
    pub b: &'a BotState,
    pub line: &'a AfkTradeLineRow,
    pub side: u8,
    pub lot: f64,
    pub keep: f64,
    pub buyback: f64,
    pub hour: f64,
    pub demand: &'a TradeDemandEngine,
    pub vendors: &'a Vendors,
    pub now: i64,
    pub own_units: i64,
    pub joint: bool,
}

#[derive(Clone, Copy, Default)]
struct Trip {
    fee: i64,
    cost: f64,
    known: bool,
}
impl Trip {
    fn quote(b: &BotState, town: &str, at: Point, hour: f64) -> Self {
        if b.town == town {
            return Self {
                known: true,
                ..Self::default()
            };
        }
        let Some(r) = routes::Route::town(b, (b.loc_x, b.loc_y, b.loc_z), at, false) else {
            return Self::default();
        };
        Self {
            fee: r.fee(),
            cost: r.fee() as f64 + r.duration as f64 / 3_600_000. * hour,
            known: true,
        }
    }
}

#[derive(Default)]
struct Stock {
    route: Trip,
    lines: Vec<(i64, i64)>,
    npc: Option<i64>,
}
impl Stock {
    /// BidPurchaseAlternative requires a complete affordable lot in one
    /// town. A cheap last unit or an inaccessible seller cannot cap a bid.
    fn cap(&self, units: i64, money: i64) -> Option<f64> {
        let mut remaining = units;
        let mut cost = 0i64;
        for &(price, count) in &self.lines {
            if self.npc.is_some_and(|n| n <= price) {
                break;
            }
            let take = count.min(remaining);
            cost = cost.checked_add(price.checked_mul(take)?)?;
            remaining -= take;
            if remaining == 0 {
                break;
            }
        }
        if remaining > 0 {
            cost = cost.checked_add(remaining.checked_mul(self.npc?)?)?;
        }
        (cost.checked_add(self.route.fee)? <= money)
            .then(|| ((cost as f64 + self.route.cost) / units as f64).floor())
    }
}
