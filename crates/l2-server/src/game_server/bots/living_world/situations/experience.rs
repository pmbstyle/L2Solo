//! Economic history is authoritative only after combat or a reward share
//! commits. Keep it typed in the hot loop, and use the JS stats keys on disk.
use super::*;
use l2_bot_economy_core::progress::{Progress, Round};

pub(super) fn restore(stats: &mut serde_json::Map<String, Value>) -> Progress {
    let mut take = |key: &str| {
        stats
            .remove(key)
            .and_then(|v| v.as_f64())
            .unwrap_or(0.)
            .max(0.)
    };
    Progress {
        clock: take("economyClock") as i64,
        played_hours: take("playedHours"),
        frustration: take("frustration"),
        lifelong_kills: take("lifelongKills") as u64,
    }
}

pub(super) fn encode<M: SerializeMap>(p: &Progress, m: &mut M) -> Result<(), M::Error> {
    if *p != Progress::default() {
        m.serialize_entry("economyClock", &p.clock)?;
        m.serialize_entry("playedHours", &p.played_hours)?;
        m.serialize_entry("frustration", &p.frustration)?;
        m.serialize_entry("lifelongKills", &p.lifelong_kills)?;
    }
    Ok(())
}

impl LivingWorld {
    pub(in crate::game_server::bots) fn record_economy_round(
        &mut self,
        w: &LoadedWorldData,
        idx: usize,
        now: i64,
        kills: u64,
        died: bool,
    ) {
        let b = &self.bots[idx];
        // Project the lost time only on death and against the pre-penalty
        // grade and equipment. In particular an XP gain must not buy time.
        let death_hours = if died {
            let cap = self.suppliers.progression_cap.max(1);
            let xp = self.finance.projection(w, b, cap).xp_per_hour;
            economy::death_hours(w, b, cap, xp)
        } else {
            0.
        };
        let risky = died
            && b.extra_stats
                .get("pvpIntent")
                .is_some_and(|v| !v.is_null() && v != false && v != 0 && v != "");
        let r = Round {
            at: now,
            started: self.started_ms,
            last_resolved: b.last_resolved_ms,
            kills,
            deaths: u32::from(died),
            death_hours,
            resilience: b.persona.map_or(0.5, |p| p.traits.resilience),
            risky,
            knowledge: !self.knowledge_disabled,
        };
        self.bots[idx].decisions.progress.record(r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_round_matches_js_through_restart_loss_wins_and_a_disabled_knowledge_model() {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../../../tests/fixtures/bot-situations.json"
        ))
        .unwrap();
        let cases = fixture["progress"].as_array().unwrap();
        assert_eq!(cases.len(), 56);
        for case in cases {
            let mut old = case["stats"].as_object().unwrap().clone();
            let mut p = restore(&mut old);
            assert!(old.is_empty());
            p.record(Round {
                at: case["timestamp"].as_i64().unwrap(),
                started: case["startedAt"].as_i64().unwrap(),
                last_resolved: case["lastResolvedAt"].as_i64().unwrap(),
                kills: case["kills"].as_u64().unwrap(),
                deaths: case["losses"].as_u64().unwrap() as u32,
                death_hours: 0.75,
                resilience: case["resilience"].as_f64().unwrap(),
                risky: case["risky"].as_bool().unwrap(),
                knowledge: case["knowledgeEnabled"].as_bool().unwrap(),
            });
            let result = &case["result"];
            assert_eq!(p.clock, result["economyClock"].as_i64().unwrap());
            assert_eq!(p.lifelong_kills, result["lifelongKills"].as_u64().unwrap());
            assert!(
                (p.frustration - result["frustration"].as_f64().unwrap()).abs() < 1e-12,
                "{case}"
            );
            assert!(
                (p.played_hours - result["playedHours"].as_f64().unwrap()).abs() < 1e-12,
                "{case}"
            );
        }
    }
}
