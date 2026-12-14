'use strict';
const { SpotOccupancyIndex, stateKey } = require('./SpotOccupancyIndex');
const ShopPlaces = require('../Economy/ShopPlaces');
const Diagnostics = require('../Economy/EconomyDiagnostics');
const CharacterLocationIndex = require('../../World/CharacterLocationIndex');
const CharacterStateSources = require('../../World/CharacterStateSources');
const SparseNumericStorage = require('./SparseNumericStorage');
const loadNative = require('../../../NativeAddon').createRequiredLoader(['PopStCocLifeIndex']);
const { stateLocation, spatialState } = CharacterStateSources;

let cachedAddon = null;
const requireNative = () => (cachedAddon ||= loadNative());

function* stateValues(records) {
    for (const record of records) yield record.source;
}

function* stateEntries(records) {
    for (const [id, record] of records) yield [id, record.source];
}

class LifeStateCache extends Map {
    constructor({ locationIndex = new CharacterLocationIndex({ legacyStateCache: true }), workerProjectorRole = null } = {}) {
        super();
        if (!(locationIndex instanceof CharacterLocationIndex) || locationIndex.legacyStateCache !== true) {
            throw new TypeError('invalid_life_location_index');
        }
        const Runtime = workerProjectorRole !== null ? require('../../World/CharacterLocationRuntime') : null;
        if (workerProjectorRole !== null && !Runtime.isWorkerProjectorRole(workerProjectorRole, locationIndex)) {
            throw new TypeError('invalid_worker_projector_role');
        }
        CharacterStateSources.registerCacheOwner(locationIndex, this, workerProjectorRole !== null ? {
            role: workerProjectorRole,
            isCurrent: () => Runtime.isWorkerProjectorRole(workerProjectorRole, locationIndex),
            onMutation: () => { this.revision++; }
        } : null);
        if (workerProjectorRole !== null) {
            CharacterStateSources.issueNativeGrant(locationIndex, this, workerProjectorRole,
                String(require('worker_threads').workerData?.workerEpoch || 'cold-worker'));
        }
        Object.defineProperty(this, 'locationIndex', { value: locationIndex, enumerable: true });
        this.revision = 0;
        // Newest updatedAt first; equal times keep Map order (first insertion),
        // as a stable sort of values() would. Kept in place on every write:
        // a commit moves one entry instead of re-sorting the whole population.
        const index = (this.index = new (requireNative().PopStCocLifeIndex)());
        this.occupancy = new SpotOccupancyIndex({ locationIndex });
        // Walkers (ColdTrip): cold bots running the last part of
        // a trip to a spot, by id -> travel.run { from, to, startAt, endAt }.
        // Kept on every write like the cells; read only by walkersNear.
        this._walkersView = { get size() { return index.walkerCount(); } };
        this.publicationListeners = new Set();
    }

    get walkers() {
        return this._walkersView;
    }

    publish(packet) {
        for (const subscription of this.publicationListeners) {
            if (!subscription.active) continue;
            try { subscription.listener(packet); }
            catch (error) { global.utils?.infoWarn?.('BotLife', 'publication listener failed: %s', error?.message || error); }
        }
    }

    subscribePublications(listener, { replay = false } = {}) {
        if (typeof listener !== 'function') throw new TypeError('invalid_life_publication_listener');
        const subscription = { listener, active: true, handle: null };
        this.publicationListeners.add(subscription);
        if (replay) {
            const iterator = this.entries();
            let remaining = this.size;
            const page = () => {
                subscription.handle = null;
                let inspected = 0;
                while (subscription.active && remaining > 0 && inspected++ < 64) {
                    const next = iterator.next(); remaining--;
                    if (next.done) { remaining = 0; break; }
                    const [characterId, state] = next.value;
                    if (this.get(characterId) !== state) continue;
                    try { listener({ characterId, state, previousState: null, kind: 'put' }); }
                    catch (error) { global.utils?.infoWarn?.('BotLife', 'publication replay failed: %s', error?.message || error); }
                }
                if (subscription.active && remaining > 0) subscription.handle = setImmediate(page);
            };
            subscription.handle = setImmediate(page);
        }
        return () => {
            subscription.active = false;
            if (subscription.handle) clearImmediate(subscription.handle);
            this.publicationListeners.delete(subscription);
        };
    }

    passiveWorkerStateSources(role) {
        const Runtime = require('../../World/CharacterLocationRuntime');
        if (!Runtime.isWorkerProjectorRole(role, this.locationIndex)) throw new TypeError('invalid_worker_projector_role');
        if (this.index.hasEffects() || this.occupancy.places.size) {
            throw new TypeError('worker_passive_cache_effects_not_empty');
        }
        return CharacterStateSources.passiveForCache(this.locationIndex, this);
    }

    checkWritable() {
        if (CharacterStateSources.cacheAttached(this.locationIndex, this)) throw new TypeError('worker_passive_state_write');
    }

    get(id) {
        return this.locationIndex.getSource(id, 'state')?.source;
    }

    has(id) {
        return this.locationIndex.getSource(id, 'state') !== null;
    }

    get size() {
        return this.locationIndex.sourceSize('state');
    }

    keys() {
        return this.locationIndex.sourceKeys('state');
    }

    values() {
        return stateValues(this.locationIndex.sourceValues('state'));
    }

    entries() {
        return stateEntries(this.locationIndex.sourceEntries('state'));
    }

