'use strict';

// Thin JS facade over `l2-bot-travel-core::travel_ways` (`BotTownNavCache`) keeping
// async group coalescing, delivery queue, and `Corridor.visible` checks in JS.
const DiagnosticConfig = require('../Population/PopulationConfig');
const Geodata = invoke('GameServer/Geodata/GeodataEngine');
const Corridor = invoke('GameServer/Geodata/TownPathCorridor');

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botTownNavCreate', 'botTownNavHash', 'botTownNavKeyOf', 'botTownNavAdaptRaw'
])();

const CACHE_LIMIT = 256;
const POINT_LIMIT = 32768;
const EMPTY_F64 = new Float64Array(0);
const EMPTY_U32 = new Uint32Array(0);
const services = new WeakMap();

const hash = (value) => addon.botTownNavHash(String(value));
const staleError = () => Object.assign(new Error('stale town route'), { code: 'STALE_PATH' });
const optNum = (v) => (v === undefined || v === null ? undefined : Number(v));

function keyOf(r, priority, exact = false) {
    return addon.botTownNavKeyOf(
        Boolean(exact), r.town !== undefined && r.town !== null ? String(r.town) : undefined,
        optNum(priority), Geodata.navigationRevision || 0,
        Number(r.startX), Number(r.startY), Number(r.startZ),
        Number(r.endX), Number(r.endY), Number(r.endZ),
        Number(r.goalRadius || 0), Number(r.goalZTolerance || 0), optNum(r.maxNodes)
    );
}

function flattenPoints(points) {
    if (!Array.isArray(points) || !points.length) return EMPTY_F64;
    const out = new Float64Array(points.length * 3);
    for (let i = 0; i < points.length; i++) {
        const p = points[i], o = i * 3;
        out[o] = Number(p.locX); out[o + 1] = Number(p.locY); out[o + 2] = Number(p.locZ);
    }
    return out;
}

function packCorridor(result) {
    const path = result?.path, rawLanes = Array.isArray(result?.lanes) ? result.lanes : [], orig = result?.request;
    let total = 0;
    const parts = rawLanes.map((lane) => { const f = flattenPoints(lane); total += f.length; return f; });
    const lanesFlat = total ? new Float64Array(total) : EMPTY_F64;
    const laneLengths = rawLanes.length ? new Uint32Array(rawLanes.length) : EMPTY_U32;
    for (let i = 0, off = 0; i < parts.length; i++) { lanesFlat.set(parts[i], off); laneLengths[i] = parts[i].length; off += parts[i].length; }
    return [
        flattenPoints(path), Array.isArray(path) && path.length === 0, lanesFlat, laneLengths,
        Boolean(orig), orig ? Number(orig.endX) : 0, orig ? Number(orig.endY) : 0, orig ? Number(orig.endZ) : 0
    ];
}

function finishAdapt(plan, r) {
    if (!plan || plan.status === 0) return null;
    if (plan.status === 1) return [];
    if (plan.status === 2) return undefined;
    if (plan.checkJoin && !Corridor.visible({ locX: r.startX, locY: r.startY, locZ: r.startZ }, { locX: plan.joinX, locY: plan.joinY, locZ: plan.joinZ })) return undefined;
    if (plan.checkEnd && !Corridor.visible({ locX: plan.lastX, locY: plan.lastY, locZ: plan.lastZ }, { locX: r.endX, locY: r.endY, locZ: r.endZ })) return undefined;
    const flat = plan.pointsFlat, out = new Array(flat.length / 3);
    for (let i = 0, j = 0; i + 2 < flat.length; i += 3, j++) out[j] = { locX: flat[i], locY: flat[i + 1], locZ: flat[i + 2] };
    return out;
}

class TownNavigation {
    constructor(pool) {
        this.pool = pool;
        this._cache = addon.botTownNavCreate();
        this.groups = new Map();
        this.consumers = new Map();
        this.sequence = 0;
        this.deliveries = [];
        this.deliveryScheduled = false;
    }

    deliver(callback, onError) {
        this.deliveries.push({ callback, onError });
        if (this.deliveryScheduled) return;
        this.deliveryScheduled = true;
        const drain = () => {
            const started = performance.now();
            for (let count = 0; this.deliveries.length && count < 8 && performance.now() - started < 1; count++) {
                const job = this.deliveries.shift();
                try { job.callback(); } catch (error) { job.onError(error); }
            }
            if (this.deliveries.length) setImmediate(drain);
            else this.deliveryScheduled = false;
        };
        setImmediate(drain);
    }

    adapt(result, r, actorKey) {
        if (!result?.path?.length) return result?.path || null;
        return finishAdapt(addon.botTownNavAdaptRaw(
            ...packCorridor(result), String(actorKey),
            Number(r.startX), Number(r.startY), Number(r.startZ),
            Number(r.endX), Number(r.endY), Number(r.endZ), Number(r.goalRadius || 0)
        ), r);
    }

