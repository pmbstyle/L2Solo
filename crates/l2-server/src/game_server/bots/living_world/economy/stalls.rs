//! Private sell lines must be backed by an actual item or a funded
//! wholesale purchase. City stock and carried tutorial shots are excluded.
use super::*;
use crate::game_server::shop::can_sell_item;
use crate::persistence::stalls::Source;
use l2_bot_economy_core::merchant_stock::{self as stock, MerchantStoreLineConfig};

pub(in crate::game_server::bots::living_world) struct Plan {
    pub title: String,
    pub lines: Vec<NewAfkTradeLineSpec>,
    pub escrow: i64,
    pub sources: Vec<Source>,
}
impl Plan {
    pub(in crate::game_server::bots::living_world) fn kind(&self) -> u8 {
        if self.escrow > 0 { 3 } else { 1 }
    }
}

impl Suppliers {
    fn bids(&self, world: &LoadedWorldData, level: i32, salt: u64, money: i64) -> Option<Plan> {
        const NO_GRADE_BUY: &[(u32, &str, i64)] = &[
            (1864, "Stem", 80),
            (1865, "Varnish", 160),
            (1866, "Suede", 240),
            (1867, "Animal Skin", 120),
            (1868, "Thread", 80),
            (1869, "Iron Ore", 160),
        ];
        const D_GRADE_BUY: &[(u32, &str, i64)] = &[
            (1870, "Coal", 160),
            (1871, "Charcoal", 160),
            (1872, "Animal Bone", 120),
            (1873, "Silver Nugget", 400),
            (1878, "Braided Hemp", 400),
            (1879, "Cokes", 960),
            (1458, "Crystal: D-Grade", 600),
        ];
        const C_PLUS_BUY: &[(u32, &str, i64)] = &[
            (1874, "Oriharukon Ore", 2400),
            (1875, "Stone of Purity", 2400),
            (1876, "Mithril Ore", 800),
            (1877, "Adamantite Nugget", 4000),
            (1880, "Steel", 1600),
            (1881, "Coarse Bone Powder", 1200),
            (1882, "Leather", 720),
            (1884, "Compound Braid", 2400),
            (1885, "High Grade Suede", 1920),
            (1459, "Crystal: C-Grade", 2800),
        ];
        let (pool, title) = if level >= 40 {
            (C_PLUS_BUY, "WTB C+ Craft Materials")
        } else if level >= 20 {
            (D_GRADE_BUY, "WTB D-Grade Materials")
        } else {
            (NO_GRADE_BUY, "WTB Starter Materials")
        };
        let start = (salt % pool.len() as u64) as usize;
        let mut escrow = 0;
        let mut lines = Vec::new();
        let budget = money.min(2_000_000);
        for offset in 0..pool.len() {
            let (id, fallback, raw) = pool[(start + offset) % pool.len()];
            let wire = world.item_wire.get(&id);
            let price = if wire.is_some() {
                self.workshops
                    .catalog
                    .buy_line_price(&MerchantStoreLineConfig {
                        self_id: id,
                        ..Default::default()
                    }) as i64
            } else if self.towns.is_empty() {
                raw
            } else {
                continue;
            };
            if price <= 0 {
                continue;
            }
            let wanted = 5 + (hash64(salt.wrapping_add(id.into())) % 20) as i64;
            let count = wanted
                .min((budget - escrow) / price)
                .min((80_000 / price).max(1));
            if count < 1 {
                continue;
            }
            escrow += price * count;
            lines.push(NewAfkTradeLineSpec {
                self_id: id,
                name: wire.map_or_else(|| fallback.into(), |w| w.name.clone()),
                count,
                price,
                enchant: 0,
                slot: wire.map_or(0, |w| w.slot as i32),
                stackable: true,
            });
            if lines.len() >= 3 {
                break;
            }
        }
        (escrow > 0).then(|| Plan {
            title: title.into(),
            lines,
            escrow,
            sources: Vec::new(),
        })
    }

