'use strict';

const CharacterLocationIndex = require('../../World/CharacterLocationIndex');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'BotSpotOccupancyIndex',
    'botSpotOccStateKey',
    'botSpotOccOccupiedSpotId'
])();

const providers = new WeakMap();
const truthyStr = (v) => (v ? String(v) : undefined);
const strOpt = (v) => (v === null || v === undefined ? undefined : String(v));

function stateKey(state = {}) {
    return addon.botSpotOccStateKey(truthyStr(state.characterId), truthyStr(state.name), truthyStr(state.stats?.generatedIndex));
}

function occupiedSpotId(state = {}) {
    return addon.botSpotOccOccupiedSpotId(strOpt(state.activity), truthyStr(state.stats?.travel?.spotId), truthyStr(state.spotId)) ?? null;
}

class SpotOccupancyIndex {
    constructor({ locationIndex = null } = {}) {
        if (locationIndex !== null && (!(locationIndex instanceof CharacterLocationIndex)
            || locationIndex.legacyStateCache !== true)) throw new TypeError('invalid_occupancy_source_index');
        const index = locationIndex ?? new CharacterLocationIndex({ legacyStateCache: true });
        const native = new addon.BotSpotOccupancyIndex();
        providers.set(this, { index, ownsSources: locationIndex === null, native, records: new Map() });
        Object.defineProperty(this, 'locationIndex', { value: index, enumerable: true });
        this.places = { get size() { return native.ownersSize(); } };
    }

    bump(spotId) { providers.get(this).native.bump(truthyStr(spotId)); }

    spotVersion(spotId) { return providers.get(this).native.spotVersion(truthyStr(spotId)); }

    update(state, options = {}) {
        const key = stateKey(state);
        const { index, ownsSources, native } = providers.get(this);
        if (ownsSources) {
            if (state === undefined) {
                this.remove(key);
                native.setEmptyPlace(key);
                return;
            }
            const record = { id: key, source: state, phase: 'hot' };
            index.setSource(key, 'state', record, { indexed: false });
            this.updateRecord(record);
            return;
        }
        const id = Object.prototype.hasOwnProperty.call(options, 'sourceId')
            ? options.sourceId : Number(state?.characterId || 0);
        const record = index.getSource(id, 'state');
        if (!record || !Object.is(record.source, state)) return false;
        return this.updateRecord(record);
    }

    updateRecord(record) {
        const { index, native, records } = providers.get(this);
        if (!record || index.getSource(record.id, 'state') !== record) return false;
        const state = record.source;
        const key = stateKey(state);
        records.set(key, record);
        native.updateState(key, strOpt(state?.activity), truthyStr(state?.stats?.travel?.spotId), truthyStr(state?.spotId));
        return true;
    }

    removePlace(key, moved = true) {
        const { native, records } = providers.get(this);
        const record = records.get(key);
        const removed = native.removePlace(String(key ?? ''), Boolean(moved));
        if (!removed) return undefined;
        records.delete(key);
        return { record: record || null, spotId: removed.spotId ?? null, get state() { return record?.source; } };
    }

    remove(key) {
        const place = this.removePlace(key);
        const { index, ownsSources } = providers.get(this);
        if (ownsSources && place?.record && index.getSource(place.record.id, 'state') === place.record) {
            index.removeSource(place.record.id, 'state', place.record.source);
        }
    }

    removeRecord(record) {
        if (!record) return false;
        const { index, records } = providers.get(this);
        const key = stateKey(record.source);
        if (records.get(key) !== record) return false;
        const current = index.getSource(record.id, 'state');
        if (current !== null && current !== record) return false;
        this.remove(key);
        return true;
    }

    *members(spotId, kind) {
        if (kind !== 'physical') throw new TypeError('invalid_occupancy_membership');
        const { index, native, records } = providers.get(this);
        for (const key of native.memberKeys(truthyStr(spotId))) {
            const record = records.get(key);
            if (record && index.getSource(record.id, 'state') === record) yield [key, record.source];
        }
    }

    physicalCount(spotId, { excludeKeys = null, excludeKey = null, standingOnly = false } = {}) {
        const { ownsSources, native } = providers.get(this);
        if (ownsSources) {
            const exKey = excludeKey === null || excludeKey === undefined ? undefined : String(excludeKey);
            const exKeys = excludeKeys ? Array.from(excludeKeys, String) : undefined;
            return native.physicalCount(truthyStr(spotId), exKey, exKeys, Boolean(standingOnly));
        }
        let count = 0;
        for (const [key, state] of this.members(spotId, 'physical')) {
            if (!(standingOnly && state?.activity === 'traveling') && key !== excludeKey && !excludeKeys?.has(key)) count++;
        }
        return count;
    }

    physicalSize(spotId, excludeKey = null) {
        const ex = excludeKey === null || excludeKey === undefined ? undefined : String(excludeKey);
        return providers.get(this).native.physicalSize(truthyStr(spotId), ex);
    }

    spotIds() { return providers.get(this).native.spotIds().values(); }

    size() { return providers.get(this).native.size(); }

    clear() {
        const { index, ownsSources, native, records } = providers.get(this);
        native.clear();
        records.clear();
        if (ownsSources) index.clearSourceView('state');
    }
}

function huntersOn(index, spotId, state = null) {
    if (!index || !spotId) return 1;
    const entry = providers.get(index);
    if (entry) {
        return state
            ? entry.native.huntersOnState(String(spotId), truthyStr(state.characterId), truthyStr(state.name), truthyStr(state.stats?.generatedIndex))
            : entry.native.huntersOn(String(spotId), undefined);
    }
    if (!state) return Math.max(1, index.physicalSize(spotId));
    return index.physicalSize(spotId, stateKey(state)) + 1;
}

module.exports = { SpotOccupancyIndex, stateKey, occupiedSpotId, huntersOn };
