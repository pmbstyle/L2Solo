'use strict';

const NativeAddon = require('../../NativeAddon');
const { toSnapshotView } = require('./BuyInterestIndex');

const requireTradeAddon = NativeAddon.createRequiredLoader(['NativeBoardIndex']);

const SELL = 1;
const BUY = 3;
const EMPTY = Object.freeze([]);

function compareLines(left, right) {
    const price = left.storeType === BUY ? right.price - left.price : left.price - right.price;
    return price
        || Number(left.botOwned) - Number(right.botOwned)
        || left.recordId - right.recordId
        || left.lineId - right.lineId;
}

function rowOf(record, escrowAdena = record.escrowAdena, database = record.lines || record.items || []) {
    const lines = [];
    for (const line of record.lines || record.items || []) {
        const count = Number(line.count);
        if (!(count > 0)) continue;
        lines.push([Number(line.afkTradeLineId ?? line.id), Number(line.selfId), Number(line.enchant || 0), count,
            Number(line.price), line.pricing || null, Number(line.fills || 0)]);
    }
    const row = [Number(record.shopId ?? record.id), String(record.kind || 'shop'), Number(record.storeType),
        Number(record.ownerId), record.town || null, record.botOwned === true ? 1 : 0, lines,
        Number(record.revision ?? record.afkTradeRevision) || null, Number(record.custodyPolicy || 0),
        Number(record.storeType) === BUY ? Math.max(0, Number(escrowAdena || 0)) : 0];
    const soldOut = [];
    for (const line of database) {
        if (!(Number(line.count) > 0) && Number(line.fills || 0) > 0) soldOut.push(Number(line.afkTradeLineId ?? line.id));
    }
    if (soldOut.length) row.push(soldOut);
    return row;
}

function escrowOf(row) {
    return Number(row?.[9] || 0);
}

function recordOf(row) {
    return {
        id: Number(row[0]), kind: row[1], storeType: Number(row[2]), ownerId: Number(row[3]), town: row[4] || null,
        botOwned: row[5] === 1 || row[5] === true,
        revision: row[7] ?? null, custodyPolicy: Number(row[8] || 0), ...(row[10] ? { soldOut: row[10] } : {}),
        lines: (row[6] || []).map(([lineId, selfId, enchant, count, price, pricing, fills]) => ({
            lineId, selfId, enchant, count, price, ...(pricing ? { pricing } : {}), fills: Number(fills || 0)
        }))
    };
}

function offerFields(line, town = null) {
    const selling = line.storeType === SELL;
    return {
        sourceType: selling
            ? (line.botOwned ? 'afk_bot_store' : 'afk_player_store')
            : (line.botOwned ? 'afk_bot_buy_store' : 'afk_player_buy_store'),
        sourceId: line.ownerId,
        sellerKind: line.botOwned ? 'bot' : 'player',
        playerPriority: !line.botOwned,
        town: line.town || town,
        recordKind: line.kind, conditional: line.custodyPolicy === 1, backed: line.custodyPolicy !== 1,
        recordId: line.recordId,
        expectedRevision: line.revision,
        lineId: line.lineId,
        selfId: line.selfId,
        price: line.price,
        count: line.count,
        enchant: line.enchant,
        available: true
    };
}

let indexSerial = 0;
function nextSerial() {
    if (indexSerial === Number.MAX_SAFE_INTEGER) throw new Error('board_revision_exhausted');
    return ++indexSerial;
}

