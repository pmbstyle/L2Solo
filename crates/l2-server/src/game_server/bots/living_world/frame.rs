//! Same-tick timings. Per-phase high-water marks may come from different
//! frames, so summing them cannot explain a single server stall.
use super::BotWork;

#[derive(Default, Clone, Copy, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::game_server) struct Frame {
    at: i64,
    total_us: u64,
    combat_us: u64,
    visibility_us: u64,
    activation_us: u64,
    feud_us: u64,
    commerce_us: u64,
    cold_us: u64,
    movement_us: u64,
    social_us: u64,
    training_us: u64,
    market_us: u64,
    snapshot_us: u64,
    other_us: u64,
    cold_resolves: u64,
}

impl BotWork {
    pub(in crate::game_server) fn timers(&self) -> [u64; 10] {
        [
            self.activation_us,
            self.feud_us,
            self.commerce_us,
            self.cold_us,
            self.movement_us,
            self.social_us,
            self.training_us,
            self.market_us,
            self.snapshot_us,
            self.cold_resolves,
        ]
    }

    pub(in crate::game_server) fn finish_frame(
        &mut self,
        start: [u64; 10],
        at: i64,
        total_us: u64,
        combat_us: u64,
        visibility_us: u64,
    ) -> Frame {
        let mut delta = self.timers();
        for (end, begin) in delta.iter_mut().zip(start) {
            *end = end.saturating_sub(begin);
        }
        let [
            activation_us,
            feud_us,
            commerce_us,
            cold_us,
            movement_us,
            social_us,
            training_us,
            market_us,
            snapshot_us,
            cold_resolves,
        ] = delta;
        let measured = delta[..9].iter().sum::<u64>() + combat_us + visibility_us;
        let frame = Frame {
            at,
            total_us,
            combat_us,
            visibility_us,
            activation_us,
            feud_us,
            commerce_us,
            cold_us,
            movement_us,
            social_us,
            training_us,
            market_us,
            snapshot_us,
            other_us: total_us.saturating_sub(measured),
            cold_resolves,
        };
        if total_us > self.peak_frame.total_us {
            self.peak_frame = frame;
        }
        frame
    }
}

impl std::fmt::Display for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Only format on an emitted slow-tick log, after dropping both locks.
        let mut stages = [
            ("combat", self.combat_us),
            ("visibility", self.visibility_us),
            ("activation", self.activation_us),
            ("feud", self.feud_us),
            ("commerce", self.commerce_us),
            ("cold", self.cold_us),
            ("movement", self.movement_us),
            ("social", self.social_us),
            ("training", self.training_us),
            ("market", self.market_us),
            ("snapshot", self.snapshot_us),
            ("other", self.other_us),
        ];
        stages.sort_unstable_by_key(|&(_, us)| std::cmp::Reverse(us));
        write!(f, " [bot work at {}, {} cold", self.at, self.cold_resolves)?;
        for (label, us) in stages.into_iter().filter(|&(_, us)| us > 0).take(5) {
            write!(f, ", {label}={:.2}ms", us as f64 / 1000.)?;
        }
        write!(f, "]")
    }
}

#[test]
fn attributes_only_this_frame_and_keeps_the_costliest_composition() {
    let mut w = BotWork::default();
    w.market_us = 25000;
    w.cold_resolves = 200;
    let start = w.timers();
    w.market_us += 2000;
    w.cold_us += 6500;
    w.cold_resolves += 37;
    let cost = w.finish_frame(start, 123, 13000, 1000, 3000);
    assert_eq!(
        (cost.market_us, cost.other_us, cost.cold_resolves),
        (2000, 500, 37)
    );
    assert!(
        cost.to_string()
            .contains("37 cold, cold=6.50ms, visibility=3.00ms")
    );
    let start = w.timers();
    w.market_us += 8000;
    let next = w.finish_frame(start, 124, 8100, 50, 50);
    assert_eq!((next.cold_us, next.cold_resolves, next.other_us), (0, 0, 0));
    assert_eq!((w.peak_frame.at, w.peak_frame.market_us), (123, 2000));
}
