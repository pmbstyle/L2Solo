//! Physical trips to a dye merchant and a Symbol Maker. The paid order
//! stays with the character across hot/cold changes and restarts.
use super::*;
use crate::game_server::henna as player;
use crate::persistence::bot_storage::henna::{Draw, REQUIRED, Slots};
use crate::persistence::bot_clans::warehouse::supplies::Stock;
use l2_c4_rules_core::henna::{HennaSymbol, validate_henna_equip};
mod policy;

#[derive(Default)]
pub(in crate::game_server::bots::living_world::economy) struct Makers {
    points: Vec<(u32, Point)>,
    dyes: HashMap<u32, Vec<Offer>>,
    by_clan: Stock,
    next_stock: i64,
    next_review: HashMap<i64, i64>,
    last_tick: i64,
    reviewed: usize,
}

impl Makers {
    pub fn build(w: &LoadedWorldData, points: &HashMap<u32, Vec<Point>>) -> Self {
        let mut services = Self::default();
        for (&id, at) in points {
            if w.npc_templates.get(&id).is_some_and(|npc| {
                npc.title.eq_ignore_ascii_case("Symbol Maker")
                    || npc.kind.eq_ignore_ascii_case("SymbolMaker")
            }) {
                services.points.extend(at.iter().map(|&p| (id, p)));
            }
        }
        services.points.sort_unstable();
        services.points.dedup();
        for s in w.henna_by_symbol.values() {
            if s.price > 0
                && w.item_wire
                    .get(&(s.dye_item_id as u32))
                    .is_some_and(|v| v.stackable)
            {
                services.dyes.entry(s.dye_item_id as u32).or_default();
            }
        }
        services
    }

    pub fn offer(&mut self, q: Offer) {
        if let Some(v) = self.dyes.get_mut(&q.id) {
            v.push(q);
        }
    }

