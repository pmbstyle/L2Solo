//! Static NPC stock, grouped once by item. Compute suitability once per
//! item and quote a gatekeeper route only once per destination per review.
use super::*;

#[derive(Default)]
pub(in crate::game_server::bots::living_world::economy) struct Index {
    stock: Vec<Vec<Offer>>,
    weapons: Vec<usize>,
    first_d: Option<i64>,
}

impl Index {
    pub(in crate::game_server::bots::living_world::economy) fn build(
        world: &LoadedWorldData,
        towns: &HashMap<&'static str, Town>,
    ) -> Self {
        let mut items = HashMap::<u32, Vec<Offer>>::new();
        for q in towns.values().flat_map(|t| &t.gear) {
            items.entry(q.id).or_default().push(*q);
        }
        let mut stock: Vec<_> = items.into_values().collect();
        for offers in &mut stock {
            offers.sort_unstable_by_key(|q| (q.price, q.npc, q.at));
        }
        stock.sort_unstable_by_key(|v| (v[0].price, v[0].id));
        let mut weapons = Vec::new();
        let mut first_d = None;
        for (i, row) in stock.iter().enumerate() {
            let q = row[0];
            if world
                .item_wire
                .get(&q.id)
                .is_some_and(|v| matches!(v.slot as i32, SLOT_WEAPON | SLOT_DUAL))
            {
                weapons.push(i);
                if is_d(world, q.id) {
                    first_d.get_or_insert(q.price);
                }
            }
        }
        Self {
            stock,
            weapons,
            first_d,
        }
    }

    pub(super) fn weapons(&self, limit: i64) -> impl Iterator<Item = &[Offer]> {
        self.weapons
            .iter()
            .map(|&i| self.stock[i].as_slice())
            .take_while(move |row| row[0].price <= limit)
    }

    pub(super) fn offers(&self, limit: i64) -> impl Iterator<Item = &[Offer]> {
        self.stock
            .iter()
            .map(Vec::as_slice)
            .take_while(move |row| row[0].price <= limit)
    }

    pub(super) fn affordable_d(&self, funds: i64) -> bool {
        self.first_d.is_some_and(|price| funds >= price)
    }
}

pub(super) fn is_d(w: &LoadedWorldData, id: u32) -> bool {
    w.static_world
        .get_item_meta(id)
        .is_some_and(|m| shots::normalize_rank(&m.rank) == "d")
}

#[derive(Default)]
pub(super) struct Quotes(HashMap<Point, Option<routes::Route>>);

impl Quotes {
    pub(super) fn route(&mut self, b: &BotState, at: Point) -> Option<routes::Route> {
        *self.0.entry(at).or_insert_with(|| {
            routes::Route::town(
                b,
                (b.loc_x, b.loc_y, b.loc_z),
                at,
                b.spare(routes::SCROLL) > 0,
            )
        })
    }

    // A purchase within the wallet beats saving. For the same item take the
    // fastest funded route, or keep the least expensive goal for later.
    pub(super) fn best(
        &mut self,
        b: &BotState,
        row: &[Offer],
        free: i64,
        limit: i64,
    ) -> Option<(Offer, routes::Route)> {
        row.iter()
            .take_while(|q| q.price <= limit)
            .filter_map(|&q| {
                if q.available <= 0 || q.price <= 0 {
                    return None;
                }
                let route = self.route(b, q.at)?;
                let cost = q.price.saturating_add(route.fee());
                if cost > limit {
                    return None;
                }
                let key = if cost <= free {
                    (false, route.duration, cost)
                } else {
                    (true, cost, route.duration)
                };
                Some((key, q, route))
            })
            .min_by_key(|v| v.0)
            .map(|(_, q, route)| (q, route))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choose_a_funded_route_before_saving_then_prefer_a_faster_visit() {
        let (_dir, _store, living, offer) = trips::tests::new_hunter();
        let b = &living.bots[0];
        let mut routes = Quotes::default();
        let near = (b.loc_x, b.loc_y, b.loc_z);
        let far = if b.loc_x < 0 {
            (83400, 147900, -3400)
        } else {
            (-12787, 122779, -3112)
        };
        let fee = routes.route(b, far).unwrap().fee();
        assert!(fee > 0);
        let rows = [
            Offer {
                at: far,
                price: 1000,
                ..offer
            },
            Offer {
                at: near,
                price: 2000 + fee,
                ..offer
            },
        ];
        let pick =
            |routes: &mut Quotes, free| routes.best(b, &rows, free, 10000 + fee).unwrap().0.at;
        assert_eq!(pick(&mut routes, 1000), far);
        assert_eq!(pick(&mut routes, 1000 + fee), far);
        assert_eq!(pick(&mut routes, 2000 + fee), near);
        assert!(routes.best(b, &rows, 1000, 1000).is_none());
    }
}