    fn surplus(&self, world: &LoadedWorldData, b: &BotState) -> Option<Plan> {
        let p = b.profile.as_ref()?;
        let mut lines = Vec::<NewAfkTradeLineSpec>::new();
        let mut sources = Vec::new();
        let blade = blades::protected(world,b);
        for item in &p.kit.items {
            let id = item.self_id;
            if item.id <= 0 || Some(item.id) == blade
                || item.equipped
                || item.enchant != 0
                || item.amount <= 0
                || matches!(id, 0 | 57 | 5789 | 5790 | 1419 | 5556..=5561)
                || !can_sell_item(world, item)
                || lines.iter().any(|l| l.self_id == id)
                || b.bag.amount(id) != 0
                || materials::pledged(&b.extra_stats, id)
            {
                continue;
            }
            let Some(w) = world.item_wire.get(&id) else {
                continue;
            };
            let Some(meta) = world.static_world.get_item_meta(id) else {
                continue;
            };
            let price = if w.stackable
                && matches!(
                    meta.kind.as_str(),
                    "Other.Material" | "Other.Recipe" | "Other.Spellbook"
                ) {
                self.workshops
                    .catalog
                    .buy_line_price(&MerchantStoreLineConfig {
                        self_id: id,
                        ..Default::default()
                    })
                    .max((w.price * 0.75).round())
            } else if let Some(ask) = self.scrolls.ask(id) {
                if !scrolls::sellable(item) || self.scrolls.spare(world, b, id) == 0 {
                    continue;
                }
                ask as f64
            } else if !w.stackable
                && item.amount == 1
                && stock::gear_slot_of(&meta.rank, &meta.kind, w.slot).is_some()
            {
                self.workshops.catalog.ask_ceiling(id).max(w.price * 0.8)
            } else {
                continue;
            };
            if !price.is_finite() || price < 1. || price > i32::MAX as f64 {
                continue;
            }
            let free = item.amount.saturating_sub(b.reserved_bag(id));
            if free <= 0 { continue; }
            lines.push(NewAfkTradeLineSpec {
                self_id: id,
                name: w.name.clone(),
                count: free.min(1000),
                price: price.round() as i64,
                enchant: 0,
                slot: w.slot as i32,
                stackable: w.stackable,
            });
            sources.push(Source::Bag(item.id));
            if lines.len() >= 5 {
                break;
            }
        }
        let first = lines.first()?;
        let title = if lines.len() > 1 {
            "WTS Hunting Drops".into()
        } else {
            bot_sale_title(&first.name)
        };
        Some(Plan {
            title,
            lines,
            escrow: 0,
            sources,
        })
    }

    fn stock_order(
        &self,
        world: &LoadedWorldData,
        town: &str,
        money: i64,
        salt: u64,
    ) -> Option<Plan> {
        const GOODS: [u32; 6] = [1835, 2509, 3947, 1060, 1061, 736];
        for offset in 0..GOODS.len() {
            let id = GOODS[(salt as usize % GOODS.len() + offset) % GOODS.len()];
            let Some(w) = world.item_wire.get(&id) else {
                continue;
            };
            let cost = if let Some(q) = self.towns.get(town).and_then(|t| t.supplies.get(&id)) {
                q.price
            } else if self.towns.is_empty() {
                // Minimal worlds include item templates but have no spawn catalogue.
                scale_npc_price(w.price)
            } else {
                continue;
            };
            if cost <= 0 || !w.stackable {
                continue;
            }
            let count = (money / 2 / cost).min(20 + (salt % 80) as i64);
            if count < 1 {
                continue;
            }
            let price = cost + ((cost + 9) / 10).max(1);
            let line = NewAfkTradeLineSpec {
                self_id: id,
                name: w.name.clone(),
                count,
                price,
                enchant: 0,
                slot: w.slot as i32,
                stackable: true,
            };
            return Some(Plan {
                title: bot_sale_title(&line.name),
                lines: vec![line],
                escrow: 0,
                sources: vec![Source::Vendor(cost)],
            });
        }
        None
    }

