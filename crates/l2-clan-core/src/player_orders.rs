//! Player-managed clan orders (ClanOrderService.js). The executor supplies
//! current stock, members, prices and drop sources. These decisions are
//! independent of HTTP, the simulation clock and the storage engine.
pub const MAX_AMOUNT: i64 = 1_000_000;
pub const MAX_PRICE: i64 = (1_i64 << 53) - 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "lowercase")
)]
pub enum Strategy {
    #[default]
    Auto,
    Farm,
    Market,
    Craft,
}
impl Strategy {
    pub fn parse(s: &str) -> Result<Self, &'static str> {
        match s {
            "auto" => Ok(Self::Auto),
            "farm" => Ok(Self::Farm),
            "market" => Ok(Self::Market),
            "craft" => Ok(Self::Craft),
            _ => Err("invalid_clan_order_strategy"),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Farm => "farm",
            Self::Market => "market",
            Self::Craft => "craft",
        }
    }
    pub fn advertises(self) -> bool {
        matches!(self, Self::Auto | Self::Market)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "camelCase")
)]
pub struct Settings {
    pub item_id: u32,
    pub amount: i64,
    pub strategy: Strategy,
    pub max_unit_price: i64,
    pub budget: i64,
    /// Empty on creation means the entire roster, including future members.
    pub member_ids: Vec<i64>,
}

