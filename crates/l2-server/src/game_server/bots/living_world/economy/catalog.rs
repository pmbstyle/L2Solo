//! Build prices once, with two distinct views. A client can only open
//! public lines. Supplier stock goes through the class/seat-gated engine.
use super::*;
use l2_bot_economy_core::{
    merchant_stock as stock,
    price_anchor::{self, Grade},
};
use l2_bot_ops_core::merchant_stores as city;

pub(in crate::game_server::bots::living_world) struct PublicStore {
    pub spec: &'static city::StaticStoreSpec,
    pub lines: Vec<NewAfkTradeLineSpec>,
}

fn city_stores() -> Vec<stock::MerchantStoreConfig> {
    city::build_all_stores(
        stock::COST_RATE,
        city::DEFAULT_SUPPLIER_CLASSES,
        city::DEFAULT_SPOILER_CLASSES,
        |town| city::default_trader_grades(town).to_vec(),
    )
    .into_iter()
    .map(|s| stock::MerchantStoreConfig {
        source_name: s.name.into(),
        store_type: s.store_type,
        town: Some(s.town.into()),
        loc_x: s.loc_x.into(),
        loc_y: s.loc_y.into(),
        loc_z: s.loc_z.into(),
        items: s
            .items
            .into_iter()
            .map(|i| stock::MerchantStoreLineConfig {
                self_id: i.self_id as u32,
                count: Some(i.count.into()),
                price: None,
                price_rate: i.price_rate,
                reserve: i.reserve.unwrap_or_default(),
                npc_rate: i.npc_rate,
                board_markup: i.board_markup,
                buyer_classes: i
                    .buyer_classes
                    .map(|v| v.into_iter().map(|id| id as u32).collect()),
                hourly_stock: i.hourly_stock.map(f64::from),
                buyer_role: i.buyer_role.map(String::from),
                consignment: i.consignment.unwrap_or_default(),
            })
            .collect(),
    })
    .collect()
}

pub(super) fn build(
    world: &LoadedWorldData,
    rates: &RateProfile,
    npc_prices: HashMap<u32, f64>,
) -> (stock::MerchantCatalogEngine, Vec<PublicStore>) {
    let prices = prices::Prices::load(rates);
    let stores = city_stores();
    let mut wanted = HashSet::new();
    let visible: Vec<Vec<_>> = stores
        .iter()
        .map(|s| {
            s.items
                .iter()
                .filter(|line| {
                    wanted.insert(line.self_id);
                    !line.reserve && !line.consignment
                })
                .cloned()
                .collect()
        })
        .collect();
    let mut recipes: Vec<_> = world
        .recipes_by_id
        .values()
        .filter(|r| r.recipe_type == "dwarven")
        .map(|r| {
            let ids: Vec<_> = r.materials.iter().map(|m| m.self_id as u32).collect();
            wanted.extend(ids.iter().copied());
            wanted.insert(r.product_id as u32);
            stock::RecipeCatalogEntry {
                product_id: r.product_id as u32,
                is_dwarven: true,
                level: r.level.into(),
                allowed: true,
                material_ids: ids,
            }
        })
        .collect();
    recipes.sort_unstable_by(|a, b| {
        (a.product_id, a.level as i32, &a.material_ids).cmp(&(
            b.product_id,
            b.level as i32,
            &b.material_ids,
        ))
    });
    let mut items = Vec::with_capacity(wanted.len());
    let mut anchors = HashMap::new();
    let mut shots = HashMap::new();
    for id in wanted {
        let Some(w) = world.item_wire.get(&id) else {
            continue;
        };
        let meta = world.static_world.get_item_meta(id);
        let kind = meta.map_or("", |m| m.kind.as_str());
        let rank = meta.map_or("", |m| m.rank.as_str());
        if stock::is_graded_shot(id) && w.stackable && w.price > 0. {
            shots.insert(id, prices.shot(id, w.price));
        } else if stock::gear_slot_of(rank, kind, w.slot).is_some() && w.price > 0. {
            let crystal = Grade::from_rank_trimmed(rank)
                .and_then(Grade::crystal_id)
                .and_then(|id| world.item_wire.get(&(id as u32)))
                .map(|i| i.price);
            let gross = price_anchor::compute_gross_crystal_value(
                kind,
                rank,
                world.static_world.get_item(id).map(|i| i.cristals.into()),
                crystal,
            );
            anchors.insert(id, prices.equipment(rank, w.price, gross));
        }
        items.push(stock::ItemCatalogEntry {
            self_id: id,
            name: w.name.clone(),
            base_price: w.price,
            mass: w.mass,
            slot: w.slot,
            kind: kind.into(),
            rank: rank.into(),
        });
    }
    let mut engine = stock::MerchantCatalogEngine::new();
    engine.load_all(
        stores,
        items,
        stock::RateProfile {
            adena: rates.adena,
            exp: rates.exp,
            supply_scale: rates.drop / 50.,
        },
        false,
        anchors,
        shots,
        npc_prices,
        recipes,
        None,
    );
    let public = city::STATIC_STORES
        .iter()
        .zip(visible)
        .map(|(spec, rows)| {
            let lines = rows
                .iter()
                .filter_map(|i| {
                    let id = i.self_id;
                    let item = world.item_wire.get(&id)?;
                    let q = engine.bot_price_for(spec.store_type, i);
                    if !(1.0..=f64::from(i32::MAX)).contains(&q) || matches!(id, 57 | 5789 | 5790) {
                        return None;
                    }
                    Some(NewAfkTradeLineSpec {
                        self_id: id,
                        count: i.count? as i64,
                        price: q as i64,
                        name: item.name.clone(),
                        slot: item.slot as i32,
                        enchant: 0,
                        stackable: item.stackable,
                    })
                })
                .collect();
            PublicStore { spec, lines }
        })
        .collect();
    (engine, public)
}

