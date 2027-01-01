//! Compare one hunter's share of a common cycle with its own solo cycle.
//! This is a forecast only. Loot, MP, shots and actual C4 shares still settle
//! in the combat resolver. No inventory edits or random draws during admission.
use super::*;
use crate::game_server::bots::living_world::hunt::pulls::Roster;

pub(in crate::game_server::bots::living_world) struct Hunter<'a> {
    pub bot: &'a BotState,
    kit: combat::Kit,
    charged: bool,
    shot: f64,
    potion: f64,
    solo: Option<Return>,
}

#[derive(Clone, Copy)]
struct Return {
    duration: f64,
    xp: f64,
    income: f64,
    expense: f64,
    easy: bool,
}

impl Return {
    fn value(self, cycle: f64, share: f64, count: usize) -> f64 {
        // Money spent replacing supplies is time not spent progressing.
        let net = self.income / count as f64;
        let overhead = (self.expense / net.max(1.)).min(2.);
        self.xp * share * 3600. / (cycle * (1. + overhead))
    }
}

impl<'a> Hunter<'a> {
    pub(in crate::game_server::bots::living_world) fn new(
        l: &LivingWorld,
        w: &LoadedWorldData,
        bot: &'a BotState,
        now: i64,
    ) -> Option<Self> {
        let current = l.hunt_index.saved(&l.spots, &bot.spot_id)?;
        l.earning_index.opponent(current.npc_id)?;
        let kit = combat::Kit::new(w, bot, now)?;
        let rank = bot.profile.as_ref()?.ammo.rank;
        let cost = |id| {
            l.hunt_prices
                .price(id)
                .unwrap_or_else(|| l.suppliers.replacement(id, &l.market_counters))
        };
        let charge = kit.bare.shots_per_hit as i64;
        let free = kit.shot.beginner_id().is_some_and(|id| {
            shots::is_compatible(kit.shot, id, rank)
                && bot.spare(id as u32) >= charge
                && bot.shot_budget.loads(kit.shot_id, true)
        });
        let charged = kit.charged.is_some()
            && (free
                || bot.shot_budget.loads(kit.shot_id, false) && bot.spare(kit.shot_id) >= charge);
        let mut h = Self {
            bot,
            charged,
            shot: if free { 0. } else { cost(kit.shot_id) },
            potion: cost(kit.potion_id),
            kit,
            solo: None,
        };
        if current.habitat.ground.allows_roster(bot, false)
            && bot
                .risk
                .permits(&l.hunt_index, &l.spots, bot.level, current)
        {
            h.solo = h.estimate(l, w, current, 1.);
        }
        Some(h)
    }

    fn estimate(
        &self,
        l: &LivingWorld,
        w: &LoadedWorldData,
        spot: &BotSpot,
        share: f64,
    ) -> Option<Return> {
        let search = income::Search {
            w,
            b: self.bot,
            kit: &self.kit,
            table: &l.earning_index,
            spoil: self.bot.spoiler(w).map(|s| s.magic_level),
        };
        let forecast = search.portion(spot, self.charged, share)?;
        let row = forecast.row;
        let fight = forecast.cycle;
        let cost = (row.shots * self.shot + row.potions * self.potion) / row.kills;
        if forecast.drinks
            && self.bot.spare(self.kit.potion_id) == 0
            && (self.potion <= 0. || self.bot.adena < self.potion.ceil() as i64)
        {
            return None;
        }
        // Include downtime, the approach and a minute lost per predicted death.
        let duration = (3600. + row.deaths * 60.) / row.kills;
        Some(Return {
            duration,
            xp: row.exp / row.kills,
            income: (row.adena + row.loot) / row.kills,
            expense: cost,
            easy: fight.fight_s <= 4.
                && fight.rest_s < 1.
                && fight.taken_per_kill < self.bot.max_hp * 0.2
                && !forecast.drinks,
        })
    }
    fn easy(&self) -> bool {
        self.solo.is_some_and(|s| s.easy)
    }
    // A good long-run average alone is insufficient to leave the party.
    // Check the real pull gate with current vitals and any active servitor.
    pub(in crate::game_server::bots::living_world) fn can_leave(
        &self,
        l: &LivingWorld,
        w: &LoadedWorldData,
        now: i64,
    ) -> bool {
        if self.solo.is_none() {
            return false;
        }
        let Some(spot) = l.hunt_index.saved(&l.spots, &self.bot.spot_id) else {
            return false;
        };
        let Some(npc) = l.earning_index.opponent(spot.npc_id) else {
            return false;
        };
        Roster::new(w, std::iter::once(self.bot), now)
            .is_some_and(|solo| solo.allows(npc, spot.habitat.pulls.as_deref()))
    }
}

