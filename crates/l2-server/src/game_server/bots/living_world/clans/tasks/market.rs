use super::*;

impl LivingWorld {
    /// The executor uses the same ranked buyers as the plan. A visible
    /// listing only counts if the buyer has a payable unit in this town.
    pub(super) fn order_buyer(
        &self,
        o: &Order,
        members: &[i64],
        missing: i64,
    ) -> Option<(usize, economy::Listing)> {
        let q = &o.settings;
        if missing < 1 || !q.strategy.advertises() {
            return None;
        }
        members
            .iter()
            .filter_map(|id| {
                let index = *self.by_id.get(id)?;
                let b = &self.bots[index];
                if !adventurer(b) || is_seated_bot(b) || !self.order_traveler(index, o) {
                    return None;
                }
                Some((index, self.quote_for_order(o, b, missing)?))
            })
            .max_by_key(|&(i, _)| (self.bots[i].adena, std::cmp::Reverse(self.bots[i].id)))
    }
}
