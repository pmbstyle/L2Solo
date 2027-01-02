//! Stable jobs for the JS craft and trader seats. Use independent slots in
//! bot_pop so a server's configured actor limit and saved accounts stay intact.
use super::*;
use l2_bot_economy_core::craft_shop_enchant as craft;

#[derive(Debug, Clone, Copy)]
pub(in crate::game_server::bots::living_world) enum Service {
    Workshop(usize),
    Trader(usize),
}

#[derive(Default)]
pub(super) struct Stations {
    pub(super) recipes: Vec<craft::CraftRecipe>,
    pub(super) adena: f64,
}

impl Stations {
    pub(super) fn build(world: &LoadedWorldData, rates: &RateProfile) -> Self {
        let mut recipes: Vec<_> = world
            .recipes_by_id
            .values()
            .filter(|r| r.recipe_type == "dwarven" && r.product_count > 0 && r.level > 0)
            .filter_map(|r| {
                let id = u32::try_from(r.product_id).ok()?;
                let wire = world.item_wire.get(&id)?;
                let meta = world.static_world.get_item_meta(id);
                Some(craft::CraftRecipe {
                    recipe_id: r.recipe_id,
                    level: r.level.into(),
                    product_id: r.product_id,
                    product_count: r.product_count.into(),
                    mp_cost: r.mp_cost.into(),
                    success_rate: r.success_rate.into(),
                    product_price: wire.price,
                    product_kind: meta.map_or_else(String::new, |m| m.kind.clone()),
                    product_rank: meta.map_or_else(String::new, |m| m.rank.clone()),
                })
            })
            .collect();
        recipes.sort_unstable_by_key(|r| r.recipe_id);
        Self {
            recipes,
            adena: rates.adena,
        }
    }
}

impl Suppliers {
    pub(in crate::game_server::bots::living_world) fn service(
        &self,
        seq: u64,
        cap: u32,
    ) -> Option<Service> {
        // City windows use 0 mod 12. Start the separate service wave after
        // the first four groups so small groups can still form hunting parties.
        if seq % 12 != 6 || self.stations.recipes.is_empty() {
            return None;
        }
        let slot = usize::try_from(seq / 12).ok()?.checked_sub(4)?;
        if slot < craft::CRAFT_STATION_COUNT {
            (cap >= 40).then_some(Service::Workshop(slot))
        } else {
            let seat = slot - craft::CRAFT_STATION_COUNT;
            (seat < STATION_TRADER_SEATS.len() && !self.shots_disabled)
                .then_some(Service::Trader(seat))
        }
    }

    pub(in crate::game_server::bots::living_world) fn seat_service(
        &self,
        job: Service,
        b: &mut BotState,
        loc: Point,
        rank: i32,
        now: i64,
    ) {
        let (town, _) = job.place();
        b.activity_started_ms = now;
        town.clone_into(&mut b.town);
        town.clone_into(&mut b.home_region);
        town.clone_into(&mut b.current_region);
        (b.loc_x, b.loc_y, b.loc_z) = loc;
        (b.target_x, b.target_y, b.target_z) = loc;
        (b.spot_x, b.spot_y, b.spot_z) = loc;
        b.spot_id.clear();
        b.move_from = loc;
        b.move_progress_loc = loc;
        b.market_stock = Some(0);
        b.merchant_title = None;
        b.extra_stats.insert("generatedCold".into(), json!(false));
        b.extra_stats
            .insert("storeTown".into(), json!({"town":town}));
        match job {
            Service::Workshop(i) => {
                let state = craft::CraftShopState {
                    class_id: b.class_id as i32,
                    level: b.level,
                    craft_level: Some(f64::from(rank)),
                    craft_station_id: Some(craft::craft_station_at(i).id.into()),
                    ..Default::default()
                };
                let shop = craft::profile_for(&state, &self.stations.recipes, self.stations.adena);
                let lines = shop
                    .entries
                    .iter()
                    .filter(|r| r.price >= 1. && r.price <= i32::MAX as f64)
                    .map(|r| json!({"recipeId":r.recipe_id,"price":r.price as i64}))
                    .collect::<Vec<_>>();
                workshops::station(b, &lines);
                b.extra_stats
                    .insert("craftStationId".into(), json!(shop.station_id));
                b.extra_stats.insert(
                    "craftShop".into(),
                    json!({"open":!lines.is_empty(),
                    "stationId":shop.station_id,"title":shop.title,"town":town,"entries":lines,
                    "loc":{"locX":loc.0,"locY":loc.1,"locZ":loc.2}}),
                );
                "crafting".clone_into(&mut b.activity);
            }
            Service::Trader(slot) => {
                b.extra_stats
                    .insert("stationTrader".into(), json!({"slot":slot,"town":town}));
                b.extra_stats
                    .insert("shopTown".into(), json!({"town":town,"at":now}));
                "merchant".clone_into(&mut b.activity);
            }
        }
    }
}

impl Service {
    pub(in crate::game_server::bots::living_world) fn seed(self) -> (u32, i32) {
        match self {
            Self::Workshop(_) => (
                craft::STATION_CRAFTER_CLASS_ID as u32,
                craft::STATION_CRAFTER_LEVEL,
            ),
            Self::Trader(_) => (53, 19),
        }
    }

