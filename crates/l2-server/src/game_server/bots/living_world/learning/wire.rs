//! The JS stats keep these fields side by side. Stream them straight to
//! the existing checkpoint, without building an intermediate JSON tree.
use super::*;
use serde::ser::{SerializeMap, SerializeSeq};

struct Rows<'a>(&'a [EffRowIn]);
impl Serialize for Rows<'_> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Row<'a> {
            #[serde(flatten)]
            row: &'a EffRowIn,
            source: &'static str,
        }
        let mut list = s.serialize_seq(Some(self.0.len()))?;
        for row in self.0 {
            list.serialize_element(&Row {
                row,
                source: "cold_round",
            })?;
        }
        list.end()
    }
}

impl Journal {
    pub(in crate::game_server::bots::living_world) fn encode<M: SerializeMap>(
        &self,
        out: &mut M,
    ) -> Result<(), M::Error> {
        if !self.rows.is_empty() {
            out.serialize_entry("huntEfficiency", &Rows(&self.rows))?;
        }
        if self.clock.at > 0. {
            out.serialize_entry("huntClock", &self.clock)?;
        }
        if let Some(stay) = &self.stay {
            out.serialize_entry("stay", stay)?;
        }
        if self.pending.ms > 0 {
            out.serialize_entry("nativeRound", &self.pending)?;
        }
        Ok(())
    }

    pub(in crate::game_server::bots::living_world) fn restore(
        stats: &mut serde_json::Map<String, Value>,
        now: i64,
        rewind: i64,
    ) -> Option<Box<Self>> {
        if rewind > 0 {
            for key in ["lastBuffServicePurchase", "nativePurchase", "earning"] {
                if let Some(row) = stats.get_mut(key)
                    && let Some(at) = row.get("at").and_then(Value::as_i64)
                {
                    row["at"] = at.saturating_sub(rewind).max(0).into();
                }
            }
        }
        let data = stats.remove("huntEfficiency");
        let clock = stats.remove("huntClock");
        let pending = stats.remove("nativeRound");
        let stay = stats.remove("stay");
        if data.is_none() && clock.is_none() && pending.is_none() && stay.is_none() {
            return None;
        }
        let mut rows = Vec::new();
        if let Some(Value::Array(records)) = data {
            for row in records.into_iter().take(rules::MAX_SPOTS) {
                let Ok(mut row) = serde_json::from_value::<EffRowIn>(row) else {
                    continue;
                };
                row.at -= rewind as f64;
                let age = now as f64 - row.at;
                if !(0.0..rules::MAX_AGE_MS).contains(&age)
                    || row.cycle_ms <= 0.
                    || row.samples < 1.
                    || !row.signature.starts_with("net-income-v3:")
                    || row.signature.len() > 1024
                    || row.spot_id.is_empty()
                    || row.spot_id.len() > 256
                    || row.party_roster.as_ref().is_some_and(|r| r.len() > 160)
                {
                    continue;
                }
                row.samples = row.samples.min(32.);
                rows.push(row);
            }
        }
        let mut clock = clock
            .and_then(|x| serde_json::from_value::<HuntClockOut>(x).ok())
            .unwrap_or_default();
        clock.at = (clock.at - rewind as f64).clamp(0., now.max(0) as f64);
        let stay = stay
            .and_then(|x| serde_json::from_value::<StayOut>(x).ok())
            .filter(|s| {
                s.kills >= 0. && s.ms >= 0. && s.spot_id.as_ref().is_some_and(|k| k.len() <= 256)
            });
        let pending = pending
            .and_then(|v| serde_json::from_value::<Pending>(v).ok())
            .filter(|p| (1..=3_600_000).contains(&p.ms) && p.spot.len() <= 256 && p.cost >= 0.)
            .unwrap_or_default();
        Some(Box::new(Self {
            rows,
            stay,
            clock,
            pending,
            context: None,
            skip_gap: true,
        }))
    }
}