    pub fn refresh(&mut self, db: &WorldStore, now: i64) {
        if now < self.next_stock || self.dyes.is_empty() {
            return;
        }
        self.next_stock = now.saturating_add(60_000);
        let lo = *self.dyes.keys().min().expect("dye catalog is nonempty");
        let hi = *self.dyes.keys().max().expect("dye catalog is nonempty");
        match db.bot_clan_supplies(lo, hi) {
            Ok(stock) => self.by_clan = stock,
            Err(e) => {
                self.by_clan.clear();
                eprintln!("[living-world] dye stock: {e}");
            }
        }
    }
    fn free(&self, b: &BotState, id: u32) -> i64 {
        self.by_clan
            .get(&b.clan_id)
            .and_then(|list| list.iter().find(|r| r.0 == id))
            .map_or(0, |r| r.1)
    }
    fn maker(&self, b: &BotState) -> Option<(u32, Point)> {
        self.points
            .iter()
            .copied()
            .min_by_key(|&(npc, at)| (distance(b, at) as i64, npc, at))
    }
    fn shop(&self, b: &BotState, id: u32) -> Option<Offer> {
        self.dyes
            .get(&id)?
            .iter()
            .copied()
            .min_by_key(|q| (distance(b, q.at) as i64, q.price, q.npc, q.at))
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct Visit {
    symbol: i32,
    pub dye: u32,
    npc: u32,
    pub price: i64,
    clan: i64,
    from_clan: i64,
}

fn slots(b: &BotState) -> Slots {
    let mut found = Slots::default();
    if let Some(slots) = b.extra_stats.get("hennas").and_then(Value::as_array) {
        for (slot, value) in found.iter_mut().zip(slots) {
            *slot = value
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
                .filter(|&n| n > 0);
        }
    }
    found
}

fn eligible(b: &BotState) -> bool {
    b.level >= 20
        && b.hp > 0.
        && !b.dead
        && !b.on_ambition()
        && !b.clan_duty()
        && !is_seated_bot(b)
        && b.observing_raid.is_none()
        && b.karma <= 0
        && !b.extra_stats.contains_key("craftStationId")
        && !b
            .extra_stats
            .get("incomingPending")
            .is_some_and(|v| v == true)
}

pub(super) fn start(l: &mut LivingWorld, w: &LoadedWorldData, idx: usize, now: i64) -> bool {
    let b = &l.bots[idx];
    if !eligible(b)
        || !matches!(b.activity.as_str(), "hunting" | "traveling")
        || b.errand.is_some()
        || b.kill_progress > 0.
        || b.hunt.as_ref().is_some_and(|h| h.engaged())
        || l.bot_visibility.is_retaliating(b.id)
        || l.bot_visibility.is_pve_active(b.id)
        || l.services.booked(b.id)
    {
        return false;
    }
    let makers = &mut l.suppliers.symbols;
    if makers.points.is_empty() || makers.next_review.get(&b.id).is_some_and(|&t| t > now) {
        return false;
    }
    if makers.last_tick != now {
        makers.last_tick = now;
        makers.reviewed = 0;
    }
    if makers.reviewed >= 2 {
        return false;
    }
    makers.reviewed += 1;
    makers.next_review.insert(b.id, now.saturating_add(600_000));
    l.work.henna_reviews += 1;
    let Some((visit, at, route)) = policy::choose(l, w, b) else {
        return false;
    };
    let b = &mut l.bots[idx];
    if !depart(b, at, Some(Seller::Symbol { visit }), route, now) {
        return false;
    }
    l.work.henna_trips += 1;
    true
}

fn purchase_dyes(
    l: &mut LivingWorld,
    w: &LoadedWorldData,
    idx: usize,
    mut v: Visit,
    now: i64,
) -> Option<()> {
    let b = &mut l.bots[idx];
    let at = b.errand.as_ref()?.goal;
    let m = &l.suppliers.symbols;
    let q = *m
        .dyes
        .get(&v.dye)?
        .iter()
        .find(|q| q.at == at && q.price == v.price && q.npc == v.npc)?;
    let s = w.henna_by_symbol.get(&v.symbol)?;
    let n = REQUIRED
        .checked_sub(b.spare(v.dye))?
        .checked_sub(v.from_clan)?;
    if n <= 0
        || !near(b, q.at)
        || !eligible(b)
        || s.dye_item_id as u32 != v.dye
        || !policy::allowed(w, b, s, slots(b))
        || policy::reserved(b, v.dye)
        || quantity(w, b, v.dye, v.price, n) < n
    {
        return None;
    }
    if v.from_clan > 0 && (b.clan_id != v.clan || m.free(b, v.dye) < v.from_clan) {
        return None;
    }
    let (npc, target) = m.maker(b)?;
    let route = Route::town(b, here(b), target, false)?;
    let total = v
        .price
        .checked_mul(n)?
        .checked_add(s.price)?
        .checked_add(route.fee())?;
    if total > wishes::spare(&l.suppliers, b)? || route.scroll() {
        return None;
    }
    if purchase(w, b, &mut l.work, q, n) != n {
        return None;
    }
    l.work.dye_purchases += n as u64;
    v.npc = npc;
    v.price = 0;
    depart(b, target, Some(Seller::Symbol { visit: v }), route, now).then_some(())
}

fn draw(
    l: &mut LivingWorld,
    w: &LoadedWorldData,
    db: &mut WorldStore,
    idx: usize,
    v: Visit,
    now: i64,
) -> Option<()> {
    let b = &l.bots[idx];
    let id = b.id;
    let at = b.errand.as_ref()?.goal;
    if !eligible(b)
        || !near(b, at)
        || !l.suppliers.symbols.points.contains(&(v.npc, at))
        || policy::reserved(b, v.dye)
        || v.price != 0
    {
        return None;
    }
    let sym = w.henna_by_symbol.get(&v.symbol)?;
    let before = slots(b);
    let slot = before.iter().position(Option::is_none)?;
    if !policy::allowed(w, b, sym, before)
        || sym.dye_item_id as u32 != v.dye
        || sym.price > wishes::spare(&l.suppliers, b)?
    {
        return None;
    }
    let need = (REQUIRED - b.spare(v.dye)).max(0);
    if need > v.from_clan
        || (need > 0 && (b.clan_id != v.clan || l.suppliers.symbols.free(b, v.dye) < need))
    {
        return None;
    }
    let mut next = b.clone();
    let mut kit = next.profile.as_ref()?.kit.clone();
    let mut left = REQUIRED - need;
    for r in kit
        .items
        .iter_mut()
        .filter(|r| r.self_id == v.dye && !r.equipped)
    {
        let debit = r.amount.min(left);
        r.amount -= debit;
        left -= debit;
        if left == 0 {
            break;
        }
    }
    if left != 0 {
        return None;
    }
    kit.items.retain(|r| r.amount > 0);
    let mut after = before;
    after[slot] = Some(v.symbol);
    next.extra_stats.insert("hennas".into(), json!(after));
    next.adena -= sym.price;
    next.errand = None;
    player::sync_henna_passive_effect(w, &mut next.buffs.active, &after.map(|v| v.unwrap_or(0)));
    profile::refresh(&mut next, w, kit, &[], false);
    leave_shop(&mut next, now);
    let op = Draw {
        symbol: v.symbol,
        maker: v.npc,
        before,
        index: slot,
        wallet: b.adena,
        clan: b.clan_id,
        from_clan: need,
    };
    if let Err(e) = db.draw_bot_symbol(bot_life_row(&next, now), b.bag.changes(id), op) {
        eprintln!("[living-world] bot {id} symbol order declined: {e}");
        return None;
    }
    if need > 0
        && let Some(row) = l
            .suppliers
            .symbols
            .by_clan
            .get_mut(&b.clan_id)
            .and_then(|a| a.iter_mut().find(|v2| v2.0 == v.dye))
    {
        row.1 -= need;
    }
    l.bots[idx] = next;
    l.bot_visibility.invalidate_stats(id);
    l.work.henna_draws += 1;
    l.work.henna_fees += sym.price as u64;
    l.work.clan_dyes += need as u64;
    Some(())
}

pub(super) fn arrive(
    l: &mut LivingWorld,
    w: &LoadedWorldData,
    store: Option<&Mutex<WorldStore>>,
    idx: usize,
    v: Visit,
    now: i64,
) {
    let success = if v.price > 0 {
        purchase_dyes(l, w, idx, v, now)
    } else {
        let Some(mut db) = store.and_then(|s| s.try_lock().ok()) else {
            return;
        };
        if !l.inventory_ready() {
            return;
        }
        let b = &l.bots[idx];
        if !b.bag.is_empty() || !l.owns_balances(b) {
            if !b.bag.is_empty() && !l.atomic_rows.contains_key(&b.id) {
                l.link_snapshot(b.id);
            }
            return;
        }
        draw(l, w, &mut db, idx, v, now)
    };
    if success.is_none() {
        l.work.henna_misses += 1;
        let b = &mut l.bots[idx];
        b.errand = None;
        leave_shop(b, now);
    }
}

#[cfg(test)]
mod tests;
