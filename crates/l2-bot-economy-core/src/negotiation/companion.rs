//! BotNegotiationService.pricePolicy for an unlisted object.
//! The shop version uses its published opening price instead.
use super::{Terms, relationship};
use crate::merchant_stock::scale_price;

impl Terms {
    pub fn companion(
        base: f64,
        rate: f64,
        drive: &str,
        [caution, ambition, assertiveness]: [f64; 3],
        trust: f64,
        familiarity: f64,
    ) -> Self {
        let reference = scale_price(base.max(1.), rate, 1.);
        let cap = scale_price(1_000_000_000., rate, 1.);
        let relation = relationship(trust, familiarity);
        let drive = match drive {
            "wealth" => 0.06,
            "social" => -0.04,
            _ => 0.02,
        };
        let strong = assertiveness.clamp(0., 1.);
        let min = (reference * (0.72 + caution.clamp(0., 1.) * 0.08 + relation * 0.35))
            .floor()
            .max(1.);
        let max = (reference
            * (1.18 + ambition.clamp(0., 1.) * 0.10 + strong * 0.08 + relation.max(0.)))
        .ceil()
        .max(min)
        .min(cap);
        let desired = (reference * (1. + drive + relation + strong * 0.04))
            .round()
            .min(max)
            .max(min);
        Self {
            min: min as i64,
            desired: desired as i64,
            max: max as i64,
        }
    }
}
