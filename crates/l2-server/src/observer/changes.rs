//! The HTTP map subscribes to complete publications and coalesces them by
//! (kind, actor id). Hold one immutable row buffer and the last change stamp
//! per actor. No per-tick comparison or JSON generation on the simulation
//! thread, and no copies of the population for earlier revisions.
use super::{ObserverLive, ObserverShared, bot_row::BotRow, views};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

#[cfg(test)]
mod tests;

const MAX_HISTORY: usize = 256;

#[derive(PartialEq, Eq, Debug, Clone, Copy, PartialOrd, Ord, Hash, serde::Serialize)]
struct Key {
    kind: &'static str,
    id: i64,
}

enum Source {
    Native(usize),
    External(Box<Value>),
}
struct Entry {
    seen: u64,
    change: u64,
    at: u64,
    source: Source,
}

#[derive(Default)]
pub(super) struct History {
    epoch: String,
    revisions: VecDeque<u64>,
    rows: Arc<Vec<BotRow>>,
    current: HashMap<Key, Entry>,
    removed: HashMap<Key, u64>,
}

#[derive(Default)]
struct Selection {
    bots: Vec<(usize, u64)>,
    external: Vec<(Key, Value, u64)>,
    removed: Vec<Key>,
    reset: bool,
}

#[derive(Default)]
pub(super) struct Batch {
    pub bots: Vec<Value>,
    pub players: Vec<Value>,
    removals: Vec<Key>,
    reset: bool,
}

impl Batch {
    pub(super) fn changes(mut self, epoch: String, revision: u64, mammon: Value) -> Value {
        let mut result =
            json!({"epoch":epoch,"revision":revision,"reset":self.reset,"mammon":mammon});
        self.players.append(&mut self.bots);
        if self.reset {
            result["actors"] = Value::Array(self.players);
        } else {
            result["upserts"] = Value::Array(self.players);
            result["removals"] = json!(self.removals);
        }
        result
    }
}

// The external path handles players, fixture publications and idle merchants.
// Discard non-map fields before comparing. A party's details still participate.
fn external(raw: &Value, kind: &'static str) -> Option<(Key, Value)> {
    let id = raw["id"].as_i64().filter(|v| *v > 0)?;
    let mut v = json!({"id":id,"kind":kind});
    for field in views::PROJECTION_FIELDS {
        if !matches!(
            field,
            "updatedAt" | "blockers" | "id" | "online" | "staticService"
        ) {
            v[field] = raw[field].clone();
        }
    }
    v["blockers"] = if raw["blockers"]
        .as_array()
        .is_some_and(|a| a.iter().any(|b| b == "dead"))
    {
        json!(["dead"])
    } else {
        json!([])
    };
    if kind == "player" {
        for field in ["phase", "mode", "role"] {
            v[field] = json!("player")
        }
        v["online"] = json!(raw["online"] == true);
    } else {
        v["staticService"] = json!(raw["staticService"] == true);
    }
    Some((Key { kind, id }, v))
}

