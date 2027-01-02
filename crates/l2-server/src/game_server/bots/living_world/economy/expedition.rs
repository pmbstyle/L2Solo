//! Plan a finite shopping list against the stock seen by the entire party.
//! Claims are local to one projection. A competing buyer can still win a sale,
//! in which case the group must withdraw or re-plan before the pull.
use super::*;
use routes::{Route, SCROLL};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::game_server::bots::living_world) enum Shortage {
    Stock,
    Funds,
    Capacity,
    Travel,
}

#[derive(Default)]
pub(in crate::game_server::bots::living_world) struct SupplyClaims {
    claimed: HashMap<(i64, u32), i64>,
}

#[derive(Debug, Clone, Copy)]
struct Request {
    quote: Offer,
    target: i64,
}

#[derive(Debug, Clone, Copy, Default)]
pub(in crate::game_server::bots::living_world) struct Outfitting {
    orders: [Option<Request>; 2],
    cursor: usize,
    // Cold hunting windows are cleared every tick while seated. Rest has
    // its own clock so a fast world tick cannot starve the raid of mana.
    rested_to: i64,
    rally: Point,
}

impl SupplyClaims {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::game_server::bots::living_world) fn plan(
        &mut self,
        world: &LoadedWorldData,
        living: &LivingWorld,
        b: &BotState,
        hits: i64,
        allow_shopping: bool,
        arena: Point,
        deadline_ms: i64,
    ) -> Result<Outfitting, Shortage> {
        let p = b.profile.as_ref().ok_or(Shortage::Stock)?;
        let ammo = p.ammo;
        let cost = i64::from(ammo.soul);
        if cost <= 0 || hits <= 0 {
            return Err(Shortage::Stock);
        }
        let kind = ShotKind::Soulshot;
        let starter = kind
            .beginner_id()
            .filter(|id| shots::is_compatible(kind, *id, ammo.rank))
            .map_or(0, |id| b.spare(id as u32) / cost);
        let id = shots::shot_id_for(kind, ammo.rank) as u32;
        // Two partially filled stacks cannot be combined to charge one swing.
        let target = hits
            .saturating_sub(starter)
            .max(0)
            .checked_mul(cost)
            .ok_or(Shortage::Capacity)?;
        let mut plan = Outfitting::default();
        let (mut slots, mut load, limit, max) =
            b.inventory_limits(world).ok_or(Shortage::Capacity)?;
        let mut wallet = b.adena;
        let mut from = (b.loc_x, b.loc_y, b.loc_z);
        let mut left = deadline_ms;
        let mut scrolls = b.spare(SCROLL);
        let mut claim = None;
        let mut index = 0;
        for (item, target) in [(id, target), (ammo.arrow, hits)] {
            if item == 0 {
                continue;
            }
            let owned = b.spare(item);
            let count = target.saturating_sub(owned);
            if count <= 0 {
                continue;
            }
            if !allow_shopping {
                return Err(Shortage::Stock);
            }
            let q = if stock::is_graded_shot(item) {
                let choices = living.suppliers.workshops.offers(item);
                let q = choices
                    .iter()
                    .copied()
                    .filter(|q| {
                        if q.counter.is_some() {
                            return false;
                        }
                        let Some(owner) = q.supplier else {
                            return false;
                        };
                        let Some(&i) = living.by_id.get(&owner) else {
                            return false;
                        };
                        let reserved = self
                            .claimed
                            .get(&(owner, item))
                            .copied()
                            .unwrap_or_default();
                        owner != b.id
                            && q.available.min(living.bots[i].spare(item)) - reserved >= count
                    })
                    .filter_map(|q| {
                        let r = Route::town(b, from, q.at, scrolls > 0)?;
                        let total = q.price.saturating_mul(count).saturating_add(r.fee());
                        Some(((total, r.duration, q.supplier), q))
                    })
                    .min_by_key(|(cost, _)| *cost)
                    .map(|(_, q)| q)
                    .ok_or(Shortage::Stock)?;
                claim = Some(((q.supplier.ok_or(Shortage::Stock)?, item), count));
                q
            } else {
                living.suppliers.nearest(b, item).ok_or(Shortage::Stock)?
            };
            let route = Route::town(b, from, q.at, scrolls > 0).ok_or(Shortage::Travel)?;
            let cost = q
                .price
                .checked_mul(count)
                .and_then(|n| n.checked_add(route.fee()))
                .ok_or(Shortage::Funds)?;
            if wallet < cost {
                return Err(Shortage::Funds);
            }
            wallet -= cost;
            if quantity(world, b, item, q.price, count) != count {
                return Err(Shortage::Capacity);
            }
            let wire = world.item_wire.get(&item).ok_or(Shortage::Stock)?;
            load += wire.mass * count as f64;
            slots += i64::from(owned == 0);
            if route.scroll() {
                scrolls -= 1;
                slots -= i64::from(scrolls == 0);
                load -= world.item_wire.get(&SCROLL).map_or(0., |w| w.mass);
            }
            if load >= max * 0.5 || slots > limit as i64 {
                return Err(Shortage::Capacity);
            }
            left = left.saturating_sub(route.duration);
            from = q.at;
            plan.orders[index] = Some(Request { quote: q, target });
            index += 1;
        }
        if allow_shopping && Route::field(b, from, arena).duration > left {
            return Err(Shortage::Travel);
        }
        // A failed second stop or rally must not reserve an earlier lot.
        if let Some((key, count)) = claim {
            *self.claimed.entry(key).or_default() += count;
        }
        Ok(plan)
    }
}
use l2_bot_economy_core::merchant_stock as stock;