    pub(in crate::game_server::bots::living_world) fn giran_bid(
        &self,
        world: &LoadedWorldData,
        b: &BotState,
        salt: u64,
    ) -> Option<Plan> {
        // At high rates the entire C+ basket can exceed the escrow ceiling.
        // A high-level trader can still bid for cheaper D-grade materials.
        self.bids(world, b.level, salt, b.adena).or_else(|| {
            if b.level >= 40 { self.bids(world, 20, salt, b.adena) } else { None }
        })
    }

    pub(in crate::game_server::bots::living_world) fn stall_plan(
        &self,
        world: &LoadedWorldData,
        b: &BotState,
        town: &str,
        want_buy: bool,
        salt: u64,
    ) -> Option<Plan> {
        // Migrate the remaining lot of a one-line merchant exactly once.
        if b.activity == "merchant" && b.market_stock.is_some_and(|n| n > 0) {
            let q = market_listing_for_bot(world, b)?;
            let line = NewAfkTradeLineSpec {
                self_id: q.self_id,
                name: q.name,
                count: q.count,
                price: q.price,
                enchant: 0,
                slot: 0,
                stackable: true,
            };
            return Some(Plan {
                title: bot_sale_title(&line.name),
                lines: vec![line],
                escrow: 0,
                sources: vec![Source::Prepaid],
            });
        }
        if want_buy && let Some(bid) = self.bids(world, b.level, salt, b.adena) {
            return Some(bid);
        }
        self.surplus(world, b)
            .or_else(|| self.stock_order(world, town, b.adena, salt))
    }
}

pub(in crate::game_server::bots::living_world) fn reserved(
    b: &mut BotState,
    lines: &[AfkTradeLineRow],
) {
    b.market_stock = Some(0);
    let Some(p) = b.profile.as_mut() else { return };
    for line in lines {
        if let Some(id) = line.source_object_id
            && let Some(row) = p.kit.items.iter_mut().find(|r| r.id == id)
        {
            row.amount -= line.count;
        }
    }
    p.kit.items.retain(|r| r.amount > 0);
}

impl LivingWorld {
    /// A stale shop or an unavailable refund leaves both the offer and the
    /// member alone. Cash and goods move exactly once in the SQLite commit.
    pub(in crate::game_server::bots) fn recall_trader(
        &mut self,
        store: &Mutex<WorldStore>,
        idx: usize,
        commander: i64,
        now: i64,
    ) -> Result<(), &'static str> {
        let b = &self.bots[idx];
        let shop = b
            .afk_shop
            .as_ref()
            .filter(|s| s.city.is_none() && b.activity == "merchant")
            .ok_or("That character is trading.")?;
        self.flush_persist_barrier();
        let (wallet, goods) = store
            .lock()
            .map_err(|_| "Private store is busy.")?
            .recall_private_store(
                crate::persistence::stalls::Recall {
                    owner: b.id,
                    clan: b.clan_id,
                    commander,
                    wallet: b.adena,
                    shop: shop.shop_id,
                    kind: shop.store_type,
                    revision: shop.revision,
                    escrow: shop.escrow_adena,
                    lines: &shop.lines,
                },
                now,
            )
            .map_err(|_| "Could not close that private store. Please refresh.")?;
        let b = &mut self.bots[idx];
        b.adena = wallet;
        for item in goods {
            b.apply_receipt(item);
        }
        let owner = b.id;
        b.afk_shop = None;
        b.merchant_title = None;
        b.market_stock = Some(0);
        b.activity = "hunting".into();
        b.activity_started_ms = now;
        b.afk_shop_backoff_until_ms = now.saturating_add(60000);
        self.market.retain(|a| a.owner_id != owner);
        self.shop_places.release(&format!("afk:{owner}"));
        self.bot_visibility.invalidate_view(owner);
        self.link_snapshot(owner);
        Ok(())
    }
}

