'use strict';
const Uptime = require('../Population/Uptime');
const loadAddon = require('../../../NativeAddon').createRequiredLoader(['NativeTradeDemand']);

let engine = null, syncedStartedAt = null, syncedSupplyScale = null, mirror = null;
const validId = (id) => Number.isSafeInteger(id) && id > 0 && id !== 57 && id <= 0xffffffff;
const isReceipt = (id, qty, town, ts, enchant) =>
    validId(id) && typeof town === 'string' && Number.isSafeInteger(qty) && qty > 0 && Number.isFinite(ts) && enchant === 0;

function getEngine() {
    const startedAt = Number(Uptime.SERVER_STARTED_AT), raw = Number(invoke('GameServer/Bot/Economy/RateScale').supplyScale());
    const valid = Number.isFinite(raw) && raw > 0;
    if (!engine) return (engine = new (loadAddon().NativeTradeDemand)(syncedStartedAt = startedAt, syncedSupplyScale = valid ? raw : 1));
    if (startedAt !== syncedStartedAt) engine.setServerStartedAt(syncedStartedAt = startedAt);
    if (valid && raw !== syncedSupplyScale) engine.setSupplyScale(syncedSupplyScale = raw);
    return engine;
}
function formatRow(row) {
    const result = [`h:${row.selfId}`, row.deals];
    for (const entry of row.towns) result.push(entry.town, entry.units, entry.arrivals, entry.at);
    return result;
}
function toTradeRow(selfId, value) {
    const townsList = [];
    for (let at = 2; at + 3 < value.length; at += 4) {
        if (typeof value[at] === 'string' && value[at]) {
            townsList.push({ town: value[at], units: Number(value[at + 1]), arrivals: Number(value[at + 2]), at: Number(value[at + 3]) });
        }
    }
    return { selfId, deals: Number(value[1]), towns: townsList };
}
const replayMs = () => getEngine().replayMs();
// Public completed purchases, per item and town. No category rate,
// listing count, foreign bag or wallet is a source of customer demand.
function deal(id, quantity, town, timestamp, enchant = 0) {
    const numId = Number(id), qty = Number(quantity), ts = Number(timestamp);
    const updated = isReceipt(numId, qty, town, ts, enchant) && getEngine().deal(numId, qty, town, ts, enchant);
    return updated ? formatRow(updated) : null;
}
const rows = () => getEngine().export().map(formatRow);
function forecast(id, town = null, timestamp = Date.now()) {
    const numId = Number(id), ts = Number(timestamp);
    if (!validId(numId) || !Number.isFinite(ts)) return null;
    const inst = getEngine(), townArg = town ? String(town) : undefined;
    let fc = null;
    if (mirror) {
        const value = mirror()?.get(`h:${numId}`);
        if (!value || !(Number(value[1]) >= 2)) return null;
        fc = inst.forecastRow(toTradeRow(numId, value), townArg, ts);
    } else {
        fc = inst.forecast(numId, townArg, ts);
    }
    return fc ? Object.assign(fc, { town: town ?? null }) : null;
}
function towns(id, timestamp = Date.now()) {
    const numId = Number(id), ts = Number(timestamp);
    if (!validId(numId) || !Number.isFinite(ts)) return [];
    const inst = getEngine();
    if (!mirror) return inst.towns(numId, ts);
    const value = mirror()?.get(`h:${numId}`);
    return (value && Number(value[1]) >= 2) ? inst.townsRow(toTradeRow(numId, value), ts) : [];
}
// Replay interleaved board and fixed-shop receipts in timestamp order.
// These aggregates expose item flow, never buyers, wallets or private wants.
function load(inputRows) {
    const receipts = [];
    for (const row of inputRows || []) {
        const selfId = Number(row?.selfId), quantity = Number(row?.quantity), occurredAt = Number(row?.occurredAt), enchant = row?.enchant ?? null;
        if (isReceipt(selfId, quantity, row?.town, occurredAt, enchant)) receipts.push({ selfId, quantity, town: row.town, occurredAt, enchant });
    }
    if (receipts.length) getEngine().load(receipts);
}
const useTable = (source) => { mirror = source; engine?.reset(); };
const reset = () => { mirror = null; engine?.reset(); };
module.exports = { deal, rows, forecast, towns, reset, replayMs, useTable, load };
