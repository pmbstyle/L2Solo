'use strict';

const NativeAddon = require('../../NativeAddon');

const requireTradeAddon = NativeAddon.createRequiredLoader([
    'NativeBuyInterestIndex',
    'tradeBuyInterestQuantities'
]);

const EMPTY = Object.freeze([]);

function toCurveTuple(pt) {
    return Object.freeze([pt.price, pt.backed, pt.conditional, pt.buyers]);
}

function fromCurveTuple(arr) {
    return { price: Number(arr[0]), backed: Number(arr[1]), conditional: Number(arr[2]), buyers: Number(arr[3]) };
}

function toSnapshotView(raw) {
    if (!raw) return null;
    return {
        points: raw.points.map(toCurveTuple),
        own: raw.own.length ? raw.own.map(toCurveTuple) : EMPTY,
        revision: raw.revision
    };
}

class BuyInterestIndex {
    constructor() {
        const addon = requireTradeAddon();
        const native = new addon.NativeBuyInterestIndex();
        this._native = native;
        this.items = {
            get size() {
                return native.itemCount();
            }
        };
    }

    clear() {
        this._native.clear();
    }

    change(line, step) {
        if (!line || typeof line.town !== 'string' || !line.town) return;
        const count = Number(line.count);
        const price = Number(line.price);
        const ownerId = Number(line.ownerId);
        if (!Number.isFinite(price) || price <= 0 || !Number.isSafeInteger(count) || count <= 0
            || !Number.isSafeInteger(ownerId) || ownerId <= 0) return;
        this._native.change({
            recordId: Number(line.recordId),
            lineId: Number(line.lineId),
            revision: line.revision == null ? undefined : Number(line.revision),
            ownerId,
            selfId: Number(line.selfId) || 0,
            enchant: Number(line.enchant) || 0,
            town: line.town,
            storeType: Number(line.storeType) || 0,
            count,
            price,
            custodyPolicy: Number(line.custodyPolicy) || 0
        }, Number(step) || 0);
    }

    towns(selfId) {
        return this._native.towns(Number(selfId) || 0);
    }

    snapshot(selfId, town, excludeOwner = 0) {
        if (!town) return null;
        return toSnapshotView(this._native.snapshot(Number(selfId) || 0, String(town), Number(excludeOwner) || 0));
    }
}

function quantities(view, price) {
    if (!view || !(price > 0) || !Number.isFinite(price)) return null;
    const points = (view.points || EMPTY).map(fromCurveTuple);
    const own = (view.own || EMPTY).map(fromCurveTuple);
    return requireTradeAddon().tradeBuyInterestQuantities(points, own, Number(price));
}

module.exports = { BuyInterestIndex, quantities, toSnapshotView };