    pub(in crate::game_server::bots::living_world) fn place(self) -> (&'static str, Point) {
        match self {
            Self::Workshop(i) => {
                let p = craft::craft_station_at(i).loc;
                ("Giran", (p.loc_x, p.loc_y, p.loc_z))
            }
            Self::Trader(slot) => {
                let name = STATION_TRADER_SEATS[slot].town;
                let t = l2_bot_travel_core::travel_ways::TOWNS
                    .iter()
                    .find(|t| t.name == name)
                    .expect("C4 trader town");
                (name, (t.loc_x as i32, t.loc_y as i32, t.loc_z as i32))
            }
        }
    }
}

impl Suppliers {
    /// Rebuild station-owned titles, recipes and rate-dependent fees. Player
    /// and independent workshops keep their custom prices and placements.
    pub(in crate::game_server::bots::living_world) fn restore_station(&self, b: &mut BotState) {
        if b.activity != "crafting" || b.dead {
            return;
        }
        let Some(id) = b.extra_stats.get("craftStationId").and_then(Value::as_str) else {
            return;
        };
        let Some(slot) = craft::STATION_LAYOUT.iter().position(|st| st.id == id) else {
            return;
        };
        if !matches!(b.class_id, 56 | 57 | 118) {
            return;
        }
        let Some(profile) = &b.profile else { return };
        let rank = profile
            .kit
            .skills
            .iter()
            .find(|s| s.0 == 172)
            .map_or(0, |s| s.1);
        self.seat_service(
            Service::Workshop(slot),
            b,
            (b.loc_x, b.loc_y, b.loc_z),
            rank,
            b.activity_started_ms,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_server::tests::TempDirGuard;

    #[test]
    fn stations_match_the_js_catalog_and_refresh_only_server_owned_prices() {
        let dir = TempDirGuard::new("bot-craft-stations");
        let world = Arc::new(
            LoadedWorldData::load_from_dir(
                &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data"),
            )
            .unwrap(),
        );
        let mut db = WorldStore::open(&dir.path.join("world.sqlite")).unwrap().0;
        db.set_world_data(Arc::clone(&world));
        let store = Arc::new(Mutex::new(db));
        let reference: Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/bot-stations.json"
        )))
        .unwrap();
        let rank = |level| {
            crate::game_server::bots::training::eligible(&world, 57, level)
                .into_iter()
                .find(|s| s.self_id == 172)
                .unwrap()
                .level
        };
        assert_eq!((rank(69), rank(70)), (8, 9));
        let baseline = Suppliers::build(&world);
        let mut bots = Vec::new();
        let mut places = ShopPlacesRegistry::new();
        let count = craft::CRAFT_STATION_COUNT + STATION_TRADER_SEATS.len();
        for i in 0..count {
            let seq = 54 + 12 * i as u64;
            let b = create_bot(
                &world,
                &[],
                &HuntingSpots::default(),
                &mut store.lock().unwrap(),
                seq,
                "human",
                seq,
                Some(1),
                1000,
                78,
                Some(0),
                Some(&mut places),
                None,
                Some(&baseline),
                None,
                &mut Default::default(),
            )
            .unwrap();
            if i < craft::CRAFT_STATION_COUNT {
                let st = craft::craft_station_at(i);
                assert_eq!((b.race, b.class_id, b.level), (4, 57, 70));
                let shop = &b.extra_stats["craftShop"];
                assert_eq!(
                    json!([
                        shop["stationId"],
                        shop["title"],
                        st.loc.loc_x,
                        st.loc.loc_y,
                        st.loc.loc_z
                    ]),
                    reference["stations"][i]
                );
                assert_eq!(b.activity, "crafting");
            } else {
                let seat = &STATION_TRADER_SEATS[i - craft::CRAFT_STATION_COUNT];
                assert_eq!((b.race, b.class_id, b.level), (4, 53, 19));
                assert_eq!(
                    b.extra_stats["stationTrader"],
                    json!({"slot":seat.slot,"town":seat.town})
                );
                assert_eq!(b.town, seat.town);
                assert_eq!(b.activity, "merchant");
            }
            bots.push(b);
        }
        assert!(baseline.service(54 + 12 * count as u64, 78).is_none());
        let mut differences = Vec::new();
        for p in reference["profiles"].as_array().unwrap() {
            let k = p["scale"].as_f64().unwrap();
            let suppliers = Suppliers::for_rates(
                &world,
                &RateProfile {
                    adena: k,
                    exp: k,
                    drop: k,
                    ..Default::default()
                },
            );
            for (i, b) in bots.iter_mut().take(craft::CRAFT_STATION_COUNT).enumerate() {
                if k != 1. {
                    suppliers.restore_station(b);
                }
                let shop = &b.extra_stats["craftShop"];
                let actual = shop["entries"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|r| json!([r["recipeId"], r["price"]]))
                    .collect::<Vec<_>>();
                let expected = p["entries"][i].as_array().unwrap();
                if actual != *expected {
                    differences.push(format!(
                        "{} x{k} {:?} expected {:?}",
                        shop["stationId"],
                        json!(actual).to_string(),
                        json!(expected).to_string()
                    ));
                }
            }
        }
        assert!(
            differences.is_empty(),
            "{} mismatches. {:?}",
            differences.len(),
            differences.iter().take(4).collect::<Vec<_>>()
        );
    }
}