// A station trader follows the same inventory / AFK escrow rules as a
// player-visible private seller. Pending loot and pre-commit item ids are
// intentionally ineligible. Publish a few stores per pass to bound tick cost.
fn dealer_plan(world: &LoadedWorldData, b: &BotState) -> Option<Plan> {
    let p = b.profile.as_ref()?;
    if !b.bag.is_empty() {
        return None;
    }
    let ledger = consignment::ledger(b);
    let mut ids = HashSet::new();
    if let Some(shop) = &b.afk_shop {
        if shop.store_type != 1 || shop.city.is_some() || shop.package_sale {
            return None;
        }
        ids.extend(shop.lines.iter().filter(|l| l.count > 0).map(|l| l.self_id));
    }
    let mut lines = Vec::new();
    let mut sources = Vec::new();
    let blade = blades::protected(world,b);
    for item in &p.kit.items {
        if Some(item.id) == blade {continue;}
        if ids.len() >= 20 {
            break;
        }
        let id = item.self_id;
        let Some(debt) = ledger.get(&id) else {
            continue;
        };
        let Some(w) = world.item_wire.get(&id) else {
            continue;
        };
        if debt.owed < 1.
            || !(debt.cost..=i32::MAX as f64).contains(&debt.ceiling)
            || w.stackable
            || item.amount != 1
            || item.id <= 0
            || item.equipped
            || item.enchant != 0
            || !gear::validated(world, id)
            || !can_sell_item(world, item)
            || !ids.insert(id)
        {
            continue;
        }
        let free = item.amount.saturating_sub(b.reserved_bag(id));
        if free <= 0 { continue; }
        lines.push(NewAfkTradeLineSpec {
            self_id: id,
            name: w.name.clone(),
            price: debt.ceiling as i64,
            count: 1,
            enchant: 0,
            slot: w.slot as i32,
            stackable: false,
        });
        sources.push(Source::Bag(item.id));
    }
    (!lines.is_empty()).then(|| Plan {
        title: "Weapons & Armor".into(),
        lines,
        escrow: 0,
        sources,
    })
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world) fn publish_dealers(
        &mut self,
        world: &LoadedWorldData,
        store: &Mutex<WorldStore>,
        now: i64,
    ) {
        self.finish_checkpoint(false);
        if self.receipt.is_some() {
            return;
        }
        let mut attempts = 0;
        for b in &mut self.bots {
            if b.activity != "merchant"
                || b.dead
                || b.afk_shop_backoff_until_ms > now
                || !b
                    .extra_stats
                    .get("stationTrader")
                    .is_some_and(Value::is_object)
                || self.atomic_rows.contains_key(&b.id)
                || l2_world_data::restart::closes_towns(b.karma)
            {
                continue;
            }
            let Some(plan) = dealer_plan(world, b) else {
                continue;
            };
            let spec = NewAfkTradeShopSpec {
                owner_id: b.id,
                store_type: 1,
                title: plan.title,
                town: b.town.clone(),
                loc_x: b.loc_x,
                loc_y: b.loc_y,
                loc_z: b.loc_z,
                head: 0,
                package_sale: false,
                escrow_adena: 0,
                owner_adena_snapshot: None,
                lines: plan.lines,
            };
            let result = {
                let Ok(mut db) = store.try_lock() else { break };
                if let Some(s) = &b.afk_shop {
                    db.replenish_dealer(s.shop_id, s.revision, &spec, &plan.sources, now)
                        .map(|lines| (s.shop_id, s.revision + 1, lines))
                } else {
                    db.open_bot_store_with_stock(&spec, Some(&plan.sources), now)
                        .map(|opened| (opened.shop.id, opened.shop.revision, opened.shop.lines))
                }
            };
            match result {
                Ok((shop_id, revision, lines)) => {
                    reserved(b, &lines);
                    if let Some(s) = &mut b.afk_shop {
                        s.lines.retain(|l| l.count > 0);
                        s.lines.extend(lines);
                        s.revision = revision;
                    } else {
                        self.shop_places.release(&format!("bot:{}", b.id));
                        self.shop_places.occupy(
                            &format!("afk:{}", b.id),
                            &b.town,
                            b.loc_x.into(),
                            b.loc_y.into(),
                        );
                        b.merchant_title = Some(spec.title.clone());
                        b.afk_shop = Some(AfkBotShop {
                            city: None,
                            shop_id,
                            store_type: 1,
                            title: spec.title,
                            package_sale: false,
                            escrow_adena: 0,
                            revision,
                            lines,
                        });
                    }
                    b.afk_shop_backoff_until_ms = 0;
                }
                Err(e) => {
                    eprintln!(
                        "[living-world] dealer {} could not publish inventory: {e}",
                        b.id
                    );
                    b.afk_shop_backoff_until_ms = now.saturating_add(60_000);
                }
            }
            attempts += 1;
            if attempts >= 3 {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_server::tests::TempDirGuard;

    #[test]
    fn giran_buyer_can_downshift_but_never_open_a_sell_shop() {
        use super::super::trips::tests::new_hunter;
        let (_dir, _db, mut living, _) = new_hunter();
        let b = &mut living.bots[0];
        let world = LoadedWorldData::minimal_builtin();
        let suppliers = Suppliers::default();
        b.level = 50;
        b.adena = 600; // below the cheapest C material but enough for D
        assert!(suppliers.bids(&world, b.level, 1, b.adena).is_none());
        let plan = suppliers.giran_bid(&world, b, 1).expect("funded D order");
        assert_eq!(plan.kind(), 3);
        assert!((1..=b.adena).contains(&plan.escrow));
        b.adena = 0;
        assert!(suppliers.giran_bid(&world, b, 1).is_none());
    }

    #[test]
    fn single_recipe_shortens_only_the_sign() {
        use super::super::trips::tests::{data, new_hunter};
        let (_dir, db, mut living, _) = new_hunter();
        let b = &mut living.bots[0];
        let name = &data().item_wire[&1800].name;
        let recipe = db
            .lock()
            .unwrap()
            .add_item(
                b.id,
                AddItemSpec {
                    self_id: 1800,
                    amount: 1,
                    name: name.clone(),
                    slot: 0,
                    enchant: 0,
                    stackable: true,
                },
            )
            .unwrap()
            .pop()
            .unwrap();
        b.apply_receipt(recipe);
        let plan = living.suppliers.surplus(data(), b).expect("recipe for sale");
        assert_eq!(plan.title, "Rec: Piece Bone Breastplate");
        assert_eq!(plan.lines.len(), 1);
        assert_eq!(plan.lines[0].name, "Recipe: Piece Bone Breastplate");
    }

    #[test]
    fn private_stock_moves_exact_objects_or_rolls_back_the_whole_lot() {
        let temp = TempDirGuard::new("stall-stock");
        let world = Arc::new(
            LoadedWorldData::load_from_dir(
                &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data"),
            )
            .unwrap(),
        );
        let mut db = WorldStore::open(&temp.path.join("world.sqlite")).unwrap().0;
        db.set_world_data(std::sync::Arc::clone(&world));
        let db = Arc::new(Mutex::new(db));
        let mut b = make_bot_with_class(
            &world,
            &[],
            &db,
            47,
            "human",
            47,
            Some(45),
            1000,
            78,
            Some(9),
            None,
            None,
        )
        .unwrap();
        let owner = b.id;
        let mut store = db.lock().unwrap();
        let mut ids = Vec::new();
        for id in [1864, 1869] {
            let item = store
                .add_item(
                    owner,
                    AddItemSpec {
                        self_id: id,
                        amount: 42,
                        name: world.item_wire[&id].name.clone(),
                        slot: 0,
                        enchant: 0,
                        stackable: true,
                    },
                )
                .unwrap()
                .pop()
                .unwrap();
            ids.push(item.id);
            b.apply_receipt(item);
        }
        let suppliers = Suppliers::build(&world);
        let plan = suppliers.surplus(&world, &b).expect("spare drops");
        assert_eq!(plan.lines.len(), 2);
        assert!(!plan.lines.iter().any(|l| matches!(l.self_id, 5789 | 5790)));
        let mut spec = NewAfkTradeShopSpec {
            owner_id: owner,
            store_type: 1,
            title: plan.title,
            town: "Giran".into(),
            loc_x: 81300,
            loc_y: 147900,
            loc_z: -3466,
            head: 0,
            package_sale: false,
            escrow_adena: 0,
            owner_adena_snapshot: Some(500),
            lines: plan.lines,
        };
        let mut bad = plan.sources.clone();
        bad[1] = Source::Bag(ids[0]);
        assert!(
            store
                .open_bot_store_with_stock(&spec, Some(&bad), 1001)
                .is_err()
        );
        assert!(store.load_active_afk_trade_shops().unwrap().is_empty());
        assert_eq!(store.load_bot_life_states()[0].adena, b.adena);
        assert_eq!(
            store
                .load_items(owner)
                .unwrap()
                .iter()
                .filter(|item| ids.contains(&item.id))
                .count(),
            2
        );
        spec.lines[0].count = 10;
        let opened = store
            .open_bot_store_with_stock(&spec, Some(&plan.sources), 1002)
            .unwrap();
        assert_eq!(opened.owner_adena, 500);
        let lines = opened.shop.lines;
        reserved(&mut b, &lines);
        assert_eq!(b.spare(1864), 32);
        assert_eq!(b.spare(1869), 0);
        assert_eq!(
            store
                .load_items(owner)
                .unwrap()
                .iter()
                .find(|item| item.id == ids[0])
                .unwrap()
                .amount,
            32
        );
        assert_eq!(lines[1].source_object_id, Some(ids[1]));
        assert!(
            store
                .open_bot_store_with_stock(&spec, Some(&plan.sources), 1003)
                .is_err()
        );
        assert_eq!(store.load_active_afk_trade_shops().unwrap()[0].lines, lines);
    }

    #[test]
    fn a_new_private_merchant_prepays_for_vendor_goods_and_cannot_stock_on_credit() {
        let temp = TempDirGuard::new("stall-cash");
        let w = Arc::new(LoadedWorldData::minimal_builtin());
        let mut st = WorldStore::open(&temp.path.join("world.sqlite")).unwrap().0;
        st.set_world_data(std::sync::Arc::clone(&w));
        let db = Arc::new(Mutex::new(st));
        let b = make_bot_with_class(
            &w,
            &[],
            &db,
            120,
            "human",
            120,
            Some(20),
            1000,
            78,
            Some(0),
            None,
            None,
        )
        .unwrap();
        let s = Suppliers::default();
        let plan = s.stock_order(&w, "Giran", 1000, 97).unwrap();
        assert!(s.stock_order(&w, "Giran", 1, 97).is_none());
        let Source::Vendor(unit) = plan.sources[0] else {
            panic!()
        };
        let cost = unit * plan.lines[0].count;
        let mut spec = NewAfkTradeShopSpec {
            owner_id: b.id,
            store_type: 1,
            title: plan.title,
            town: "Giran".into(),
            loc_x: 81300,
            loc_y: 147900,
            loc_z: -3466,
            head: 0,
            package_sale: false,
            escrow_adena: 0,
            owner_adena_snapshot: Some(cost - 1),
            lines: plan.lines,
        };
        let mut store = db.lock().unwrap();
        assert!(
            store
                .open_bot_store_with_stock(&spec, Some(&plan.sources), 1002)
                .is_err()
        );
        assert_eq!(store.load_bot_life_states()[0].adena, b.adena);
        spec.owner_adena_snapshot = Some(1000);
        let shop = store
            .open_bot_store_with_stock(&spec, Some(&plan.sources), 1003)
            .unwrap();
        assert_eq!(shop.owner_adena, 1000 - cost);
        assert_eq!(store.load_bot_life_states()[0].adena, 1000 - cost);
        assert_eq!(shop.shop.lines[0].count, spec.lines[0].count);
    }
}
