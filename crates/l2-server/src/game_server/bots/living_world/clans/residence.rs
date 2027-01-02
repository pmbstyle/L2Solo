//! Clan-owned halls compete for the same warehouses and auctions as players.
//! Score only a few clans per sweep. One member sample is reused for all lots.
use super::*;
use crate::persistence::ClanHallRow;
use l2_clan_core::residence::{Functions, Valuation, magic_user};

#[derive(Default)]
pub(super) struct Sample {
    elapsed: i64,
    rest: i64,
    xp: i64,
    adena: i64,
}
/// A single rolling hunt sample serves both personal and clan purchases.
pub(in crate::game_server::bots::living_world) struct Projection {
    pub income: Option<f64>,
    pub hours: f64,
    pub xp_per_hour: f64,
}
impl Economy {
    pub(in crate::game_server::bots::living_world) fn projection(
        &self,
        w: &LoadedWorldData,
        b: &BotState,
        cap: u32,
    ) -> Projection {
        let sample = self.hunts.get(&b.id).filter(|s| s.elapsed >= 60_000);
        let hourly = |s: &Sample| HOUR as f64 / s.elapsed as f64;
        // Net personal income includes carried loot, shots, potions and
        // service fees. Use the coarser clan history until three samples fit.
        let own = b.measured_income(b.last_resolved_ms);
        let income = own.as_ref().map(|s| s.per_hour)
            .or_else(|| sample.map(|s| s.adena.max(0) as f64 * hourly(s)));
        let xp_per_hour = own.as_ref().map(|s| s.exp_per_hour.max(0.))
            .unwrap_or_else(|| sample.map_or(0., |s| s.xp.max(0) as f64 * hourly(s)));
        let stage = if b.level >= cap as i32 {
            1. + 24. * b.persona.map_or(0.5, |p| p.traits.commitment)
        } else if xp_per_hour > 0. {
            let end = [20, 40, 52, 61, 76, 79]
                .into_iter()
                .find(|&n| n > b.level as u32)
                .unwrap_or(cap)
                .min(cap);
            let xp = w
                .static_world
                .experience()
                .levels
                .get(end.saturating_sub(1) as usize)
                .copied()
                .unwrap_or(0);
            (xp as i64 - b.exp).max(0) as f64 / xp_per_hour
        } else {
            0.
        };
        Projection {
            income,
            hours: stage,
            xp_per_hour,
        }
    }

    pub(in crate::game_server::bots::living_world) fn record(
        &mut self,
        b: &BotState,
        d: &BotDelta,
    ) {
        let elapsed = d.last_resolved_ms.saturating_sub(b.last_resolved_ms);
        if elapsed <= 0 {
            return;
        }
        let s = self.hunts.entry(b.id).or_default();
        // Decay stale hunting grounds, keeping a rolling hour of observations.
        if s.elapsed >= HOUR {
            s.elapsed /= 2;
            s.xp /= 2;
            s.adena /= 2;
            s.rest /= 2;
        }
        s.elapsed += elapsed;
        s.xp += d.exp - b.exp;
        s.adena += d.adena - b.adena;
        s.rest += d.fight.rested_ms.clamp(0, elapsed);
    }
}

pub(super) struct Roster<'a> {
    level: f64,
    magic: bool,
    pub(super) income: f64,
    status_hours: f64,
    rest: Vec<(&'a str, f64)>,
}

impl Roster<'_> {
    pub(super) fn desired(&self, grade: i64) -> Functions {
        Functions::desired(grade, self.level, self.magic)
    }
}

