//! JS BackgroundPartyAffinity. A run is one resolved group slice, including
//! rest and failed fights. This history is separate from a paid shared kill.
use super::*;
use serde::{Serialize, Serializer, ser::SerializeMap};
use std::cmp::Reverse;

const LIMIT: usize = 16;
const STRONG: usize = 8;

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
struct Run {
    runs: u32,
    last_grouped_at: i64,
}

#[derive(Debug, Clone, Default)]
pub(in crate::game_server::bots) struct History(Vec<(i64, Run)>);

impl Serialize for History {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        let mut map = ser.serialize_map(Some(self.0.len()))?;
        for (id, r) in &self.0 {
            map.serialize_entry(id, r)?;
        }
        map.end()
    }
}

impl History {
    pub(in crate::game_server::bots) fn restore(data: Option<Value>, rewind: i64) -> Self {
        let mut list = Self::default();
        if let Some(Value::Object(rows)) = data {
            for (key, v) in rows {
                let Ok(id) = key.parse::<i64>() else { continue };
                if id <= 0 {
                    continue;
                }
                let runs = v["runs"].as_u64().unwrap_or(0).min(u32::MAX as u64) as u32;
                let at = v["lastGroupedAt"]
                    .as_i64()
                    .unwrap_or_default()
                    .saturating_sub(rewind);
                if runs > 0 {
                    list.0.push((
                        id,
                        Run {
                            runs,
                            last_grouped_at: at,
                        },
                    ));
                }
            }
        }
        list.bound();
        list
    }

    pub(in crate::game_server::bots) fn partners(&self) -> usize {
        self.0.len()
    }

    pub(in crate::game_server::bots) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn bound(&mut self) {
        if self.0.len() <= LIMIT {
            return;
        }
        // Numeric object keys enumerate in ascending order on JS, also for
        // exact ties between a large group of newly met hunters.
        self.0
            .sort_unstable_by_key(|&(id, r)| (Reverse(r.runs), Reverse(r.last_grouped_at), id));
        self.0[STRONG..]
            .sort_unstable_by_key(|&(id, r)| (Reverse(r.last_grouped_at), Reverse(r.runs), id));
        self.0.truncate(LIMIT);
    }

    pub(in crate::game_server::bots::living_world) fn total_runs(&self) -> u64 {
        self.0.iter().map(|(_, run)| u64::from(run.runs)).sum()
    }

    pub(super) fn peers(&self) -> impl Iterator<Item = (i64, u32)> + '_ {
        self.0.iter().map(|&(id, r)| (id, r.runs))
    }

    pub(super) fn record(&mut self, id: i64, group: &[i64], at: i64) {
        for &peer in group {
            if peer == id || peer <= 0 {
                continue;
            }
            if let Some((_, row)) = self.0.iter_mut().find(|(p, _)| *p == peer) {
                row.runs = row.runs.saturating_add(1);
                row.last_grouped_at = at;
            } else {
                self.0.push((
                    peer,
                    Run {
                        runs: 1,
                        last_grouped_at: at,
                    },
                ));
            }
        }
        self.bound()
    }
}
impl LivingWorld {
    pub(in crate::game_server::bots) fn note_party_run(&mut self, slots: &[usize], now: i64) {
        let mut ids = [0i64; BACKGROUND_PARTY_LIMIT];
        for (pos, &i) in slots.iter().enumerate() {
            ids[pos] = self.bots[i].id;
        }
        for &i in slots {
            let bot = &mut self.bots[i];
            bot.history.record(bot.id, &ids[..slots.len()], now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retains_strong_and_recent_like_js_and_rebases_once() {
        let mut list = History::default();
        for id in 1..=24 {
            for n in 0..=id % 7 {
                list.record(91, &[id, 91], id * 100 + n)
            }
        }
        let oracle: Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/bot-personas.json"
        )))
        .unwrap();
        let saved = serde_json::to_value(&list).unwrap();
        assert_eq!(saved, oracle["history"]);
        let loaded = History::restore(Some(saved), 500);
        let shifted = serde_json::to_value(loaded).unwrap();
        for (id, r) in &list.0 {
            assert_eq!(
                shifted[id.to_string()]["lastGroupedAt"],
                r.last_grouped_at - 500
            );
            assert_eq!(shifted[id.to_string()]["runs"], r.runs);
        }
        assert_eq!(list.0.len(), LIMIT);
    }
}
