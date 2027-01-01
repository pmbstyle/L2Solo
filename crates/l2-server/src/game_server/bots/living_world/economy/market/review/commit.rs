//! Market decisions are tentative until the private store transaction commits.
use super::*;
use crate::persistence::negotiation::Change;

impl LivingWorld {
    pub(in crate::game_server::bots::living_world) fn review_lines(
        &mut self,
        world: &LoadedWorldData,
        store: &Mutex<WorldStore>,
        now: i64,
    ) {
        // A missing catalogue is not evidence that an item lost its source.
        if self.board.origins.sources.is_empty() {
            return;
        }
        if now >= self.board.prune_at {
            self.board.prune(now);
        }
        let mut items = HashSet::new();
        let mut owners = Vec::new();
        for _ in 0..self.bots.len() {
            let idx = self.board.cursor % self.bots.len();
            self.board.cursor = idx + 1;
            let b = &self.bots[idx];
            let Some(shop) = board::store(b) else {
                continue;
            };
            if b.decisions.mind.woken & situations::LINES == 0 && !fresh(b, shop) {
                continue;
            }
            if self.changing_kit(b.id) || self.is_trading(b.id) {
                continue;
            }
            items.extend(
                shop.lines
                    .iter()
                    .filter(|r| r.count > 0)
                    .take(LINES)
                    .map(|r| r.self_id),
            );
            owners.push(idx);
            if owners.len() >= OWNERS {
                break;
            }
        }
        if owners.is_empty() {
            return;
        }
        let mut book = Board::collect(&self.bots, &items);
        let looks: Vec<_> = owners
            .iter()
            .map(|&idx| Look::read(self, world, idx, &mut book, now))
            .collect();
        drop(book);
        let mut left = WRITES;
        for look in looks {
            self.apply_look(world, store, look, now, &mut left);
        }
    }

    fn apply_look(
        &mut self,
        world: &LoadedWorldData,
        db: &Mutex<WorldStore>,
        look: Look,
        now: i64,
        left: &mut usize,
    ) {
        let idx = look.idx;
        let b = &self.bots[idx];
        let Some(shop) = board::store(b) else { return };
        if (shop.shop_id, shop.revision) != (look.shop, look.revision) {
            return;
        }
        let owner = b.id;
        let needs_write = look.lines.iter().any(|row| row.change.is_some());
        if needs_write
            && (*left == 0 || self.atomic_rows.contains_key(&owner) || !self.inventory_ready())
        {
            self.work.line_deferred += 1;
            return;
        }
        let mut stored = serde_json::Map::new();
        let mut changed = 0;
        let mut complete = true;
        for row in look.lines {
            self.work.line_reviews += 1;
            if let Some(unit) = row.change {
                if *left == 0 {
                    complete = false;
                    break;
                }
                *left -= 1;
                let b = &self.bots[idx];
                let Some(shop) = board::store(b) else { break };
                let Some(pos) = shop.lines.iter().position(|r| r.id == row.line) else {
                    continue;
                };
                let line = &shop.lines[pos];
                let withdrawing = unit == 0;
                let last = shop.lines.iter().filter(|l| l.count > 0).count() == 1;
                if withdrawing
                    && shop.store_type == 1
                    && !b.can_receive(world, line.self_id, line.count, line.stackable)
                {
                    complete = false;
                    break;
                }
                let Ok(mut guard) = db.try_lock() else {
                    complete = false;
                    break;
                };
                let persisted = guard.adjust_bot_listing(
                    Change {
                        owner,
                        side: shop.store_type,
                        revision: shop.revision,
                        line,
                        opening: line.price,
                        count: if withdrawing { 0 } else { line.count },
                        unit: if withdrawing { line.price } else { unit },
                        wallet: b.adena,
                        escrow: shop.escrow_adena,
                    },
                    last,
                    now,
                );
                drop(guard);
                let Ok(receipt) = persisted else {
                    self.work.line_rejected += 1;
                    complete = false;
                    break;
                };
                let b = &mut self.bots[idx];
                b.adena = receipt.wallet;
                let shop = b.afk_shop.as_mut().expect("bot has an active shop");
                shop.revision = receipt.revision;
                shop.escrow_adena = receipt.escrow;
                if withdrawing {
                    shop.lines.remove(pos);
                    self.work.line_withdrawals += 1;
                } else {
                    shop.lines[pos].price = unit;
                    self.work.line_reprices += 1;
                }
                if let Some(items) = receipt.restored {
                    let mut kit = b
                        .profile
                        .as_ref()
                        .map(|p| p.kit.clone())
                        .unwrap_or_default();
                    kit.items = items;
                    profile::refresh(b, world, kit, &[], false);
                }
                changed += 1;
                if last && withdrawing {
                    b.afk_shop = None;
                    b.merchant_title = None;
                    b.market_stock = Some(0);
                    b.afk_shop_backoff_until_ms = now.saturating_add(60_000);
                    b.activity = "resting".into();
                    b.activity_started_ms = now;
                    reset_bot_resolve_window(b, now);
                    self.shop_places.release(&format!("afk:{owner}"));
                    self.return_dealer_to_seat(idx, now);
                    self.bot_visibility.invalidate_view(owner);
                    break;
                }
                if withdrawing {
                    continue;
                }
            }
            stored.insert(row.line.to_string(), json!(row.basis));
        }
        let b = &mut self.bots[idx];
        if b.afk_shop.is_none() {
            b.extra_stats.remove(BASIS);
            b.extra_stats.remove("nativeLineFills");
        } else if complete {
            b.extra_stats
                .insert(BASIS.into(), json!({"shop":look.shop,"lines":stored}));
        } else {
            let value = b.extra_stats.entry(BASIS).or_insert_with(|| json!({}));
            if value["shop"].as_i64() != Some(look.shop) || !value["lines"].is_object() {
                *value = json!({"shop":look.shop,"lines":{}});
            }
            value["lines"]
                .as_object_mut()
                .expect("order lines are built as a JSON object")
                .extend(stored);
        }
        if complete {
            b.extra_stats.remove("nativeLineVisit");
            if b.decisions.mind.woken & situations::LINES != 0 {
                b.decided(
                    &mut self.trace,
                    situations::LINES,
                    "market",
                    |_| json!({"answer":if changed>0{"revised"}else{"held"},"changed":changed}),
                );
            }
        } else {
            self.work.line_deferred += 1;
            b.signal(&mut self.trace, situations::Event::LineFailed, now);
        }
        if changed > 0 {
            self.link_snapshot(owner);
        }
    }
}
