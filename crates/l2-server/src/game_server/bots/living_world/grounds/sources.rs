//! Shared ordinary hunting sources. Build once per world, with one row
//! per species, floor and drop kind. Aliases of an old spawn are not
//! extra rolls. Clan orders compare species, personal hunts compare camps.
use super::*;
use l2_bot_party_core::pop_planning_ext::{CampRow, craft_party_merge_sort_camps};
use l2_planner_core::{KIND_DROP, KIND_SPOIL, RatesConfig, eval_drop_yield_world};

mod equipment;

const PAGE: usize = 32;
const RETAINED: usize = 256;
const CAMPS: u32 = 4;

#[derive(Clone, Copy)]
pub(in crate::game_server::bots::living_world) struct Source {
    pub spot: usize,
    pub kind: u8,
    first: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    item: u32,
    level: i32,
    spoiler: bool,
    lower: i32,
}

struct Page {
    key: Key,
    rows: Arc<[CampRow]>,
    cursor: usize,
}
#[derive(Default)]
pub(in crate::game_server::bots::living_world) struct Sites {
    items: HashMap<u32, Vec<Source>>,
    fields: HashMap<usize, usize>,
    gear: equipment::Equipment,
    pages: std::collections::VecDeque<Page>,
    pub rates: RateProfile,
}
impl Sites {
    pub fn build(w: &LoadedWorldData, spots: &[BotSpot], rates: RateProfile) -> Self {
        let mut index = Self {
            rates,
            ..Default::default()
        };
        let mut seen = HashSet::new();
        let mut species = HashSet::new();
        for (i, spot) in spots.iter().enumerate() {
            let field = spot.habitat.field;
            if field > 0 {
                index.fields.entry(field).or_insert(i);
                if !seen.insert((field, spot.npc_id)) {
                    continue;
                }
            }
            let first = species.insert(spot.npc_id);
            let Some(r) = w.static_world.get_reward(spot.npc_id) else {
                continue;
            };
            for (kind, groups) in [(KIND_DROP, &r.rewards), (KIND_SPOIL, &r.spoils)] {
                for g in groups.iter().filter(|g| !g.epic && g.overall > 0.) {
                    for row in &g.items {
                        if matches!(row.item_id, 0 | 57) || row.max == 0 || row.chance <= 0. {
                            continue;
                        }
                        let entries = index.items.entry(row.item_id).or_default();
                        if entries
                            .last()
                            .is_none_or(|prev| prev.spot != i || prev.kind != kind)
                        {
                            entries.push(Source {
                                spot: i,
                                kind,
                                first,
                            });
                        }
                    }
                }
            }
        }
        index.gear = equipment::Equipment::build(w, &index, spots);
        index
    }

    pub fn species(&self, item: u32) -> impl Iterator<Item = &Source> {
        self.items
            .get(&item)
            .into_iter()
            .flatten()
            .filter(|s| s.first)
    }

    /// A saved objective points to a particular species and floor. The
    /// four best camps are a search result, not the set of legal routes.
    /// Check the actual reward even if the recommendation page was evicted
    /// or a better camp appeared while the hunters were assembling.
    pub fn direct_source(
        &self,
        w: &LoadedWorldData,
        s: &BotSpot,
        b: &BotState,
        item: u32,
        kind: &str,
    ) -> bool {
        let kind = match kind {
            "drop" => KIND_DROP,
            "spoil" => KIND_SPOIL,
            _ => return false,
        };
        let Some(reward) = w.static_world.get_reward(s.npc_id) else {
            return false;
        };
        let groups = if kind == KIND_SPOIL {
            &reward.spoils
        } else {
            &reward.rewards
        };
        if !groups.iter().any(|g| {
            !g.epic
                && g.overall > 0.
                && g.items
                    .iter()
                    .any(|r| r.item_id == item && r.max > 0 && r.chance > 0.)
        }) {
            return false;
        }
        let key = Key {
            item,
            level: b.level,
            spoiler: kind == KIND_SPOIL && b.spoiler(w).is_some(),
            lower: -7,
        };
        self.camp_rate(w, s, kind, key).is_some()
    }

    fn camp_rate(&self, w: &LoadedWorldData, s: &BotSpot, kind: u8, key: Key) -> Option<f64> {
        let Key {
            item,
            level,
            spoiler,
            lower,
        } = key;
        let r = self.rates;
        let rates = RatesConfig {
            drop: r.drop,
            spoil: r.spoil,
            epic_drop: r.epic_drop,
            adena: r.adena,
        };
        if kind == KIND_SPOIL && !spoiler
            || s.npc_level < f64::from(level + lower)
            || s.npc_level > f64::from(level + 4)
            || s.habitat.field > 0 && s.habitat.production <= 0.
        {
            return None;
        }
        let reward = w.static_world.get_reward(s.npc_id)?;
        let amount = eval_drop_yield_world(reward, item, kind, s.npc_level, level.into(), rates)
            .expected_yield;
        let rate =
            amount * f64::from(s.habitat.species.max(1)) / f64::from(s.habitat.density.max(1));
        if !rate.is_finite() || rate <= 0. {
            return None;
        }

        Some(rate)
    }

    /// One bounded page per call, including a negative lookup. Unlike the
    /// JS forecast cache, these entries only store spawn facts. Never share a
    /// party decision or the result of a profile check between characters.
    pub fn camps(
        &mut self,
        w: &LoadedWorldData,
        spots: &[BotSpot],
        item: u32,
        level: i32,
        spoiler: bool,
    ) -> (Arc<[CampRow]>, bool) {
        self.camps_above(w, spots, item, level, spoiler, -15)
    }

    pub fn camps_above(
        &mut self,
        w: &LoadedWorldData,
        spots: &[BotSpot],
        item: u32,
        level: i32,
        spoiler: bool,
        lower: i32,
    ) -> (Arc<[CampRow]>, bool) {
        let Some(entries) = self.items.get(&item) else {
            return (Arc::default(), true);
        };
        let key = Key {
            item,
            level,
            spoiler,
            lower,
        };
        let mut page = self
            .pages
            .iter()
            .position(|p| p.key == key)
            .and_then(|i| self.pages.remove(i))
            .unwrap_or(Page {
                key,
                rows: Arc::default(),
                cursor: 0,
            });
        let end = (page.cursor + PAGE).min(entries.len());
        if page.cursor < end {
            let batch = entries[page.cursor..end]
                .iter()
                .filter_map(|source| {
                    let s = spots.get(source.spot)?;
                    let rate = self.camp_rate(w, s, source.kind, key)?;
                    let field = self
                        .fields
                        .get(&s.habitat.field)
                        .and_then(|&i| spots.get(i))
                        .unwrap_or(s);
                    Some(CampRow {
                        spot_id: field.key.clone(),
                        npc_id: s.npc_id.into(),
                        item_id: item.into(),
                        source_kind: if source.kind == KIND_SPOIL {
                            "spoil"
                        } else {
                            "drop"
                        }
                        .into(),
                        rate,
                        npc_level: s.npc_level,
                        forecast_known: false,
                    })
                })
                .collect::<Vec<_>>();
            page.rows = craft_party_merge_sort_camps(&page.rows, &batch, CAMPS).into();
            page.cursor = end;
        }
        let result = (Arc::clone(&page.rows), end == entries.len());
        if self.pages.len() >= RETAINED {
            self.pages.pop_front();
        }
        self.pages.push_back(page);
        result
    }
}