    [Symbol.iterator]() {
        return this.entries();
    }

    forEach(callback, thisArg) {
        if (typeof callback !== 'function') throw new TypeError('invalid_cache_callback');
        for (const [id, record] of this.locationIndex.sourceEntries('state')) {
            Reflect.apply(callback, thisArg, [record.source, id, this]);
        }
    }

    removeLocation(id) {
        this.checkWritable();
        const record = this.locationIndex.getSource(id, 'state');
        return record ? this.locationIndex.removeSource(id, 'state', record.source) : false;
    }

    set(id, state) {
        this.checkWritable();
        const previous = this.get(id);
        // Accepted incoming is projected only by the SQL rows of meeting and
        // cold commit replies. A snapshot rebuilt from life-state columns has
        // no field; it keeps the cached amount instead of erasing it.
        if (state && typeof state === 'object' && state.acceptedIncoming === undefined && previous?.acceptedIncoming) {
            state.acceptedIncoming = previous.acceptedIncoming;
            if (previous.incomingPending) state.incomingPending = true;
        }
        if (previous && stateKey(previous) !== stateKey(state)) this.occupancy.remove(stateKey(previous));
        const objectSource = state !== null && (typeof state === 'object' || typeof state === 'function');
        const indexed = objectSource && spatialState(state);
        const current = this.locationIndex.getSource(id, 'state');
        if (current && Object.is(current.source, state)) {
            this.locationIndex.updateSource(id, 'state', state, { indexed });
        } else {
            this.locationIndex.setSource(id, 'state', { id, source: state,
                // Geometry tag only; authoritative phase stays on the source.
                get phase() { return objectSource && state.phase === 'cold' ? 'cold' : 'hot'; },
                loc: () => stateLocation(state) }, { indexed });
        }
        this.occupancy.update(state, { sourceId: id });
        ShopPlaces.syncState(id, state);
        const run = state.phase === 'cold' && state.activity === 'traveling' ? state.stats?.travel?.run : null;
        this.index.upsert(Number(id), Number(state.updatedAt || 0), run ? {
            fromX: Number(run.from?.locX), fromY: Number(run.from?.locY),
            toX: Number(run.to?.locX), toY: Number(run.to?.locY),
            startAt: Number(run.startAt), endAt: Number(run.endAt)
        } : undefined);
        this.revision++;
        // Compact numeric storage after admission; normalization and structured clone
        // can recreate holey backing arrays. Values and publication stay unchanged.
        try { SparseNumericStorage.compactState(state); }
        catch (error) {
            try { global.utils?.infoWarn?.('BotLife', 'numeric storage hint skipped: %s', error?.message || error); }
            catch (_) { /* Storage hints never reject an admitted state. */ }
        }
        this.publish({ characterId: id, state, previousState: previous || null, kind: 'put' });
        return this;
    }

    delete(id) {
        this.checkWritable();
        const record = this.locationIndex.getSource(id, 'state');
        const removed = this.removeLocation(id);
        this.index.remove(Number(id));
        if (record) this.occupancy.remove(stateKey(record.source));
        ShopPlaces.release(ShopPlaces.stateOwner(id));
        if (removed) {
            this.revision++;
            this.publish({ characterId: id, state: null, previousState: record?.source || null, kind: 'remove' });
        }
        return removed;
    }

    clear() {
        this.checkWritable();
        this.locationIndex.clearSourceView('state');
        this.index.clear();
        this.occupancy.clear();
        ShopPlaces.releaseStates();
        this.revision++;
        this.publish({ characterId: null, state: null, previousState: null, kind: 'reset' });
    }

    recent(limit) {
        const ids = this.index.recentIds(limit === undefined ? undefined : Number(limit));
        return ids.map((id) => this.get(id));
    }

    // Walkers whose place on their run at `timestamp` (the straight-line
    // estimate between its ends) is within `radius` of `loc`. One pass over the
    // walkers, nothing stored: positions exist only while this asks. The
    // counter shows the pass size per scan: a cell index of the runs pays only
    // when it grows (recompute map, LifeStateCache walkers).
    walkersNear(loc, radius, timestamp) {
        const res = this.index.walkersNear(Number(loc.locX), Number(loc.locY), Number(radius), Number(timestamp));
        Diagnostics.count('walkers', 'scan', 'calls');
        Diagnostics.count('walkers', 'scan', 'visited', res.visited);
        return res.ids.map((id) => this.get(id));
    }

    near(loc, radius, limit) {
        const x = Number(loc.locX), y = Number(loc.locY);
        if (![x, y, radius].every(Number.isFinite) || radius <= 0) return [];
        const records = this.locationIndex.nearSources({ locX: x, locY: y, locZ: 0 }, radius, {
            view: 'state', kind: 'cold', allowUnsafeCellBounds: true,
            accept: record => this.get(record.id) === record.source && spatialState(record.source)
        });
        const found = [];
        for (const record of records) {
            const state = record.source;
            const distanceSquared = (Number(state.loc?.locX || 0) - x) ** 2 + (Number(state.loc?.locY || 0) - y) ** 2;
            if (distanceSquared <= radius ** 2) found.push({ state, distanceSquared });
        }
        return found.sort((a, b) => a.distanceSquared - b.distanceSquared || a.state.characterId - b.state.characterId)
            .slice(0, limit).map(value => value.state);
    }
}

module.exports = LifeStateCache;
