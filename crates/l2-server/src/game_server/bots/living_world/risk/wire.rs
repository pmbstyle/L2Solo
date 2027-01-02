use super::*;
use serde::ser::SerializeMap;
use serde_json::{Map, Value};

fn count(stats: &mut Map<String, Value>, key: &str, fallback: u64) -> u64 {
    stats
        .remove(key)
        .and_then(|v| v.as_f64())
        .map_or(fallback, |n| n as u64)
}

fn blocks(value: Option<Value>, step: u64, now: i64) -> Vec<Block> {
    let Some(Value::Array(rows)) = value else {
        return vec![];
    };
    let clocks = rows
        .iter()
        .map(|v| rule::ClockMarkIn {
            is_truthy: v.is_object(),
            has_until: v.get("until").is_some(),
            has_until_step: v.get("untilStep").is_some(),
            until: v["until"].as_f64().unwrap_or(0.),
        })
        .collect::<Vec<_>>();
    let migration = rule::marks_in_steps(&clocks, now as f64, step as f64);
    let mut result = Vec::new();
    for (i, v) in rows.into_iter().enumerate() {
        if result.len() == rule::MAX_BACKOFFS {
            break;
        }
        let Ok(mut b) = serde_json::from_value::<Block>(v) else {
            continue;
        };
        if migration.changed {
            let Some(update) = migration.items.iter().find(|x| x.orig_idx as usize == i) else {
                continue;
            };
            if let Some(at) = update.new_until_step {
                b.until_step = at;
            }
        }
        if let Some(id) = rule::normalized_spot_id(Some(&b.spot_id)) {
            b.spot_id = id;
            result.push(b);
        }
    }
    result
}

impl Memory {
    fn restore(stats: &mut Map<String, Value>, step: u64, now: i64, solo: bool) -> Self {
        let mut spot_risk = stats
            .remove("spotRisk")
            .and_then(|v| serde_json::from_value::<SpotRiskWindow>(v).ok());
        if let Some(w) = &mut spot_risk {
            w.entered_at_truthy = w.entered_at != 0.;
            w.spot_id = rule::normalized_spot_id(w.spot_id.as_deref());
        }
        let mut spot_marks = stats
            .remove("spotMarks")
            .and_then(|v| serde_json::from_value::<Vec<SpotMarkIn>>(v).ok())
            .unwrap_or_default();
        spot_marks.retain(|m| !m.raw_spot_id.trim().is_empty());
        spot_marks.drain(..spot_marks.len().saturating_sub(rule::MAX_SPOT_MARKS));
        Self {
            spot_risk,
            spot_marks,
            spot_backoffs: blocks(stats.remove("spotBackoffs"), step, now),
            hunting_recovery: if solo {
                stats
                    .remove("huntingRecovery")
                    .and_then(|v| serde_json::from_value(v).ok())
            } else {
                None
            },
        }
    }
}

impl Tracker {
    pub(in crate::game_server::bots::living_world) fn restore(
        stats: &mut Map<String, Value>,
        kills: u64,
        deaths: u64,
        now: i64,
    ) -> Self {
        let step = count(stats, "stepCount", 0);
        let won = count(stats, "fightsWon", kills);
        let resolved = count(stats, "fightsResolved", won.saturating_add(deaths)).max(won);
        let m = Memory::restore(stats, step, now, true);
        let solo = (m.spot_risk.is_some()
            || m.hunting_recovery.is_some()
            || !m.spot_marks.is_empty()
            || !m.spot_backoffs.is_empty())
        .then(|| Box::new(m));
        let team = stats.remove("partySpotRisk").and_then(|mut v| {
            let s = v.as_object_mut()?;
            let party_id = s.get("partyId")?.as_str()?.to_owned();
            let roster_key = s.get("rosterKey")?.as_str()?.to_owned();
            let members = roster_key
                .split(',')
                .map(str::parse::<i64>)
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            if !(2..=9).contains(&members.len()) || !members.windows(2).all(|p| p[0] < p[1]) {
                return None;
            }
            let rounds = count(s, "rounds", 0);
            let memory = Memory::restore(s, rounds, now, false);
            Some(Box::new(Party {
                party_id,
                roster_key,
                members,
                rounds,
                memory,
            }))
        });
        Self {
            step,
            won,
            resolved,
            solo,
            team,
            heard:0,
            evacuating:false,
        }
    }

    pub(in crate::game_server::bots::living_world) fn encode<M: SerializeMap>(
        &self,
        m: &mut M,
        party: Option<&str>,
    ) -> Result<(), M::Error> {
        if self.step != 0 {
            m.serialize_entry("stepCount", &self.step)?;
        }
        if self.step != 0 || self.resolved != 0 || self.solo.is_some() {
            m.serialize_entry("fightsResolved", &self.resolved)?;
            m.serialize_entry("fightsWon", &self.won)?;
        }
        if let Some(s) = &self.solo {
            if let Some(w) = &s.spot_risk {
                m.serialize_entry("spotRisk", w)?;
            }
            if !s.spot_backoffs.is_empty() {
                m.serialize_entry("spotBackoffs", &s.spot_backoffs)?;
            }
            if !s.spot_marks.is_empty() {
                m.serialize_entry("spotMarks", &s.spot_marks)?;
            }
            if let Some(r) = &s.hunting_recovery {
                m.serialize_entry("huntingRecovery", r)?;
            }
        }
        if let Some(t) = &self.team
            && Some(t.party_id.as_str()) == party
        {
            m.serialize_entry("partySpotRisk", t)?;
        }
        Ok(())
    }
}