    store(key, result) { this._cache.store(String(key), ...packCorridor(result), Date.now(), Boolean(DiagnosticConfig.developerDiagnostics)); }
    remove(key) { return this._cache.remove(String(key), Boolean(DiagnosticConfig.developerDiagnostics)); }

    request(request, options = {}, exact = false) {
        const actorKey = options.key, revision = Geodata.navigationRevision || 0;
        const diag = Boolean(DiagnosticConfig.developerDiagnostics), now = Date.now();
        this.cancel(actorKey);
        if (this.consumers.size + this.deliveries.length >= 2048) return Promise.reject(Object.assign(new Error('town route delivery queue is full'), { code: 'QUEUE_FULL' }));
        if (!exact && this._cache.hasFresh(keyOf(request, options.priority, true), now)) return this.request(request, options, true);
        const key = keyOf(request, options.priority, exact), hit = this._cache.lookupAndPin(key, now, diag);
        if (hit) {
            return new Promise((resolve, reject) => {
                const consumer = { group: null, reject, cancelled: false, pinId: hit.pinId };
                this.consumers.set(actorKey, consumer);
                this.deliver(() => {
                    if (consumer.cancelled) return;
                    if (revision !== (Geodata.navigationRevision || 0)) throw staleError();
                    const plan = this._cache.adaptPinned(
                        consumer.pinId, String(actorKey), Number(request.startX), Number(request.startY), Number(request.startZ),
                        Number(request.endX), Number(request.endY), Number(request.endZ), Number(request.goalRadius || 0)
                    );
                    consumer.pinId = 0;
                    const path = finishAdapt(plan, request);
                    this.finish(actorKey, consumer);
                    if (path !== undefined) { this._cache.recordHit(diag); this._cache.touchIfCurrent(key, hit.entryGen); resolve(path); }
                    else { this._cache.recordRejectedConnector(diag); if (exact) this._cache.remove(key, diag); resolve(this.request(request, options, true)); }
                }, (error) => { this.finish(actorKey, consumer); reject(error); });
            });
        }

        let group = this.groups.get(key);
        if (group) this._cache.recordJoined(diag);
        else {
            this._cache.recordMiss(diag);
            group = { key, request, workerKey: `${options.priority >= 100 ? 'companion:town' : 'town'}:${++this.sequence}`, consumers: new Set() };
            this.groups.set(key, group);
            group.promise = this.pool.request({ ...request, townCorridor: true, navigationRevision: revision }, { ...options, key: group.workerKey });
        }
        return new Promise((resolve, reject) => {
            const consumer = { group, reject, cancelled: false, pinId: 0 };
            this.consumers.set(actorKey, consumer);
            group.consumers.add(consumer);
            group.promise.then((value) => this.deliver(() => {
                if (consumer.cancelled) return;
                if (revision !== (Geodata.navigationRevision || 0)) { if (this.groups.get(key) === group) this.groups.delete(key); throw staleError(); }
                const result = Array.isArray(value) || !value ? { path: value, lanes: [] } : value;
                result.request = group.request;
                if (this.groups.get(key) === group) {
                    this.groups.delete(key);
                    this.store(result?.path?.length || exact ? key : keyOf(group.request, options.priority, true), result);
                }
                this.finish(actorKey, consumer);
                if (!result.path?.length && !exact && (
                    request.startX !== group.request.startX || request.startY !== group.request.startY
                    || request.endX !== group.request.endX || request.endY !== group.request.endY
                )) { resolve(this.request(request, options, true)); return; }
                const path = this.adapt(result, request, actorKey);
                if (path === undefined && !exact) { this._cache.recordRejectedConnector(diag); resolve(this.request(request, options, true)); }
                else resolve(path === undefined ? result.path : path);
            }, (error) => { this.finish(actorKey, consumer); reject(error); }), (error) => {
                if (this.groups.get(key) === group) this.groups.delete(key);
                if (consumer.cancelled) return;
                this.finish(actorKey, consumer); reject(error);
            });
        });
    }

    finish(key, consumer) {
        if (consumer.pinId) { this._cache.releasePin(consumer.pinId); consumer.pinId = 0; }
        consumer.group?.consumers.delete(consumer);
        if (this.consumers.get(key) === consumer) this.consumers.delete(key);
    }

    cancel(key) {
        const consumer = this.consumers.get(key);
        if (!consumer) return false;
        consumer.cancelled = true;
        this.finish(key, consumer);
        consumer.reject(staleError());
        if (consumer.group && !consumer.group.consumers.size) {
            if (this.groups.get(consumer.group.key) === consumer.group) this.groups.delete(consumer.group.key);
            this.pool.cancel(consumer.group.workerKey);
        }
        return true;
    }

    stats() { return DiagnosticConfig.developerDiagnostics ? { ...this._cache.stats(), pending: this.groups.size, consumers: this.consumers.size } : { enabled: false }; }
}

const forPool = (pool) => (services.has(pool) ? services : services.set(pool, new TownNavigation(pool))).get(pool);

module.exports = { TownNavigation, forPool, CACHE_LIMIT, POINT_LIMIT, hash };
