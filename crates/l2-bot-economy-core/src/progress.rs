//! EconomicValuation.progressStats. Only rounds committed by the world
//! advance these counters. Background jobs do not own the player's clock.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    pub clock: i64,
    pub played_hours: f64,
    pub frustration: f64,
    pub lifelong_kills: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct Round {
    pub at: i64,
    pub started: i64,
    pub last_resolved: i64,
    pub kills: u64,
    pub deaths: u32,
    /// Cost of experience and travel. The live respawn delay is added here.
    pub death_hours: f64,
    pub resilience: f64,
    pub risky: bool,
    pub knowledge: bool,
}

pub const RESPAWN_HOURS: f64 = 90. / 3600.;

impl Progress {
    pub fn record(&mut self, round: Round) {
        let at = if self.clock != 0 {
            self.clock
        } else {
            round.last_resolved
        };
        let elapsed = if at >= round.started && round.at > at {
            round.at.saturating_sub(at) as f64 / 3_600_000.
        } else {
            0.
        };
        self.clock = round.at;
        self.played_hours = self.played_hours.max(0.) + elapsed;
        // With zero frustration there is no need for a transcendental
        // operation on every background slice.
        if self.frustration > 0. && elapsed > 0. {
            self.frustration *= (-elapsed).exp();
        }
        if round.deaths > 0 {
            let risk = if round.risky { 0.5 } else { 1. };
            self.frustration += f64::from(round.deaths)
                * (round.death_hours.max(0.) + RESPAWN_HOURS)
                * (1. - round.resilience.clamp(0., 1.))
                * risk;
        }
        if round.kills > 0 {
            let total = self.lifelong_kills.saturating_add(round.kills);
            self.frustration = (self.frustration - round.kills as f64 / total as f64).max(0.);
            if round.knowledge {
                self.lifelong_kills = total;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_from_an_earlier_process_does_not_simulate_idle_time() {
        let mut p = Progress {
            clock: 1,
            played_hours: 3.,
            frustration: 1.,
            lifelong_kills: 99,
        };
        let mut r = Round {
            at: 86_401_000,
            started: 86_400_000,
            last_resolved: 86_400_500,
            kills: 1,
            deaths: 0,
            death_hours: 1.,
            resilience: 0.,
            risky: false,
            knowledge: true,
        };
        p.record(r);
        assert_eq!(p.played_hours, 3.);
        assert_eq!(p.frustration, 0.99);
        assert_eq!(p.lifelong_kills, 100);
        r.at += 3_600_000;
        r.deaths = 1;
        r.kills = 0;
        r.risky = true;
        p.record(r);
        assert_eq!(p.played_hours, 4.);
        assert!((p.frustration - (0.99 / std::f64::consts::E + 1.025 * 0.5)).abs() < 1e-12);
    }
}
