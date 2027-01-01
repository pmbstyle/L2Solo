//! Per-item indexes share the same NPC price normalization and server
//! shop descriptions used by the regular economy. No world scan per request.
use super::super::routes::{Route, SCROLL};
use super::*;
use l2_items_core::eligibility::is_tradeable_item;

#[derive(Default)]
pub(in crate::game_server::bots::living_world::economy) struct Sources {
    // Short rows for the supplemental catalogue. Hundreds of NPCs can sell
    // the same item. Identical rows at one coordinate are interchangeable.
    npc: HashMap<u32, Vec<(u32, Point, i64)>>,
    names: std::sync::OnceLock<HashMap<u32, String>>,
}

impl Sources {
    pub(in crate::game_server::bots::living_world::economy) fn add(&mut self, q: Offer) {
        let row = (q.npc, q.at, q.price);
        let entries = self.npc.entry(q.id).or_default();
        if !entries.contains(&row) {
            entries.push(row)
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Quote {
    pub line: Offer,
    pub count: i64,
    pub source: Source,
    pub route: Route,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Source {
    Npc,
    City(usize),
    Counter,
}

impl Quote {
    pub fn cost(&self) -> i64 {
        self.count * self.line.price
    }
}

impl Suppliers {
    pub(in crate::game_server::bots::living_world::economy) fn local_goods(
        &self,
        id: u32,
    ) -> impl Iterator<Item = Offer> + '_ {
        self.quotes(id)
            .filter(|(origin, _)| *origin != Source::Counter)
            .map(|(_, q)| q)
    }

    fn quotes(&self, id: u32) -> impl Iterator<Item = (Source, Offer)> + '_ {
        let npc = self
            .delivery_catalog
            .npc
            .get(&id)
            .into_iter()
            .flatten()
            .map(move |&(npc, at, price)| {
                (
                    Source::Npc,
                    Offer {
                        id,
                        npc,
                        supplier: None,
                        counter: None,
                        at,
                        price,
                        available: i64::MAX,
                    },
                )
            });
        let stores = self.public.iter().enumerate().filter_map(move |(i, shop)| {
            let spec = shop.spec;
            if spec.store_type != 1 {
                return None;
            }
            let row = shop
                .lines
                .iter()
                .find(|row| row.self_id == id && row.enchant == 0)?;
            Some((
                Source::City(i),
                Offer {
                    id,
                    npc: 0,
                    supplier: None,
                    counter: None,
                    at: (spec.loc_x, spec.loc_y, spec.loc_z),
                    price: row.price,
                    available: row.count,
                },
            ))
        });
        let board = self
            .workshops
            .offers(id)
            .iter()
            .copied()
            .filter(|q| q.supplier.is_some() && q.counter.is_some())
            .map(|q| (Source::Counter, q));
        npc.chain(stores).chain(board)
    }

    pub(super) fn shop_for(
        &self,
        w: &LoadedWorldData,
        b: &BotState,
        item: u32,
        count: i64,
    ) -> Result<Quote, Failure> {
        let wire = w.item_wire.get(&item).ok_or(Failure::Unknown)?;
        let kind = w.static_world.get_item_meta(item).map(|m| m.kind.as_str());
        if item == 57
            || !is_tradeable_item(item, 1, false, i32::from(wire.class2), kind, false)
            || kind.is_some_and(|k| k.ends_with(".Quest"))
            || !gifts::transferable(b, item, None)
            || crate::game_server::olympiad::is_hero_weapon_untradeable(item)
            || crate::game_server::olympiad::is_hero_circlet(item)
            || crate::game_server::olympiad::is_noblesse_tiara(item)
        {
            return Err(Failure::Unknown);
        }
        if !(1..=5000).contains(&count) || (!wire.stackable && count != 1) {
            return Err(Failure::Count);
        }
        if ammo::capacity(w, b, item, count) < count {
            return Err(Failure::Full);
        }
        let start = (b.loc_x, b.loc_y, b.loc_z);
        let scroll = b.spare(SCROLL) > 0 && gifts::transferable(b, SCROLL, None);
        let mut failure = Failure::Unknown;
        let mut best = None;
        let mut key = None;
        for (source, line) in self.quotes(item) {
            if line.available < count || line.price <= 0 || line.supplier == Some(b.id) {
                continue;
            }
            let Some(total) = line.price.checked_mul(count) else {
                continue;
            };
            let Some(route) = Route::town(b, start, line.at, scroll) else {
                continue;
            };
            let money = if source == Source::Counter {
                self.order_budget(b).unwrap_or(0)
            } else {
                b.adena
            };
            if money.saturating_sub(route.fee()) < total {
                failure = Failure::Money;
                continue;
            }
            let score = (
                total.saturating_add(route.fee()),
                route.duration,
                line.price,
                line.npc,
                line.supplier,
                line.at,
            );
            if key.is_none_or(|k| score < k) {
                key = Some(score);
                best = Some(Quote {
                    line,
                    source,
                    count,
                    route,
                });
            }
        }
        best.ok_or(failure)
    }

    fn still_listed(&self, q: Quote) -> bool {
        let line = q.line;
        self.quotes(line.id).any(|(source, c)| {
            source == q.source
                && c.at == line.at
                && c.npc == line.npc
                && c.supplier == line.supplier
                && c.counter == line.counter
                && c.price == line.price
                && c.available >= q.count
        })
    }
}

impl LivingWorld {
    pub(super) fn buy_requested(
        &mut self,
        w: &LoadedWorldData,
        db: &Mutex<WorldStore>,
        slot: usize,
        q: Quote,
        at: i64,
    ) -> bool {
        let b = &self.bots[slot];
        let id = b.id;
        let item = q.line.id;

        if b.dead
            || !b.fetching()
            || !self.suppliers.still_listed(q)
            || !gifts::transferable(b, item, None)
            || quantity(w, b, item, q.line.price, q.count) != q.count
        {
            return false;
        }
        if q.source == Source::Counter {
            let Some(mut order) = q.line.order() else {
                return false;
            };
            order.units = Some(q.count);
            if self.suppliers.order_budget(b).unwrap_or(0) < q.cost()
                || self.trade_at_counter(w, db, slot, order, at) != Some(q.count)
            {
                return false;
            }
        } else {
            let got = purchase(w, &mut self.bots[slot], &mut self.work, q.line, q.count);
            debug_assert_eq!(got, q.count);
        }
        self.link_snapshot(id);
        true
    }
}

// Match MarketOpportunity.resolveSupplyItem. Unqualified "shots" must
// never silently choose a grade or a blessed variant.
fn normalize(raw: &str) -> String {
    let lower = raw
        .to_ascii_lowercase()
        .replace("soulshots", "soulshot")
        .replace("spiritshots", "spiritshot")
        .replace("nograde", "no_grade");
    let words: Vec<_> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if let [left, right, family @ ..] = words.as_slice() {
        let grade = if *right == "grade" && (*left == "no" || left.len() == 1) {
            Some(left)
        } else if *left == "grade" && right.len() == 1 {
            Some(right)
        } else {
            None
        };
        if let Some(grade) = grade
            && matches!(
                family,
                ["soulshot"] | ["spiritshot"] | ["blessed", "spiritshot"]
            )
        {
            return format!("{}_{grade}_grade", family.join("_"));
        }
    }
    words.join("_")
}

impl Suppliers {
    pub(super) fn named_supply(&self, w: &LoadedWorldData, raw: &str) -> Option<u32> {
        let key = normalize(raw);
        if key.is_empty() {
            return None;
        }
        // A name request is rare. Defer building this small directory until
        // needed, and visit only listed IDs for the changing part of the board.
        let directory = self.delivery_catalog.names.get_or_init(|| {
            self.delivery_catalog
                .npc
                .keys()
                .copied()
                .chain(
                    self.public
                        .iter()
                        .filter(|s| s.spec.store_type == 1)
                        .flat_map(|s| s.lines.iter().map(|q| q.self_id)),
                )
                .filter_map(|id| Some((id, normalize(&w.item_wire.get(&id)?.name))))
                .collect()
        });
        let mut choice = None;
        let mut exact = false;
        let mut ambiguous = false;
        let mut consider = |id, name: &str| {
            if name.is_empty() {
                return;
            }
            if name == key {
                if !exact {
                    choice = Some(id);
                    exact = true;
                    ambiguous = false
                } else if choice != Some(id) {
                    ambiguous = true
                }
            } else if !exact && (name.contains(&key) || key.contains(name)) {
                if choice.is_some_and(|old| old != id) {
                    ambiguous = true
                }
                choice = Some(id);
            }
        };
        for (&id, name) in directory {
            consider(id, name);
        }
        for (&id, lines) in &self.workshops.by_item {
            if !directory.contains_key(&id)
                && lines.iter().any(|q| q.counter.is_some())
                && let Some(wire) = w.item_wire.get(&id)
            {
                consider(id, &normalize(&wire.name));
            }
        }
        choice.filter(|_| !ambiguous)
    }
}
#[test]
fn item_aliases_keep_grade_and_family() {
    assert_eq!(
        normalize("D-grade soulshots"),
        normalize("Soulshot: D-Grade")
    );
    assert_eq!(
        normalize("grade A Blessed Spiritshots"),
        normalize("Blessed Spiritshot (A-Grade)")
    );
    assert_eq!(
        normalize("nograde spiritshots"),
        normalize("Spiritshot: No Grade")
    );
    assert_ne!(
        normalize("A-grade blessed spiritshot"),
        normalize("A-grade spiritshots")
    );
}