class BoardIndex {
    constructor({ groupOf = null } = {}) {
        const addon = requireTradeAddon();
        this.serial = nextSerial();
        this.epoch = 0;
        this.ownerChangeObserver = null;
        this.groupOf = groupOf;
        this._refs = new Map();
        this._recordLines = new Map();
        this._groupCache = new Map();
        const native = new addon.NativeBoardIndex(this.serial, Boolean(groupOf));
        this._native = native;
        const self = this;
        this.records = {
            get(recordId) {
                const id = Number(recordId);
                if (!Number.isSafeInteger(id)) return undefined;
                const rows = native.recordLines(id);
                return rows ? self._hydrateList(rows) : undefined;
            },
            has(recordId) {
                const id = Number(recordId);
                return Number.isSafeInteger(id) && native.recordLines(id) !== null;
            },
            keys() {
                return native.recordIds().values();
            },
            get size() {
                return native.size();
            },
            *[Symbol.iterator]() {
                for (const id of native.recordIds()) {
                    const rows = native.recordLines(id);
                    if (rows) yield [id, self._hydrateList(rows)];
                }
            }
        };
        this.owners = {
            has(ownerId) {
                const id = Number(ownerId);
                return Number.isSafeInteger(id) && native.hasOwner(id);
            },
            get(ownerId) {
                const id = Number(ownerId);
                if (!Number.isSafeInteger(id)) return undefined;
                const ids = native.ownerRecordIds(id);
                return ids ? new Set(ids) : undefined;
            },
            get size() {
                return native.ownerCount();
            }
        };
        this.backedBuys = {
            get size() {
                return native.backedBuysSize();
            },
            get(selfId) {
                const rows = native.backedBids(Number(selfId) || 0);
                return rows.length ? self._hydrateList(rows) : undefined;
            }
        };
        this.buyInterest = {
            snapshot(selfId, town, excludeOwner = 0) {
                return self.demandSnapshot(selfId, town, excludeOwner);
            },
            towns(selfId) {
                return self.demandTowns(selfId);
            },
            items: {
                get size() {
                    return native.buyInterestItemCount();
                }
            }
        };
        const makeTownItemsView = (storeType) => ({
            get(town) {
                const ids = native.townItemIdsExact(storeType, town === null ? null : String(town));
                return ids.length ? ids : undefined;
            },
            has(town) {
                return native.townItemIdsExact(storeType, town === null ? null : String(town)).length > 0;
            },
            keys() {
                return native.townItemKeys(storeType).values();
            },
            get size() {
                return native.townItemKeys(storeType).length;
            }
        });
        this.townItems = {
            get(storeType) {
                const st = Number(storeType);
                return st === SELL || st === BUY ? makeTownItemsView(st) : undefined;
            },
            *values() {
                yield makeTownItemsView(SELL);
                yield makeTownItemsView(BUY);
            }
        };
        const makeSidesView = (storeType) => ({
            keys() {
                return native.selfIds(storeType).values();
            },
            *[Symbol.iterator]() {
                for (const id of native.selfIds(storeType)) {
                    yield [id, {
                        towns: {
                            keys() {
                                return native.towns(id, storeType).values();
                            }
                        }
                    }];
                }
            }
        });
        this.sides = {
            get(storeType) {
                const st = Number(storeType);
                return st === SELL || st === BUY ? makeSidesView(st) : undefined;
            }
        };
    }

    _groupFor(selfId) {
        if (!this.groupOf) return null;
        const id = Number(selfId);
        let group = this._groupCache.get(id);
        if (group === undefined) {
            const raw = this.groupOf(id);
            group = raw == null ? null : String(raw);
            this._groupCache.set(id, group);
        }
        return group;
    }

    _hydrate(raw, overrideRef = undefined) {
        if (!raw) return null;
        if (overrideRef === undefined) {
            const cached = this._recordLines.get(raw.recordId)?.get(raw.lineId);
            if (cached) return cached;
        }
        const ref = overrideRef !== undefined ? overrideRef : (this._refs.get(raw.recordId) ?? null);
        const out = {
            recordId: raw.recordId,
            revision: raw.revision ?? null,
            custodyPolicy: raw.custodyPolicy,
            lineId: raw.lineId,
            kind: raw.kind,
            storeType: raw.storeType,
            ownerId: raw.ownerId,
            town: raw.town ?? null,
            botOwned: raw.botOwned,
            selfId: raw.selfId,
            enchant: raw.enchant,
            count: raw.count,
            price: raw.price,
            fills: raw.fills,
            ref
        };
        if (raw.pricingJson != null) out.pricing = JSON.parse(raw.pricingJson);
        return out;
    }

    _cacheRecordLines(recordId, raws, ref) {
        if (!raws || !raws.length) {
            this._recordLines.delete(recordId);
            return EMPTY;
        }
        const byLineId = new Map();
        const hydrated = [];
        for (const raw of raws) {
            const obj = this._hydrate(raw, ref);
            byLineId.set(raw.lineId, obj);
            hydrated.push(obj);
        }
        this._recordLines.set(recordId, byLineId);
        return hydrated;
    }