impl Suppliers {
    // Reserve existing merchant seats. A shop counts towards the population cap.
    pub(in crate::game_server::bots::living_world) fn city_seat(
        &self,
        seq: u64,
    ) -> Option<&PublicStore> {
        if !seq.is_multiple_of(12) {
            return None;
        }
        self.public
            .get((seq / 12) as usize)
            .filter(|s| !s.lines.is_empty() && !(self.buyers_disabled && s.spec.store_type == 3))
    }

    pub(in crate::game_server::bots::living_world) fn restore_city(&self, b: &mut BotState) {
        let Some(name) = b
            .extra_stats
            .get("nativeCityStore")
            .and_then(|v| v["name"].as_str())
        else {
            return;
        };
        b.merchant_title = None;
        b.market_stock = Some(0);
        if let Some(shop) = self
            .public
            .iter()
            .find(|s| s.spec.name == name && !(self.buyers_disabled && s.spec.store_type == 3))
        {
            shop.attach(b);
        }
    }
}

impl PublicStore {
    pub(in crate::game_server::bots::living_world) fn seat(
        &self,
        b: &mut BotState,
        loc: Option<Point>,
    ) {
        let s = self.spec;
        b.extra_stats.insert(
            "nativeCityStore".into(),
            json!({"name":s.name,"side":s.store_type,"remaining":{},"revision":1}),
        );
        b.extra_stats
            .insert("storeTown".into(), json!({"town":s.town}));
        b.activity = "merchant".into();
        b.town = s.town.into();
        b.current_region = s.town.into();
        b.market_stock = Some(0);
        let at = loc.unwrap_or((s.loc_x, s.loc_y, s.loc_z));
        (b.loc_x, b.loc_y, b.loc_z) = at;
        (b.target_x, b.target_y, b.target_z) = at;
        (b.spot_x, b.spot_y, b.spot_z) = at;
        b.move_from = at;
        b.move_progress_loc = b.move_from;
        self.attach(b);
    }

