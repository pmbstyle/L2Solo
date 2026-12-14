'use strict';
// Thin JS facade over Rust `NativeMarketBuyerWaiters` via `l2-napi`.
const loadAddon = require('../../../NativeAddon').createRequiredLoader(['NativeMarketBuyerWaiters']);
const MAX_WANTS = 8, WAKES_PER_RECORD = 5;
const toU32 = v => (Number.isSafeInteger(Number(v)) && Number(v) > 0 && Number(v) <= 0xffffffff ? Number(v) : 0);
const toLine = l => ({
    lineId: Number.isSafeInteger(Number(l.lineId)) ? Number(l.lineId) : undefined, storeType: Math.trunc(Number(l.storeType) || 0),
    selfId: toU32(l.selfId), ownerId: Number.isSafeInteger(Number(l.ownerId)) ? Number(l.ownerId) : -1,
    town: l.town ? String(l.town) : undefined, enchant: Math.trunc(Number(l.enchant) || 0), count: Number(l.count), price: Number(l.price)
});
class MarketBuyerWaiters {
    constructor({ wake, capped = () => {} }) {
        if (typeof wake !== 'function') throw new TypeError('market buyer waiters require a wake');
        Object.assign(this, { wake, capped, native: new (loadAddon().NativeMarketBuyerWaiters)() });
    }
    get owners() {
        const n = this.native;
        return { get size() { return n.size().owners; }, has: id => n.containsOwner(Number(id)),
            get: id => { const c = n.ownerWantCount(Number(id)); return c ? { length: c } : undefined; } };
    }
    get items() { return { size: this.native.size().items }; }
    clear() { this.native.clear(); }
    size() { return this.native.size(); }
    remove(ownerId) { this.native.unregister(Number(ownerId)); }
    register(ownerId, wants = []) { if (this.native.register(Number(ownerId), wants.map(w => ({ itemId: toU32(w?.itemId), budget: Number(w?.budget) }))).capped) this.capped(); }
    recordChanged(record, previous = []) {
        if (Number(record?.storeType) !== 1) return [];
        const ownerId = Number(record.ownerId), excl = Number.isSafeInteger(ownerId) ? ownerId : undefined;
        const offers = this.native.diffRecordOffers(
            { ownerId, storeType: 1, town: record.town ? String(record.town) : undefined, lines: (record.lines || []).map(toLine) },
            (previous || []).filter(l => Number.isSafeInteger(l?.lineId)).map(toLine));
        const woken = [], held = [];
        try {
            for (const { itemId, price } of offers) {
                while (woken.length < WAKES_PER_RECORD) {
                    const batch = this.native.popWakesForPrice(itemId, price, excl, WAKES_PER_RECORD - woken.length);
                    if (!batch.length) break;
                    for (const cand of batch) {
                        if (woken.length < WAKES_PER_RECORD && this.wake(cand.ownerId, { itemId, price })) {
                            this.native.unregister(cand.ownerId); woken.push(cand.ownerId);
                        } else held.push(cand);
                    }
                }
                if (woken.length === WAKES_PER_RECORD) break;
            }
        } finally { if (held.length) this.native.restoreWaiters(held); }
        return woken;
    }
}
const Pricing = () => invoke('GameServer/Bot/Economy/MarketPricing');
function lineEvents(record, previous, board, wake, capped = () => {}) {
    const ownerId = Number(record.ownerId), old = new Map(previous.map(line => [line.lineId, line]));
    const soldOut = record.soldOut?.length ? new Set(record.soldOut.map(Number)) : null;
    if (record.botOwned && (record.lines.some(line => line.fills > Number(old.get(Number(line.lineId))?.fills ?? line.fills))
        || soldOut && previous.some(line => soldOut.has(Number(line.lineId))))) wake(ownerId, 'goal_done:line');
    if (Number(record.storeType) !== 1) return;
    const woken = new Set();
    for (const line of record.lines) {
        if (old.has(Number(line.lineId))) continue;
        let raised = 0;
        for (const other of board.lines(Number(line.selfId), 1, record.town)) {
            if (!(other.price > Number(line.price)) || !other.botOwned || other.ownerId === ownerId || woken.has(other.ownerId)) continue;
            const seen = other.pricing?.rival, sigma = other.pricing?.sigma;
            if (seen > 0 && sigma > 0) {
                const rival = board.first(Number(line.selfId), 1, { excludeOwner: other.ownerId, enchant: other.enchant });
                if (!(rival?.price > 0) || !Pricing().rivalMoved(seen, rival.price, sigma)) continue;
            }
            woken.add(other.ownerId);
            if (raised === WAKES_PER_RECORD) { capped(); continue; }
            raised++; wake(other.ownerId, 'line_undercut');
        }
    }
}
function recordClosed(previous, wake) { if (previous[0]?.botOwned) wake(Number(previous[0].ownerId), 'goal_done:line'); }
module.exports = { MarketBuyerWaiters, MAX_WANTS, lineEvents, recordClosed };