// Shared by new rosters, saved parties and offers at a contested NPC.
// The slowest member dictates the next pull. Compare each member separately,
// including the squared-level C4 share, not the party's aggregate EXP.
pub(in crate::game_server::bots::living_world) fn score(
    l: &LivingWorld,
    w: &LoadedWorldData,
    team: &[Hunter<'_>],
    spot: &BotSpot,
    friends: bool,
    staying: bool,
    now: i64,
) -> Option<f64> {
    let n = team.len();
    if !(2..=9).contains(&n) {
        return None;
    }
    // Never turn a single hit into fractional swings to justify a group.
    if !friends && team.iter().all(|h| h.easy() && h.bot.spot_id == spot.key) {
        return None;
    }
    let npc = w.npc_templates.get(&spot.npc_id)?;
    let mut levels = [0.; 9];
    let mut power = [0.; 9];
    let mut total = 0.;
    let mut weight = 0.;
    for (i, h) in team.iter().enumerate() {
        if !spot.habitat.ground.allows_roster(h.bot, true) {
            return None;
        }
        levels[i] = h.bot.level as f64;
        weight += levels[i].powi(2);
        let profile = h.bot.profile.as_ref()?;
        power[i] = if h.charged {
            profile.charged_dps(npc)
        } else {
            profile.dps(npc)
        };
        total += power[i];
    }
    let bonus = l2_party_core::party_bonus_for_levels(&levels[..n], 1.);
    let mut cycle = 0f64;
    let mut gains = [0.; 9];
    for (i, h) in team.iter().enumerate() {
        let r = h.estimate(l, w, spot, power[i] / total)?;
        cycle = cycle.max(r.duration);
        let share = bonus * levels[i].powi(2) / weight;
        gains[i] = r.value(1., share, n);
    }
    // Require a real improvement to join. A narrow dead band keeps an
    // existing team stable. Only mutual friends tolerate a slower duo.
    let minimum = if friends {
        0.55
    } else if staying {
        0.97
    } else {
        1.06
    };
    let mut trivial = true;
    for (i, h) in team.iter().enumerate() {
        // Also compare against hunting the proposed species alone. Otherwise
        // the next review breaks up a party as soon as it reaches its goal.
        let same = h.bot.spot_id == spot.key;
        let alternative = if !same
            && spot.habitat.ground.allows_roster(h.bot, false)
            && h.bot
                .risk
                .permits(&l.hunt_index, &l.spots, h.bot.level, spot)
        {
            h.estimate(l, w, spot, 1.)
        } else {
            None
        };
        trivial &= if same {
            h.easy()
        } else {
            alternative.is_some_and(|v| v.easy)
        };
        for solo in h.solo.into_iter().chain(alternative) {
            let gain = gains[i] / cycle / solo.value(solo.duration, 1., 1);
            if !gain.is_finite() || gain < minimum {
                return None;
            }
        }
    }
    if trivial && !friends {
        return None;
    }
    let roster = Roster::new(w, team.iter().map(|h| h.bot), now)?;
    if !roster.allows(
        l.earning_index.opponent(spot.npc_id)?,
        spot.habitat.pulls.as_deref(),
    ) {
        return None;
    }
    Some(gains[..n].iter().sum::<f64>() / cycle)
}
