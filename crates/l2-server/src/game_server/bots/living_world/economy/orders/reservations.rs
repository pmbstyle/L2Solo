//! A customer walking to collect a finite lot removes it from the next
//! public quote. These are invitations to collect, never inventory debits.
//! Keep the small list with the itinerary, rebuild totals during the existing
//! trip census, and forget canceled or expired legs without a database sweep.
use super::*;

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(in crate::game_server::bots::living_world::economy) struct Claim {
    pub item: u32,
    pub owner: i64,
    pub units: i64,
}

#[derive(Default)]
pub(in crate::game_server::bots::living_world::economy) struct Holds {
    by_owner: HashMap<(u32, i64), i64>,
    totals: HashMap<u32, i64>,
}

impl Holds {
    pub fn clear(&mut self) {
        self.by_owner.clear();
        self.totals.clear();
    }
    pub fn update(&mut self, c: Claim, add: bool) {
        if c.units <= 0 || c.units > i64::from(i32::MAX) || c.owner <= 0 {
            return;
        }
        let current = self.by_owner.entry((c.item, c.owner)).or_default();
        let delta = if add { c.units } else { -c.units.min(*current) };
        *current += delta;
        *self.totals.entry(c.item).or_default() += delta;
    }
    pub fn held(&self, id: u32, owner: i64) -> i64 {
        self.by_owner.get(&(id, owner)).copied().unwrap_or(0)
    }
    pub fn total(&self, id: u32) -> i64 {
        self.totals.get(&id).copied().unwrap_or(0)
    }
}

impl Suppliers {
    pub(in crate::game_server::bots::living_world::economy) fn reserve_order(
        &self,
        b: &BotState,
        basket: &Basket,
    ) -> Option<Vec<Claim>> {
        let mut claims = Vec::new();
        for (&id, &count) in &basket.withdraw {
            self.materials.claim_personal(b, id, count, &mut claims)?;
        }
        for (&id, &count) in &basket.buy {
            if (1460..=1462).contains(&id) {
                self.orders.crystals.claim(b.id, id, count, &mut claims)?;
            } else {
                self.materials.claim(b.id, id, count, &mut claims)?;
            }
        }
        Some(claims)
    }

    pub(in crate::game_server::bots::living_world::economy) fn update_holds(
        &mut self,
        claims: &[Claim],
        add: bool,
    ) {
        for &c in claims {
            if (1460..=1462).contains(&c.item) {
                self.orders.crystals.holds.update(c, add);
            } else {
                self.materials.holds.update(c, add);
            }
        }
    }
}