    _hydrateList(raws, overrideRef = undefined) {
        if (!raws || !raws.length) return EMPTY;
        return raws.map(r => this._hydrate(r, overrideRef));
    }

    clear() {
        if (this.epoch === Number.MAX_SAFE_INTEGER) {
            this.serial = nextSerial();
            this.epoch = 0;
            this._native.clear(this.serial);
        } else {
            this.epoch++;
            this._native.clear(null);
        }
        this._refs.clear();
        this._recordLines.clear();
    }

    itemRevision(selfId) {
        return this._native.itemRevision(Number(selfId) || 0);
    }

    itemFingerprint(selfId) {
        return this._native.itemFingerprint(Number(selfId) || 0);
    }

    itemIdsFingerprint(storeType) {
        return this._native.itemIdsFingerprint(Number(storeType) || 0);
    }

    groupFingerprint(scope) {
        return this._native.groupFingerprint(String(scope));
    }

    writeItemRevision(selfId, target, offset = 0) {
        const parts = this._native.itemRevisionParts(Number(selfId) || 0);
        target[offset] = parts[0];
        target[offset + 1] = parts[1];
        target[offset + 2] = parts[2];
        target[offset + 3] = parts[3];
        return true;
    }

    setOwnerChangeObserver(observer) {
        this.ownerChangeObserver = observer || null;
    }

    put(record, ref = null) {
        const id = Number(record.id);
        const prevRef = this._refs.get(id) ?? null;
        const lines = [];
        for (const source of record.lines || []) {
            const count = Number(source.count);
            const price = Number(source.price);
            if (!(count > 0)) continue;
            const selfId = Number(source.selfId);
            const rawLineId = Number(source.lineId);
            lines.push({
                lineId: Number.isSafeInteger(rawLineId) ? rawLineId : 0,
                selfId,
                enchant: Number(source.enchant || 0),
                count,
                price,
                pricingJson: source.pricing ? JSON.stringify(source.pricing) : undefined,
                fills: Number(source.fills || 0),
                group: this._groupFor(selfId) ?? undefined
            });
        }
        const outcome = this._native.put({
            id,
            kind: String(record.kind || 'shop'),
            storeType: Number(record.storeType),
            ownerId: Number(record.ownerId),
            town: record.town || undefined,
            botOwned: record.botOwned === true,
            revision: record.revision == null ? undefined : Number(record.revision),
            custodyPolicy: Number(record.custodyPolicy || 0),
            lines
        });
        if (outcome.next.length > 0) this._refs.set(id, ref);
        else this._refs.delete(id);
        const prevHydrated = this.ownerChangeObserver ? this._hydrateList(outcome.previous, prevRef) : null;
        const nextHydrated = this._cacheRecordLines(id, outcome.next, ref);
        if (this.ownerChangeObserver) {
            this.ownerChangeObserver(prevHydrated, nextHydrated, this);
        }
    }

    remove(recordId, replacing = false) {
        const id = Number(recordId);
        if (!Number.isSafeInteger(id)) return;
        const prevRef = this._refs.get(id) ?? null;
        const removed = this._native.remove(id, Boolean(replacing));
        if (!removed) return;
        const prevHydrated = !replacing && this.ownerChangeObserver ? this._hydrateList(removed, prevRef) : null;
        this._refs.delete(id);
        this._recordLines.delete(id);
        if (!replacing && this.ownerChangeObserver) {
            this.ownerChangeObserver(prevHydrated, EMPTY, this);
        }
    }

    list(selfId, storeType, town = null) {
        return this._hydrateList(this._native.list(Number(selfId) || 0, Number(storeType) || 0, town || null));
    }

    *lines(selfId, storeType, town = null) {
        const rows = this._native.list(Number(selfId) || 0, Number(storeType) || 0, town || null);
        for (const row of rows) yield this._hydrate(row);
    }

    *itemIds(storeType, town = null, start = 0, reverse = false) {
        const ids = this._native.itemIds(Number(storeType) || 0, town || null, Number(start) || 0, Boolean(reverse));
        for (const id of ids) yield id;
    }

    lineLists(selfId, storeType, town = null) {
        const [left, right] = this._native.lineLists(Number(selfId) || 0, Number(storeType) || 0, town || null);
        return [this._hydrateList(left), this._hydrateList(right)];
    }

