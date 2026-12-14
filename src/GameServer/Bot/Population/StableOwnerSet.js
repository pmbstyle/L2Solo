'use strict';

// Private reverse dependencies only: callers mutate membership between their
// synchronous fanout loops. Append and stable deletion keep Set insertion order.
const addon = require('../../../NativeAddon').createRequiredLoader(['BotPopOwnerSet'])();

class StableOwnerSet {
    constructor(input = []) {
        this._native = new addon.BotPopOwnerSet();
        this.fallback = null;
        for (const value of input) this.add(value);
    }

    get size() { return this.fallback ? this.fallback.size : this._native.size(); }
    has(value) { return this.fallback ? this.fallback.has(value) : (typeof value === 'number' && this._native.has(value)); }

    add(value) {
        if (this.fallback) { this.fallback.add(value); return this; }
        if (typeof value !== 'number' || !this._native.add(value)) {
            this.fallback = new Set(this);
            this._native.clear();
            this.fallback.add(value);
        }
        return this;
    }

    delete(value) {
        return this.fallback ? this.fallback.delete(value) : (typeof value === 'number' && this._native.delete(value));
    }

    *[Symbol.iterator]() {
        if (this.fallback) { yield* this.fallback; return; }
        yield* this._native.values();
    }
}

class StableOwnerMap extends Map {
    set(key, values) { return super.set(key, values instanceof Set ? new StableOwnerSet(values) : values); }
}

module.exports = { StableOwnerSet, StableOwnerMap };
