//! Project the live counter choices onto the shared focus and activity
//! policy. The prior goal, step and seed cross visibility and save boundaries.
use super::*;
use l2_bot_economy_core::wish_queue::choice::{self, Choice, Goal, Mind};

pub(super) fn mind(b: &BotState) -> Mind<'_> {
    let num = |k: &str| b.extra_stats.get(k).and_then(Value::as_u64).unwrap_or(0);
    Mind {
        id: b.id,
        commitment: b.persona.map_or(0.5, |p| p.traits.commitment),
        focus: b
            .extra_stats
            .get("wishFocus")
            .and_then(|v| v[0].as_str())
            .unwrap_or(""),
        leaf: u32::try_from(num("activityLeaf")).unwrap_or(0),
        seq: num("decisionSeq"),
        reconsider: b.decisions.mind.woken & situations::BUILD != 0,
        offered: b.decisions.mind.offer,
    }
}

pub(super) fn select(
    terms: Terms,
    roots: Vec<Wish>,
    pieces: &[Piece],
    supplies: &[stock::Request],
    prior: Mind<'_>,
) -> Choice {
    let goals = roots
        .into_iter()
        .map(|wish| {
            let (ms, travel) = if let Some(s) = supplies.iter().find(|s| s.key == wish.key) {
                (s.ms, s.travel)
            } else if let Some(p) = pieces.iter().find(|p| p.key == wish.key) {
                (p.ms, p.offer.available > 0)
            } else {
                (0, false)
            };
            Goal {
                equipment: !wish.key.starts_with("stock:"),
                wish,
                road_hours: ms.max(0) as f64 / 3_600_000.,
                travel,
            }
        })
        .collect();
    choice::decide(
        goals,
        terms.wallet as f64,
        terms.reserve as f64,
        terms.hour,
        prior,
    )
}

pub(super) struct Progress {
    pub focus: Option<String>,
    pub price: f64,
    pub leaf: u32,
    pub seq: u64,
    pub queue: Vec<String>,
}

impl Progress {
    pub(super) fn apply(self, b: &mut BotState) {
        let prior = b.extra_stats.get("wishFocus");
        let previous = prior.and_then(|v| v[0].as_str());
        let same = self.focus.as_deref() == previous;
        let hours = b.decisions.progress.played_hours;
        let since = if same {
            prior.and_then(|v| v[1].as_f64()).unwrap_or(hours)
        } else {
            hours
        };
        let mut dormant = b
            .extra_stats
            .get("dormantWishes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|v| {
                v.as_array().is_some_and(|r| r.len() == 6)
                    && v[0].as_str().is_some_and(|name| {
                        Some(name) != self.focus.as_deref() && !self.queue.iter().any(|s| s == name)
                    })
            })
            .take(4)
            .cloned()
            .collect::<Vec<_>>();
        if let Some(key) = previous
            && !same
            && !dormant.iter().any(|r| r[0] == key)
        {
            let cost = prior.and_then(|v| v[2].as_f64()).unwrap_or(0.).max(0.);
            dormant.insert(
                0,
                json!([key, "superseded", 0, cost, hours, mind(b).commitment]),
            );
            dormant.truncate(4);
        }
        let stats = &mut b.extra_stats;
        if let Some(key) = self.focus {
            stats.insert("wishFocus".into(), json!([key, since, self.price]));
        } else {
            stats.remove("wishFocus");
        }
        if !dormant.is_empty() {
            stats.insert("dormantWishes".into(), Value::Array(dormant));
        } else {
            stats.remove("dormantWishes");
        }
        for (name, value) in [
            ("decisionSeq", self.seq),
            ("activityLeaf", u64::from(self.leaf)),
        ] {
            if value > 0 {
                stats.insert(name.into(), value.into());
            } else {
                stats.remove(name);
            }
        }
    }
}