    fn attach(&self, b: &mut BotState) {
        let Some(state) = b.extra_stats.get("nativeCityStore") else {
            return;
        };
        let Some(revision) = state["revision"].as_u64().filter(|v| *v > 0) else {
            return;
        };
        if state["side"].as_i64() != Some(self.spec.store_type.into())
            || !state["remaining"].is_object()
        {
            return;
        }
        let lines: Vec<_> = self
            .lines
            .iter()
            .map(|line| {
                let count = state["remaining"]
                    .get(line.self_id.to_string())
                    .map_or(line.count, |v| {
                        v.as_i64().unwrap_or_default().clamp(0, line.count)
                    });
                AfkTradeLineRow {
                    id: i64::from(line.self_id),
                    shop_id: 0,
                    source_object_id: None,
                    self_id: line.self_id,
                    name: line.name.clone(),
                    count,
                    initial_count: line.count,
                    price: line.price,
                    enchant: 0,
                    slot: line.slot,
                    stackable: line.stackable,
                }
            })
            .collect();
        if lines.iter().any(|l| l.count > 0) {
            b.merchant_title = Some(self.spec.title.into());
            b.afk_shop = Some(AfkBotShop {
                city: Some(self.spec.name),
                shop_id: 0,
                store_type: self.spec.store_type as u8,
                title: self.spec.title.into(),
                package_sale: false,
                escrow_adena: 0,
                revision,
                lines,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn city_trade_persists_quota_and_inventory_or_rolls_back_both() {
        use crate::game_server::tests::TempDirGuard;
        use crate::persistence::city::{Basket, CityTrade};
        let dir = TempDirGuard::new("city-roundtrip");
        let sql = dir.path.join("world.sqlite");
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let w = Arc::new(LoadedWorldData::load_from_dir(&data).unwrap());
        let mut st = WorldStore::open(&sql).unwrap().0;
        st.set_world_data(std::sync::Arc::clone(&w));
        let db = Arc::new(Mutex::new(st));
        let mut suppliers = Suppliers::build(&w);
        let mut seats = ShopPlacesRegistry::new();
        let mut make = |seq| {
            create_bot(
                &w,
                &[],
                &HuntingSpots::default(),
                &mut db.lock().unwrap(),
                seq,
                "human",
                seq,
                Some(5),
                1000,
                78,
                Some(0),
                Some(&mut seats),
                None,
                Some(&suppliers),
                None,
                &mut Default::default(),
            )
            .unwrap()
        };
        let seller = make(0);
        let buyer = make(24);
        let hidden = make(456);
        let window = hidden.afk_shop.as_ref().unwrap();
        assert_eq!(window.city, Some("Squeesh"));
        assert_eq!(
            window.lines.iter().map(|l| l.self_id).collect::<Vec<_>>(),
            [1464, 2511, 3949]
        );
        let conn = rusqlite::Connection::open(&sql).unwrap();
        conn.execute_batch("INSERT INTO accounts (username,password) VALUES ('cityguest','pw');
            INSERT INTO characters (username,name,level,classId,race,sex,face,hair,hairColor,locX,locY,locZ,hp,maxHp,mp,maxMp,exp,sp)
            VALUES ('cityguest','Guest',5,0,0,0,0,0,0,0,0,0,100,100,100,100,0,0);").unwrap();
        let player = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO items (characterId,selfId,name,amount) VALUES (?1,57,'Adena',12000)",
            [player],
        )
        .unwrap();
        let amt = |id: u32| {
            conn.query_row(
                "SELECT COALESCE(SUM(amount),0) FROM items WHERE characterId=?1 AND selfId=?2",
                rusqlite::params![player, id],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
        };
        let offer = seller.afk_shop.as_ref().unwrap();
        let line = offer.lines.iter().find(|l| l.self_id == 1864).unwrap();
        let pay = |total| {
            db.lock().unwrap().settle_city_trade(
                CityTrade {
                    player,
                    merchant: seller.id,
                    name: offer.city.unwrap(),
                    revision: 1,
                    lines: &offer.lines,
                    debits: &[(line.id, 2)],
                    total,
                    now: 2000,
                },
                Basket::Buy,
            )
        };
        assert!(pay(line.price * 2 - 1).is_err());
        assert_eq!((amt(57), amt(1864)), (12000, 0));
        let receipt = pay(line.price * 2).unwrap();
        assert_eq!(receipt["remaining"]["1864"], line.count - 2);
        assert!(pay(line.price * 2).is_err(), "reused quote");
        assert_eq!((amt(57), amt(1864)), (12000 - 2 * line.price, 2));

        let wanted = buyer.afk_shop.as_ref().unwrap();
        let bid = wanted.lines.iter().find(|l| l.self_id == 1864).unwrap();
        let object = conn
            .query_row(
                "SELECT id FROM items WHERE characterId=?1 AND selfId=1864",
                [player],
                |r| r.get::<_, i64>(0),
            )
            .unwrap();
        let sell = |id| {
            db.lock().unwrap().settle_city_trade(
                CityTrade {
                    player,
                    merchant: buyer.id,
                    name: wanted.city.unwrap(),
                    revision: 1,
                    lines: &wanted.lines,
                    debits: &[(bid.id, 1)],
                    total: bid.price,
                    now: 3000,
                },
                Basket::Sell(&[(id, 1864, 0, 1, true)]),
            )
        };
        assert!(sell(object - 1).is_err());
        assert_eq!(amt(1864), 2);
        assert_eq!(sell(object).unwrap()["remaining"]["1864"], bid.count - 1);
        assert!(sell(object).is_err());
        assert_eq!(
            (amt(57), amt(1864)),
            (12000 - 2 * line.price + bid.price, 1)
        );

        // The window must not issue spent stock a second time on restart.
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = true;
        let mut restored = LivingWorld::default();
        restored.initialize(&w, &cfg, &db, 4000);
        for (b, l, delta) in [(&buyer, bid, 1), (&seller, line, 2)] {
            let now = &restored.bots[restored.by_id[&b.id]];
            assert_eq!(now.adena, b.adena);
            let shop = now.afk_shop.as_ref().unwrap();
            assert_eq!(shop.revision, 2);
            assert_eq!(
                shop.lines.iter().find(|q| q.id == l.id).unwrap().count,
                l.count - delta
            );
        }
        suppliers.buyers_disabled = true;
        assert!(suppliers.city_seat(24).is_none());
        assert!(suppliers.city_seat(0).is_some());
    }

    #[test]
    fn public_windows_and_supplier_prices_match_js() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let world = LoadedWorldData::load_from_dir(&path.join("../../data")).unwrap();
        let fixture: Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/bot-merchants.json"
        )))
        .unwrap();
        let mut differences = Vec::new();
        for p in fixture["profiles"].as_array().unwrap() {
            let k = p["scale"].as_f64().unwrap();
            let s = Suppliers::for_rates(
                &world,
                &RateProfile {
                    exp: k,
                    adena: k,
                    drop: k,
                    ..Default::default()
                },
            );
            assert_eq!(s.public.len(), fixture["shops"].as_array().unwrap().len());
            for (i, shop) in s.public.iter().enumerate() {
                let r = shop.spec;
                let shape = shop
                    .lines
                    .iter()
                    .map(|l| (l.self_id, l.count))
                    .collect::<Vec<_>>();
                assert_eq!(
                    json!([
                        r.name,
                        r.town,
                        r.title,
                        r.store_type,
                        r.loc_x,
                        r.loc_y,
                        r.loc_z,
                        shape
                    ]),
                    fixture["shops"][i]
                );
                for (j, l) in shop.lines.iter().enumerate() {
                    let expected = p["public"][i][j].as_i64().unwrap();
                    if l.price != expected {
                        differences.push(format!(
                            "{} {} x{k}: {} vs {expected}",
                            r.name, l.self_id, l.price
                        ));
                    }
                }
            }
            for (j, id) in fixture["equipment"].as_array().unwrap().iter().enumerate() {
                let expected = p["anchors"][j].as_i64().unwrap();
                let q = s.workshops.catalog.ask_ceiling(id.as_u64().unwrap() as u32) as i64;
                if q != expected {
                    differences.push(format!("gear {id} x{k}: {q} vs {expected}"));
                }
            }
        }
        assert!(
            differences.is_empty(),
            "{} differences\n{}",
            differences.len(),
            differences.join("\n")
        );
    }
}