impl History {
    fn select(&mut self, live: &ObserverLive, now: u64, since: Option<u64>) -> Selection {
        let revision = live.revision;
        let fresh = self.revisions.back() != Some(&revision);
        if fresh {
            self.revisions.push_back(revision);
            // A client can apply the last 256 transitions from their base.
            if self.revisions.len() > MAX_HISTORY + 1 {
                self.revisions.pop_front();
                let floor = self.revisions[0];
                self.removed.retain(|_, rev| *rev > floor);
            }
        }
        let since = since.filter(|r| *r > 0 && self.revisions.contains(r));
        let mut out = Selection {
            reset: since.is_none(),
            ..Selection::default()
        };
        let include = |entry: &Entry| since.is_none_or(|r| entry.change > r);
        let at = if live.updated_at_ms > 0 {
            live.updated_at_ms
        } else {
            now
        };
        for (slot, row) in live.bot_rows.iter().enumerate() {
            let key = Key {
                kind: "bot",
                id: row.id,
            };
            let entry = self.current.entry(key).or_insert_with(|| Entry {
                seen: revision,
                change: revision,
                at,
                source: Source::Native(slot),
            });
            if entry.seen != revision {
                // Rows can move, and a leader can change name or levels while
                // a stationary follower has no local changes.
                let equal = match entry.source {
                    Source::Native(i) => self
                        .rows
                        .get(i)
                        .is_some_and(|old| old.map(&self.rows) == row.map(&live.bot_rows)),
                    Source::External(_) => false,
                };
                if !equal {
                    entry.change = revision;
                    entry.at = at
                }
                entry.source = Source::Native(slot);
                entry.seen = revision;
            }
            if fresh {
                self.removed.remove(&key);
            }
            if include(entry) {
                out.bots.push((slot, entry.at))
            }
        }

        let fallback;
        let other = if !live.bot_rows.is_empty() {
            &[][..]
        } else if live.bots.is_empty() && live.bots_enabled {
            fallback = views::effective_bots(live, now);
            &fallback[..]
        } else {
            &live.bots[..]
        };
        for (kind, actors) in [("bot", other), ("player", &live.players[..])] {
            for raw in actors {
                let Some((key, v)) = external(raw, kind) else {
                    continue;
                };
                let time = raw["updatedAt"].as_u64().unwrap_or(at);
                let entry = self.current.entry(key).or_insert_with(|| Entry {
                    seen: revision,
                    change: revision,
                    at: time,
                    source: Source::External(Box::new(v.clone())),
                });
                if entry.seen != revision {
                    if !matches!(&entry.source,Source::External(old) if **old==v) {
                        entry.change = revision;
                        entry.at = time;
                        entry.source = Source::External(Box::new(v.clone()));
                    }
                    entry.seen = revision;
                }
                self.removed.remove(&key);
                if include(entry) {
                    out.external.push((key, v, entry.at));
                }
            }
        }
        if fresh {
            self.current.retain(|key, entry| {
                if entry.seen == revision {
                    return true;
                }
                self.removed.insert(*key, revision);
                false
            });
            if self.removed.len() > self.current.len().saturating_mul(2).max(65536) {
                self.removed.clear();
                self.revisions.clear();
                self.revisions.push_back(revision);
                // Rebuild the selection, including unchanged actors.
                return self.select(live, now, None);
            }
        }
        if let Some(r) = since {
            out.removed.extend(
                self.removed
                    .iter()
                    .filter_map(|(&key, &removed)| (removed > r).then_some(key)),
            );
            out.removed.sort_unstable();
        }
        out
    }
}

impl ObserverShared {
    pub(super) fn map_batch(&self, live: &ObserverLive, now: u64, since: Option<u64>) -> Batch {
        let epoch = self.epoch_of(live);
        let (selection, previous) = {
            let mut h = self.map_history.lock().unwrap_or_else(|e| e.into_inner());
            // A delayed HTTP worker with an older snapshot cannot roll the
            // journal back. An idle static view at revision zero has no history.
            if live.revision == 0
                || h.revisions.back().is_some_and(|&last| {
                    last > live.revision || (last == live.revision && epoch != h.epoch)
                })
            {
                (History::default().select(live, now, None), None)
            } else {
                if h.epoch != epoch {
                    h.epoch = epoch;
                    h.revisions.clear();
                    h.current.clear();
                    h.removed.clear();
                }
                let selection = h.select(live, now, since);
                let previous = (!Arc::ptr_eq(&h.rows, &live.bot_rows))
                    .then(|| std::mem::replace(&mut h.rows, Arc::clone(&live.bot_rows)));
                (selection, previous)
            }
        };
        // Release the history lock before building any large JSON response.
        #[cfg(feature = "bots")]
        if let Some(rows) = previous {
            self.recycle_rows(rows);
        }
        #[cfg(not(feature = "bots"))]
        drop(previous);
        selection.expand(live, since.is_none())
    }
}

impl Selection {
    fn expand(self, live: &ObserverLive, bootstrap: bool) -> Batch {
        let mut out = Batch {
            bots: Vec::with_capacity(self.bots.len()),
            players: Vec::with_capacity(live.players.len()),
            removals: self.removed,
            reset: self.reset,
        };
        let encode = |mut v: Value, at: u64| {
            v["updatedAt"] = json!(at);
            if bootstrap {
                // Move strings and nested objects directly into row-v1.
                Value::Array(
                    views::PROJECTION_FIELDS
                        .iter()
                        .map(|&k| v[k].take())
                        .collect(),
                )
            } else {
                v
            }
        };
        for (slot, at) in self.bots {
            let row = &live.bot_rows[slot];
            out.bots.push(encode(json!(row.map(&live.bot_rows)), at));
        }
        for (key, value, at) in self.external {
            let actors = if key.kind == "bot" {
                &mut out.bots
            } else {
                &mut out.players
            };
            actors.push(encode(value, at));
        }
        out
    }
}