impl Settings {
    pub fn validate(
        &mut self,
        roster: &[i64],
        spent: i64,
        craftable: bool,
    ) -> Result<(), &'static str> {
        if matches!(self.item_id, 0 | 57) {
            return Err("invalid_clan_order_item");
        }
        if !(1..=MAX_AMOUNT).contains(&self.amount) {
            return Err("invalid_clan_order_amount");
        }
        if self.strategy == Strategy::Craft && !craftable {
            return Err("clan_craft_recipe_unavailable");
        }
        if !(1..=MAX_PRICE).contains(&self.max_unit_price)
            || !(0..=MAX_PRICE).contains(&self.budget)
        {
            return Err("invalid_clan_order_price");
        }
        if self.budget > 0 && self.budget < spent {
            return Err("clan_order_budget_below_spent");
        }
        self.member_ids.sort_unstable();
        self.member_ids.dedup();
        if self
            .member_ids
            .iter()
            .any(|id| *id <= 0 || !roster.contains(id))
        {
            return Err("invalid_clan_order_members");
        }
        Ok(())
    }

    pub fn assigned(&self, id: i64) -> bool {
        self.member_ids.is_empty() || self.member_ids.binary_search(&id).is_ok()
    }

    /// Budget zero means uncapped. Do not interpret an exhausted budget as zero configuration.
    pub fn payable(&self, spent: i64, funds: i64) -> i64 {
        let funds = funds.max(0);
        if self.budget > 0 {
            funds.min(self.budget.saturating_sub(spent).max(0))
        } else {
            funds
        }
    }
    pub fn purchase(&self, spent: i64, funds: i64, price: i64, stock: i64, missing: i64) -> i64 {
        if price <= 0 || price > self.max_unit_price {
            return 0;
        }
        (self.payable(spent, funds) / price)
            .min(stock)
            .min(missing)
            .max(0)
    }

    pub fn progress(&self, stock: i64, delivered: Option<i64>) -> Progress {
        let stock = stock.max(0);
        let credited = delivered.unwrap_or(stock).clamp(0, self.amount);
        let pending = if delivered.is_some() {
            stock.min(self.amount - credited)
        } else {
            0
        };
        Progress {
            credited,
            pending,
            missing: self.amount - credited - pending,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub credited: i64,
    pub pending: i64,
    pub missing: i64,
}
impl Progress {
    pub fn completed(self) -> bool {
        self.missing == 0 && self.pending == 0
    }
    pub fn choose(self, strategy: Strategy, beneficiary: bool, offer: bool, source: bool) -> Route {
        if self.completed() {
            return Route::Warehouse;
        }
        if !beneficiary {
            return Route::NoRecipient;
        }
        if self.missing == 0 {
            return Route::Delivery;
        }
        match strategy {
            Strategy::Craft => Route::Craft,
            Strategy::Market => Route::Market(offer),
            Strategy::Auto if offer => Route::Market(true),
            _ if source => Route::Farm,
            _ => Route::Unavailable,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Warehouse,
    NoRecipient,
    Delivery,
    Craft,
    Market(bool),
    Farm,
    Unavailable,
}
impl Route {
    pub fn kind(self) -> &'static str {
        match self {
            Self::Warehouse => "warehouse",
            Self::Market(_) => "market",
            Self::Farm => "farm",
            Self::Craft => "craft",
            _ => "prepare",
        }
    }
    pub fn reason(self) -> &'static str {
        match self {
            Self::Warehouse => "goal_completed",
            Self::NoRecipient => "no_equipment_beneficiary",
            Self::Delivery => "warehouse_delivery_pending",
            Self::Craft => "clan_craft_planning",
            Self::Market(true) => "market_offer_available",
            Self::Market(false) => "market_demand_open",
            Self::Farm => "farm_source_selected",
            Self::Unavailable => "item_source_unavailable",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn order() -> Settings {
        Settings {
            item_id: 439,
            amount: 3,
            strategy: Strategy::Auto,
            max_unit_price: 50,
            budget: 120,
            member_ids: vec![6, 4, 6],
        }
    }
    #[test]
    fn roster_matches_js_and_does_not_silently_expand() {
        let mut q = order();
        assert_eq!(q.validate(&[4], 0, true), Err("invalid_clan_order_members"));
        q.validate(&[4, 6, 8], 0, true).unwrap();
        assert_eq!(q.member_ids, vec![4, 6]);
        assert!(!q.assigned(8));
        assert!(q.assigned(4));
        q.member_ids.clear();
        assert!(q.assigned(8));
        q.strategy = Strategy::Craft;
        assert_eq!(
            q.validate(&[8], 0, false),
            Err("clan_craft_recipe_unavailable")
        );
        q.item_id = 57;
        assert_eq!(q.validate(&[8], 0, true), Err("invalid_clan_order_item"));
    }
    #[test]
    fn item_price_budget_and_real_funds_all_bound_each_fill() {
        let mut q = order();
        assert_eq!(q.purchase(20, 90, 50, 20, 5), 1);
        assert_eq!(q.purchase(20, 500, 50, 20, 5), 2);
        assert_eq!(q.purchase(120, 500, 1, 20, 5), 0);
        assert_eq!(q.purchase(0, 500, 51, 20, 5), 0);
        assert_eq!(
            q.validate(&[4, 6], 121, true),
            Err("clan_order_budget_below_spent")
        );
        q.budget = 0;
        assert_eq!(q.purchase(200, 500, 50, 20, 5), 5);
        assert_eq!(q.purchase(0, i64::MAX, 1, 2, i64::MAX), 2);
    }
    #[test]
    fn gear_needs_actual_deliveries_and_never_buys_the_same_copy_twice() {
        let mut q = order();
        let waiting = q.progress(2, Some(1));
        assert_eq!(
            waiting,
            Progress {
                credited: 1,
                pending: 2,
                missing: 0
            }
        );
        assert!(!waiting.completed());
        assert_eq!(
            waiting.choose(q.strategy, true, true, true),
            Route::Delivery
        );
        assert_eq!(
            waiting.choose(q.strategy, false, true, true),
            Route::NoRecipient
        );
        assert!(q.progress(3, None).completed());
        assert!(!q.progress(2, None).completed());
        q.amount = 1;
        assert_eq!(
            q.progress(0, Some(1))
                .choose(q.strategy, false, false, false),
            Route::Warehouse
        );
    }
    #[test]
    fn explicit_method_overrides_an_available_offer_or_alternate_drop() {
        let p = order().progress(0, None);
        assert_eq!(
            p.choose(Strategy::Auto, true, true, true),
            Route::Market(true)
        );
        assert_eq!(p.choose(Strategy::Auto, true, false, true), Route::Farm);
        assert_eq!(
            p.choose(Strategy::Market, true, false, true),
            Route::Market(false)
        );
        assert_eq!(
            p.choose(Strategy::Farm, true, true, false),
            Route::Unavailable
        );
        assert_eq!(p.choose(Strategy::Craft, true, true, true), Route::Craft);
    }
}
