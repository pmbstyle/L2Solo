//! Attribute the supplier pass without starting a timer for each idle
//! character. Scope guards include early exits on stale or busy orders.
use super::BotWork;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Stage {
    time: Duration,
    longest: Duration,
    count: u64,
}
pub(super) struct Measure<'a>(&'a mut Stage, Instant);
impl Stage {
    pub(super) fn begin(&mut self) -> Measure<'_> {
        self.count += 1;
        Measure(self, Instant::now())
    }
    fn us(&self) -> u64 {
        self.time.as_micros() as u64
    }
}
impl Drop for Measure<'_> {
    fn drop(&mut self) {
        let elapsed = self.1.elapsed();
        self.0.time += elapsed;
        self.0.longest = self.0.longest.max(elapsed);
    }
}

#[derive(Default)]
pub(super) struct Pass {
    pub reserve: Stage,
    field: Stage,
    npc: Stage,
    counter: Stage,
    delivery: Stage,
    commission: Stage,
    vault: Stage,
    meeting: Stage,
    hall: Stage,
    siege: Stage,
    special: Stage,
    pub review: Stage,
    pub valuation: Stage,
}
impl Pass {
    // Time the destination that owned this leg on entry, including failures
    // and early returns. The next leg may use a different kind of seller.
    pub(super) fn trip(&mut self, trip: &super::Errand) -> Measure<'_> {
        use super::Seller::*;
        match trip.seller {
            None => self.field.begin(),
            Some(Npc(_) | Provision { .. } | Bridge { .. } | ClanSupply { .. }) => self.npc.begin(),
            Some(Workshop(_)) => self.counter.begin(),
            Some(Delivery { .. }) => self.delivery.begin(),
            Some(Commission { .. } | Assignment { .. }) => self.commission.begin(),
            Some(Vault { .. }) => self.vault.begin(),
            Some(Meet { .. } | Restock { .. }) => self.meeting.begin(),
            Some(Hall { .. } | Guide { .. }) => self.hall.begin(),
            Some(Siege { .. }) => self.siege.begin(),
            Some(Symbol { .. } | Luxury { .. } | Soul { .. } | Mammon { .. } | Visit { .. }) => {
                self.special.begin()
            }
        }
    }

    pub(super) fn record(&self, work: &mut BotWork, started: Instant) {
        let total = started.elapsed().as_micros() as u64;
        let peaks = &mut work.peak_us;
        let (reserve, review) = (self.reserve.us(), self.review.us());
        let stages = [
            &self.field,
            &self.npc,
            &self.counter,
            &self.delivery,
            &self.commission,
            &self.vault,
            &self.meeting,
            &self.hall,
            &self.siege,
            &self.special,
        ];
        let trip = stages.iter().map(|s| s.time).sum::<Duration>().as_micros() as u64;
        let count = stages.iter().map(|s| s.count).sum::<u64>();
        let leg = stages
            .iter()
            .map(|s| s.longest)
            .max()
            .unwrap_or_default()
            .as_micros() as u64;
        peaks.supply_longest_leg = peaks.supply_longest_leg.max(leg);
        peaks.supply_route_field = peaks.supply_route_field.max(self.field.us());
        peaks.supply_route_npc = peaks.supply_route_npc.max(self.npc.us());
        peaks.supply_route_counter = peaks.supply_route_counter.max(self.counter.us());
        peaks.supply_route_delivery = peaks.supply_route_delivery.max(self.delivery.us());
        peaks.supply_route_commission = peaks.supply_route_commission.max(self.commission.us());
        peaks.supply_route_warehouse = peaks.supply_route_warehouse.max(self.vault.us());
        peaks.supply_route_meeting = peaks.supply_route_meeting.max(self.meeting.us());
        peaks.supply_route_hall = peaks.supply_route_hall.max(self.hall.us());
        peaks.supply_route_siege = peaks.supply_route_siege.max(self.siege.us());
        peaks.supply_route_special = peaks.supply_route_special.max(self.special.us());
        peaks.supply_holds = peaks.supply_holds.max(reserve);
        peaks.supply_routes = peaks.supply_routes.max(trip);
        peaks.supply_scan = peaks
            .supply_scan
            .max(total.saturating_sub(reserve + trip + review));
        peaks.supply_reviews = peaks.supply_reviews.max(review);
        // Valuation is nested in the reviews.
        peaks.supply_valuation = peaks.supply_valuation.max(self.valuation.us());
        work.supply_visits += count;
        work.supply_decisions += self.review.count;
        work.supply_valuations += self.valuation.count;
        work.supply_hold_us += reserve;
        work.supply_route_us += trip;
        work.supply_review_us += review;
        work.supply_valuation_us += self.valuation.us();
        work.supply_scan_us += total.saturating_sub(reserve + trip + review);
    }
}