    *page(storeType, { town = null, selfId = 0, cursor = null } = {}) {
        const curSelfId = cursor?.selfId == null ? null : Number(cursor.selfId) || 0;
        const curN = cursor?.n == null ? 0 : Math.max(0, Math.floor(Number(cursor.n) || 0));
        const items = this._native.pageSlice(
            Number(storeType) || 0,
            town || null,
            Number(selfId) || 0,
            curSelfId,
            curN,
            0
        );
        for (const item of items) {
            yield { line: this._hydrate(item.line), cursor: { selfId: item.selfId, n: item.n } };
        }
    }

    previousCursor(storeType, { town = null, selfId = 0, cursor = null, count = 20 } = {}) {
        if (!cursor) return null;
        return this._native.previousCursor(
            Number(storeType) || 0,
            town || null,
            Number(selfId) || 0,
            Number(cursor.selfId) || 0,
            Math.max(0, Math.floor(Number(cursor.n) || 0)),
            Math.max(1, Math.floor(Number(count) || 20))
        );
    }

    first(selfId, storeType, { town = null, excludeOwner = 0, enchant = null, accept = null } = {}) {
        if (!accept) {
            return this._hydrate(this._native.firstFiltered(
                Number(selfId) || 0,
                Number(storeType) || 0,
                town || null,
                Number(excludeOwner) || 0,
                enchant === null ? null : Number(enchant)
            ));
        }
        for (const line of this.list(selfId, storeType, town)) {
            if (excludeOwner && line.ownerId === Number(excludeOwner)) continue;
            if (enchant !== null && line.enchant !== Number(enchant)) continue;
            if (!accept(line)) continue;
            return line;
        }
        return null;
    }

    backedBids(selfId) {
        return this._hydrateList(this._native.backedBids(Number(selfId) || 0));
    }

    demandSnapshot(selfId, town, excludeOwner = 0) {
        if (!town) return null;
        return toSnapshotView(this._native.demandSnapshot(
            Number(selfId) || 0,
            String(town),
            Number(excludeOwner) || 0
        ));
    }

    demandTowns(selfId) {
        return this._native.demandTowns(Number(selfId) || 0);
    }

    heads(selfId, storeType, { towns = null, excludeOwner = 0, accept = null, maxInspected = Infinity } = {}) {
        if (!accept) {
            const max = Number.isFinite(maxInspected) ? Math.max(0, Math.floor(maxInspected)) : null;
            const rows = this._native.headsFiltered(
                Number(selfId) || 0,
                Number(storeType) || 0,
                towns ? towns.map(String) : null,
                Number(excludeOwner) || 0,
                max
            );
            return rows.map(r => this._hydrate(r));
        }
        const keys = towns ? [...new Set([...towns, null])] : this.towns(selfId, storeType);
        const heads = [];
        let inspected = 0;
        for (const key of keys) {
            const list = this._native.townLines(Number(selfId) || 0, Number(storeType) || 0, key == null ? null : String(key));
            for (const raw of list) {
                if (inspected++ >= maxInspected) return heads;
                if (excludeOwner && raw.ownerId === Number(excludeOwner)) continue;
                const line = this._hydrate(raw);
                if (!accept(line)) continue;
                heads.push(line);
                break;
            }
        }
        return heads;
    }

    selfIds(storeType) {
        return this._native.selfIds(Number(storeType) || 0);
    }

    towns(selfId, storeType) {
        return this._native.towns(Number(selfId) || 0, Number(storeType) || 0);
    }

    get size() {
        return this._native.size();
    }

    ownerLines(ownerId) {
        return this._hydrateList(this._native.ownerLines(Number(ownerId) || 0));
    }

    linesIn(group) {
        return this._native.linesIn(String(group));
    }

    ownersForCounter(counter) {
        return this._native.ownersForCounter(String(counter));
    }

    follower() {
        return {
            reset: () => this.clear(),
            put: (key, row) => { if (!String(key).startsWith('w:')) this.put(recordOf(row)); },
            remove: (key) => { if (!String(key).startsWith('w:')) this.remove(key); }
        };
    }
}

module.exports = { BoardIndex, SELL, BUY, compareLines, offerFields, rowOf, recordOf, escrowOf };