impl LivingWorld {
    pub(super) fn tenants(
        &self,
        clan: &SimClan,
        w: &LoadedWorldData,
        cap: u32,
    ) -> Option<Roster<'_>> {
        let leader = &self.bots[*self.by_id.get(&clan.leader_id)?];
        if leader.clan_id != clan.id {
            return None;
        }
        let ambition = leader.persona.map_or(0.5, |p| p.traits.ambition);
        let mut levels = 0;
        let mut magic = false;
        let mut income = 0.;
        let mut hours = 0.;
        let mut traits = Vec::with_capacity(clan.members.len());
        let mut rest = Vec::new();
        for id in &clan.members {
            let Some(&i) = self.by_id.get(id) else {
                continue;
            };
            let b = &self.bots[i];
            if b.clan_id != clan.id {
                continue;
            }
            levels += b.level;
            magic |= magic_user(b.class_id);
            traits.push(b.persona.map(|p| p.traits.ambition));
            let projection = self.finance.projection(w, b, cap);
            income += projection
                .income
                .unwrap_or_else(|| self.services.hourly(b) as f64);
            let stage = projection.hours;
            hours += stage;
            if let Some(s) = self
                .finance
                .hunts
                .get(id)
                .filter(|s| s.elapsed >= 60_000 && s.rest > 0)
            {
                rest.push((
                    b.current_region.as_str(),
                    stage * s.rest as f64 / s.elapsed as f64,
                ));
            }
        }
        let n = traits.len() as f64;
        if n == 0. {
            return None;
        }
        Some(Roster {
            level: levels as f64 / n,
            magic,
            rest,
            status_hours: hours.max(n) * ambition,
            income: income * contribution::dues_rate(&traits),
        })
    }

    pub(in crate::game_server) fn plan_halls(
        &mut self,
        w: &LoadedWorldData,
        db: &mut WorldStore,
        cap: u32,
        now: i64,
    ) -> Vec<ClanHallRow> {
        let mut changed = Vec::new();
        let mut rows = None;
        let mut budget = 4;
        for _ in 0..self.clans.len() {
            let i = self.finance.cursor % self.clans.len();
            self.finance.cursor = i + 1;
            let c = &self.clans[i];
            if c.level < 2 || !self.strategies.allows(c.id, "hall") {
                continue;
            }
            let o = c.account();
            let list = rows.get_or_insert_with(|| db.fetch_clan_halls());
            let Some(members) = self.tenants(c, w, cap) else {
                continue;
            };
            if let Some(h) = list.iter().find(|r| r.owner_clan_id == o.clan) {
                if h.state != 0 || h.rent_due_at <= now / 1000 || h.service_due_at <= now / 1000 {
                    continue;
                }
                let Some(def) = w.clan_halls.iter().find(|d| d.id == h.hall_id) else {
                    continue;
                };
                match db.upgrade_bot_hall(o, h, def, members.desired(def.grade), now) {
                    Err(e) => self.finance_failure(o.clan, &e),
                    Ok(Some(row)) => {
                        self.work.hall_upgrades += 1;
                        changed.push(row);
                    }
                    Ok(None) => (),
                }
            } else if !db.clan_hall_has_bid_for_clan(o.clan) {
                let preferred = list
                    .iter()
                    .filter(|r| {
                        r.owner_clan_id == 0 && r.state == 1 && r.auction_end_at > now / 1000
                            && self.strategies.hall(c.id).is_none_or(|id| r.hall_id == id)
                    })
                    .filter_map(|h| {
                        let def = w.clan_halls.iter().find(|d| d.id == h.hall_id)?;
                        let wanted = members.desired(def.grade);
                        let local = members
                            .rest
                            .iter()
                            .filter(|(town, _)| town.eq_ignore_ascii_case(&def.town))
                            .map(|(_, v)| v)
                            .sum::<f64>();
                        Some((
                            h,
                            Valuation {
                                minimum: h.minimum_bid.max(def.minimum_bid),
                                reserve: wanted.purchase_reserve(def.weekly_rent),
                                value_hours: members.status_hours * def.grade as f64 / 3.
                                    + local * wanted.recovery(),
                                income_per_hour: members.income,
                            },
                        ))
                    })
                    .max_by(|(h, a), (j, b)| {
                        a.rank()
                            .total_cmp(&b.rank())
                            .then(j.hall_id.cmp(&h.hall_id))
                    });
                if let Some((h, price)) = preferred {
                    match db.plan_bot_hall_bid(o, h, price, now) {
                        Err(e) => self.finance_failure(o.clan, &e),
                        Ok(amount) if amount > 0 => {
                            self.work.hall_bids += 1;
                            self.push_event(
                                "clan",
                                format!(
                                    "Clan {} entered the auction for hall {}",
                                    o.clan, h.hall_id
                                ),
                                now,
                                2,
                            );
                        }
                        Ok(_) => (),
                    }
                }
            }
            budget -= 1;
            if budget == 0 {
                break;
            }
        }
        changed
    }
}