impl Outfitting {
    pub(in crate::game_server::bots::living_world) fn travel_budget(
        b: &BotState,
        arena: Point,
        cap: i64,
    ) -> Option<i64> {
        let p = b.profile.as_ref()?;
        let rest = if b.hp < b.max_hp * 0.9 || b.mp < b.max_mp * 0.9 {
            let hp = (b.max_hp - b.hp).max(0.) / p.hp_regen.max(f64::EPSILON);
            let mp = (b.max_mp - b.mp).max(0.) / p.mp_regen.max(f64::EPSILON);
            (hp.max(mp) * 1000. / l2_stat_core::regen_state_multiplier(true, false)).ceil() as i64
        } else {
            0
        };
        let left = cap.saturating_sub(rest);
        (Route::field(b, (b.loc_x, b.loc_y, b.loc_z), arena).duration <= left).then_some(left)
    }

    pub(in crate::game_server::bots::living_world) fn shopping(&self) -> bool {
        self.orders[0].is_some()
    }

    pub(in crate::game_server::bots::living_world) fn begin(
        &mut self,
        b: &mut BotState,
        rally: Point,
        now: i64,
    ) {
        self.rally = rally;
        if b.hunt.as_ref().is_some_and(|h| h.engaged()) {
            return;
        }
        self.prepare(b, now);
    }

    fn prepare(&mut self, b: &mut BotState, now: i64) {
        // The search considers fully rested characters. Pay that recovery
        // time before departure. The pull check always sees actual vitals.
        if b.hp < b.max_hp * 0.9 || b.mp < b.max_mp * 0.9 {
            "resting".clone_into(&mut b.activity);
            self.rested_to = now;
            b.activity_started_ms = now;
            reset_bot_resolve_window(b, now);
        } else {
            self.leave(b, now);
        }
    }

    fn leave(&mut self, b: &mut BotState, now: i64) {
        if let Some(request) = self.orders.get(self.cursor).copied().flatten() {
            self.cursor += 1;
            trips::provision(b, request.quote, request.target, now);
        } else {
            march(b, self.rally, now);
        }
    }

    pub(in crate::game_server::bots::living_world) fn advance(
        &mut self,
        b: &mut BotState,
        now: i64,
    ) -> Result<(), &'static str> {
        match b.activity.as_str() {
            "hunting" => {
                if b.phase != "cold" {
                    return Err("hunter became visible");
                }
                if !b.hunt.as_ref().is_some_and(|h| h.engaged()) {
                    self.prepare(b, now)
                }
            }
            "resting" => {
                if b.phase != "cold" {
                    return Err("rest interrupted");
                }
                let elapsed = now.saturating_sub(self.rested_to);
                if elapsed < 1000 {
                    return Ok(());
                }
                let p = b.profile.as_ref().ok_or("missing profile")?;
                let amount =
                    elapsed as f64 / 1000. * l2_stat_core::regen_state_multiplier(true, false);
                b.hp = (b.hp + p.hp_regen * amount).min(b.max_hp);
                b.mp = (b.mp + p.mp_regen * amount).min(b.max_mp);
                self.rested_to = now;
                if b.hp >= b.max_hp && b.mp >= b.max_mp {
                    self.leave(b, now)
                }
            }
            "preparing" => {
                let Some(last) = self.cursor.checked_sub(1).and_then(|i| self.orders[i]) else {
                    return Err("missing order");
                };
                if b.spare(last.quote.id) < last.target {
                    return Err("supplies sold out");
                }
                self.leave(b, now);
            }
            "traveling" if b.errand.is_some() => {}
            "raid" => {}
            _ => return Err("interrupted trip"),
        }
        Ok(())
    }
}
