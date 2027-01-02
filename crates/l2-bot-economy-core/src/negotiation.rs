//! Server-owned pricing from BotNegotiationService and BotAfkTradeChat.
//! No free-text reply can set the committed price. Every offer is a whole
//! number of Adena per unit and is bound to one listing revision.
mod companion;
mod intent;
pub use intent::{Action, parse};
pub const TTL_MS: i64 = 90_000;
pub const COUNTERS: u8 = 3;
pub const MAX_QTY: i64 = 100;
pub const LIMIT: i64 = i32::MAX as i64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Terms {
    pub min: i64,
    pub desired: i64,
    pub max: i64,
}

fn relationship(trust: f64, familiarity: f64) -> f64 {
    if trust >= 8. {
        -0.08
    } else if trust >= 3. || familiarity >= 5. {
        -0.04
    } else if trust <= -5. {
        0.06
    } else if familiarity > 0. {
        -0.01
    } else {
        0.
    }
}

impl Terms {
    pub fn seller(
        opening: i64,
        listed: i64,
        drive: &str,
        caution: f64,
        trust: f64,
        familiarity: f64,
    ) -> Self {
        let modifier = match drive {
            "wealth" => 0.08,
            "social" => -0.03,
            _ => 0.02,
        };
        let relation = relationship(trust, familiarity);
        let floor = (0.72 + caution.clamp(0., 1.) * 0.12 + modifier + relation).clamp(0.65, 0.98);
        let desired = (1. + relation - if drive == "social" { 0.02 } else { 0. }).clamp(0.90, 1.);
        // Negotiations are public. Repeating the same request with a
        // different character must not compound a discount every time.
        let min = ((opening as f64 * floor).floor() as i64).clamp(1, listed);
        Self {
            min,
            desired: ((listed as f64 * desired).round() as i64).max(min),
            max: listed,
        }
    }
    pub fn buyer(opening: i64, listed: i64, reference: f64) -> Self {
        let cap = (reference * 0.95)
            .floor()
            .min((opening as f64 * 1.12).floor()) as i64;
        Self {
            min: listed,
            desired: listed,
            max: cap.clamp(listed, LIMIT),
        }
    }
    pub fn quote(self, total: i64, count: i64, buy: bool, counter: bool) -> Option<i64> {
        if !(1..=MAX_QTY).contains(&count) || !(1..=LIMIT).contains(&total) || total % count != 0 {
            return None;
        }
        let unit = total / count;
        let accepted = if buy {
            unit.clamp(self.min, self.max)
        } else if counter && !(self.min..=self.max).contains(&unit) {
            return None;
        } else if unit < self.min {
            self.desired
        } else {
            unit.min(self.max)
        };
        (accepted.checked_mul(count)? <= LIMIT).then_some(accepted)
    }
}
#[cfg(test)]
mod tests;
