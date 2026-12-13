'use strict';

// Optional native Rust (`l2-napi` -> `l2-wish-core` -> `l2-wish-verified`) accelerator
// for WishNetwork.createSolver with 100% transparent pure-JS fallback.
// Uses per-thread reusable flat TypedArray scratch buffers guarded against synchronous
// re-entrancy (zero JS object/array FFI churn on hot paths, safe on nested builds).
// Pure module: zero Database / World / BotManager / Network imports (worker_threads safe).

const fs = require('node:fs');
const path = require('node:path');

const MAX_NATIVE_NODES = 64;
const MAX_NATIVE_TRIPS = 64;
const MAX_SAFE_INT = Number.MAX_SAFE_INTEGER;
const BASE_OUT_CAP = 8192;
const MAX_RETAINED_OUT_CAP = 65536;
const EXPECTED_ABI = 7;
const FALLBACK = Symbol('wish_native_fallback');

const KIND_CODE = Object.freeze({
    owned: 1,
    buy: 2,
    craft: 3,
    crystallize: 4
});

// Per-thread reusable scratch buffers guarded by busy flags so synchronous re-entry
// inside user callbacks (`stockFor`, getters, valuation) transparently allocates fresh
// local buffers and never corrupts an outer call's in-flight data.
let inScratchBusy = false;
let inNodeI32 = new Int32Array(MAX_NATIVE_NODES * 3);
let inNodeF64 = new Float64Array(MAX_NATIVE_NODES);
let inPathI32 = new Int32Array(256 * 8);
let inPathF64 = new Float64Array(256 * 13);
let inReqI32 = new Int32Array(1024 * 3);
let inReqF64 = new Float64Array(1024 * 2);
let inTripF64 = new Float64Array(MAX_NATIVE_TRIPS * 2);

let stockScratchBusy = false;
const inStockOwned = new Float64Array(MAX_NATIVE_NODES);
const inStockIncoming = new Float64Array(MAX_NATIVE_NODES);
const inUsedBuf = new Float64Array(MAX_NATIVE_NODES);

let outI32 = new Int32Array(BASE_OUT_CAP);
let outF64 = new Float64Array(BASE_OUT_CAP);

function ensureBufCapacity(buf, needed, Ctor) {
    if (needed <= buf.length) return buf;
    let cap = buf.length || 64;
    while (cap < needed) cap *= 2;
    const next = new Ctor(cap);
    next.set(buf);
    return next;
}

function ensureOutCapacity(needI32, needF64) {
    if (needI32 > outI32.length) {
        let cap = outI32.length;
        while (cap < needI32) cap *= 2;
        outI32 = new Int32Array(cap);
    }
    if (needF64 > outF64.length) {
        let cap = outF64.length;
        while (cap < needF64) cap *= 2;
        outF64 = new Float64Array(cap);
    }
}

function maybeShrinkOutBufs() {
    if (outI32.length > MAX_RETAINED_OUT_CAP) outI32 = new Int32Array(BASE_OUT_CAP);
    if (outF64.length > MAX_RETAINED_OUT_CAP) outF64 = new Float64Array(BASE_OUT_CAP);
}

let cachedAttempted = false;
let cachedAddon = null;
let envLocked = false;
let envDisabled = false;

function lockEnvironment() {
    envLocked = true;
    envDisabled = process.env.L2NODE_DISABLE_NATIVE === '1';
}

function loadNativeAddon() {
    if (envLocked ? envDisabled : process.env.L2NODE_DISABLE_NATIVE === '1') return null;
    if (cachedAttempted) return cachedAddon;
    cachedAttempted = true;
    const baseDir = path.resolve(__dirname, '../../../../crates/l2-napi');
    const candidates = [
        path.join(baseDir, `l2_napi.${process.platform}-${process.arch}.node`),
        path.join(baseDir, 'l2_napi.node')
    ];
    for (const candidate of candidates) {
        if (!fs.existsSync(candidate)) continue;
        try {
            const loaded = require(candidate);
            if (loaded && typeof loaded.NativeWishGraph === 'function'
                && typeof loaded.nativeAbiVersion === 'function'
                && loaded.nativeAbiVersion() === EXPECTED_ABI) {
                cachedAddon = loaded;
                return cachedAddon;
            }
        } catch {
            // Silently fall back to pure JS when binary ABI/platform is unavailable.
        }
    }
    return null;
}

function isSafeNonNegStock(value) {
    const n = Math.max(0, Number(value) || 0);
    return Number.isSafeInteger(n) && n >= 0;
}

function safeNonNegStock(value) {
    return Math.max(0, Number(value) || 0);
}

function isSafeNonNegPrior(value) {
    if (value === undefined || value === null) return true;
    return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;
}

function rethrowNativeError(err) {
    const msg = String(err?.message || '');
    if (msg.includes('cyclic_wish_network')) throw new TypeError('cyclic_wish_network');
    if (msg.includes('missing_wish_requirement')) throw new TypeError('missing_wish_requirement');
    throw err;
}

function createNativeBackend({
    nodes,
    tripRows,
    trips,
    tripKey,
    travels,
    priceOf,
    unitEffort,
    nonnegative,
    Valuation,
    adenaToHours,
    riskWeight,
    hourAdena,
    wallet,
    refillReserve
}) {
    const addon = loadNativeAddon();
    if (!addon) return null;
    const n = nodes.length;
    const nTrips = tripRows.length;
    if (n > MAX_NATIVE_NODES || nTrips > MAX_NATIVE_TRIPS) return null;

    const idxByKey = new Map();
    const itemIdByNode = new Float64Array(n);
    const isItemNode = new Uint8Array(n);
    for (let i = 0; i < n; i += 1) {
        const node = nodes[i];
        idxByKey.set(node.key, i);
        const itemId = node.key.startsWith('item:') ? Number(node.key.slice(5)) : 0;
        if (itemId > 0 && Number.isSafeInteger(itemId)) {
            itemIdByNode[i] = itemId;
            isItemNode[i] = 1;
        }
    }

    const pathsByNode = new Array(n);
    const stocklessInputsByNode = new Array(n);
    const allocInputsByNode = new Array(n);
    const allocEdges = new Array(n);

    const useShared = !inScratchBusy;
    if (useShared) inScratchBusy = true;

    let nodeI32 = useShared ? inNodeI32 : new Int32Array(n * 3);
    let nodeF64 = useShared ? inNodeF64 : new Float64Array(n);
    let pathI32 = useShared ? inPathI32 : new Int32Array(Math.max(16, n * 4) * 8);
    let pathF64 = useShared ? inPathF64 : new Float64Array(Math.max(16, n * 4) * 13);
    let reqI32 = useShared ? inReqI32 : new Int32Array(Math.max(32, n * 8) * 3);
    let reqF64 = useShared ? inReqF64 : new Float64Array(Math.max(32, n * 8) * 2);
    const tripF64 = useShared ? inTripF64 : new Float64Array(nTrips * 2);

    let graph;
    try {
        let totalPaths = 0;
        let totalReqs = 0;

        for (let i = 0; i < n; i += 1) {
            const node = nodes[i];
            const isSynthetic = !(node.paths && node.paths.length);
            const jsPaths = isSynthetic
                ? [{ kind: 'owned', activity: null, price: node.price, costHours: node.costHours, riskHours: node.riskHours }]
                : node.paths;
            pathsByNode[i] = jsPaths;
            stocklessInputsByNode[i] = new Array(jsPaths.length);
            allocInputsByNode[i] = new Array(jsPaths.length);
            const nodeEdges = [];
            allocEdges[i] = nodeEdges;

            const pathStart = totalPaths;
            const needPaths = totalPaths + jsPaths.length;
            if (needPaths * 8 > pathI32.length) {
                pathI32 = ensureBufCapacity(pathI32, needPaths * 8, Int32Array);
                pathF64 = ensureBufCapacity(pathF64, needPaths * 13, Float64Array);
                if (useShared) {
                    inPathI32 = pathI32;
                    inPathF64 = pathF64;
                }
            }

            for (let pOff = 0; pOff < jsPaths.length; pOff += 1) {
                const p = jsPaths[pOff];
                const prob = Number(p.successProbability ?? 1);
                const validProb = Number.isFinite(prob) && prob >= 0 && prob <= 1;
                const valuation = p.outcomes
                    ? Valuation.opportunity({ moneyPrice: adenaToHours, riskWeight }, p.outcomes)
                    : null;
                const rawAvailable = p.available !== false;
                const available = rawAvailable && validProb && (!valuation || valuation.known);
                const executable = p.executable !== false;
                const availUnits = p.availableUnits === undefined || p.availableUnits === null
                    ? Infinity : Number(p.availableUnits);
                const supported = executable && availUnits !== 0;
                const quoted = Boolean(p.quoted);
                const repeatable = p.repeatable !== false;
                const hasVal = Boolean(valuation && valuation.known);
                const flags = (available ? 1 : 0)
                    | (executable ? 2 : 0)
                    | (supported ? 4 : 0)
                    | (quoted ? 8 : 0)
                    | (repeatable ? 16 : 0)
                    | (hasVal ? 32 : 0)
                    | (rawAvailable ? 64 : 0);

                const trip = travels(p) ? trips.get(tripKey(p)) : null;
                const tripIndex = trip ? trip.index : -1;

                const stocklessInputs = Array.isArray(p.requirements) ? p.requirements
                    : (Array.isArray(p.grossRequirements) ? p.grossRequirements : []);
                const allocInputs = Array.isArray(p.grossRequirements) ? p.grossRequirements
                    : (Array.isArray(p.requirements) ? p.requirements : []);
                stocklessInputsByNode[i][pOff] = stocklessInputs;
                allocInputsByNode[i][pOff] = allocInputs;

                const needReqs = totalReqs + stocklessInputs.length + allocInputs.length;
                if (needReqs * 3 > reqI32.length) {
                    reqI32 = ensureBufCapacity(reqI32, needReqs * 3, Int32Array);
                    reqF64 = ensureBufCapacity(reqF64, needReqs * 2, Float64Array);
                    if (useShared) {
                        inReqI32 = reqI32;
                        inReqF64 = reqF64;
                    }
                }

                const sReqStart = totalReqs;
                for (let r = 0; r < stocklessInputs.length; r += 1) {
                    const row = stocklessInputs[r];
                    const childIdx = idxByKey.has(row.key) ? idxByKey.get(row.key) : -1;
                    const ri = totalReqs * 3;
                    const rf = totalReqs * 2;
                    reqI32[ri] = childIdx;
                    reqI32[ri + 1] = row.once ? 1 : 0;
                    reqI32[ri + 2] = r;
                    reqF64[rf] = nonnegative(row.amount ?? 1);
                    reqF64[rf + 1] = Infinity;
                    totalReqs += 1;
                }
                const aReqStart = totalReqs;
                for (let r = 0; r < allocInputs.length; r += 1) {
                    const row = allocInputs[r];
                    const childIdx = idxByKey.has(row.key) ? idxByKey.get(row.key) : -1;
                    if (available && childIdx >= 0) nodeEdges.push(childIdx);
                    const reqItemId = typeof row.key === 'string' && row.key.startsWith('item:')
                        ? Number(row.key.slice(5)) : 0;
                    const freeU = p.freeUnits && reqItemId
                        && p.freeUnits[reqItemId] !== undefined && p.freeUnits[reqItemId] !== null
                        ? nonnegative(p.freeUnits[reqItemId]) : Infinity;
                    const ri = totalReqs * 3;
                    const rf = totalReqs * 2;
                    reqI32[ri] = childIdx;
                    reqI32[ri + 1] = row.once ? 1 : 0;
                    reqI32[ri + 2] = r;
                    reqF64[rf] = nonnegative(row.amount ?? 1);
                    reqF64[rf + 1] = freeU;
                    totalReqs += 1;
                }

                const perCmdRaw = Number(p.perCommand);
                const perCmd = perCmdRaw >= 1 ? perCmdRaw : 1;
                if (!Number.isSafeInteger(perCmd)) return null;

                const pi = totalPaths * 8;
                const pf = totalPaths * 13;
                pathI32[pi] = KIND_CODE[p.kind] || 0;
                pathI32[pi + 1] = flags;
                pathI32[pi + 2] = tripIndex;
                pathI32[pi + 3] = sReqStart;
                pathI32[pi + 4] = stocklessInputs.length;
                pathI32[pi + 5] = aReqStart;
                pathI32[pi + 6] = allocInputs.length;
                pathI32[pi + 7] = isSynthetic ? -1 : pOff;

                pathF64[pf] = hasVal ? nonnegative(valuation.cashNow) : 0;
                pathF64[pf + 1] = hasVal ? Math.max(0, Number(p.ownBenefitHours || 0) - valuation.valueHours) : 0;
                pathF64[pf + 2] = hasVal ? nonnegative(valuation.cycleHours) : 0;
                pathF64[pf + 3] = nonnegative(p.price);
                pathF64[pf + 4] = nonnegative(p.readyHours ?? p.costHours);
                pathF64[pf + 5] = priceOf(p);
                pathF64[pf + 6] = unitEffort(p);
                pathF64[pf + 7] = Number(p.productCount || 1);
                pathF64[pf + 8] = perCmd;
                pathF64[pf + 9] = availUnits;
                pathF64[pf + 10] = Number(p.batchLimit || Infinity);
                pathF64[pf + 11] = nonnegative(p.acquisitionOrder);
                pathF64[pf + 12] = validProb ? prob : 1;
                totalPaths += 1;
            }

            const ni = i * 3;
            nodeI32[ni] = isItemNode[i];
            nodeI32[ni + 1] = pathStart;
            nodeI32[ni + 2] = jsPaths.length;
            nodeF64[i] = nonnegative(Number.isFinite(node.exitValue) ? node.exitValue : node.price);
        }

        for (let i = 0; i < nTrips; i += 1) {
            tripF64[i * 2] = tripRows[i].fees;
            tripF64[i * 2 + 1] = tripRows[i].hours;
        }

        graph = new addon.NativeWishGraph(
            n,
            totalPaths,
            totalReqs,
            nTrips,
            nodeI32,
            nodeF64,
            pathI32,
            pathF64,
            reqI32,
            reqF64,
            tripF64,
            Number(hourAdena) || 0,
            Number(wallet) || 0,
            Number(refillReserve) || 0
        );
    } finally {
        if (useShared) inScratchBusy = false;
    }

    // Lazily cached reachable `item:*` node indices per root so `stockFor` is only queried
    // for items actually reachable from the solved root (matches JS when `stockFor` is null
    // or skips unrelated item nodes).
    const reachableItemsCache = new Array(n);
    function reachableItemNodes(rootIdx) {
        let cached = reachableItemsCache[rootIdx];
        if (cached) return cached;
        const seen = new Uint8Array(n);
        const stack = [rootIdx];
        seen[rootIdx] = 1;
        const items = [];
        while (stack.length > 0) {
            const cur = stack.pop();
            if (isItemNode[cur]) items.push(cur);
            const edges = allocEdges[cur];
            for (let e = 0; e < edges.length; e += 1) {
                const next = edges[e];
                if (!seen[next]) {
                    seen[next] = 1;
                    stack.push(next);
                }
            }
        }
        reachableItemsCache[rootIdx] = items;
        return items;
    }

    function unpackBuffer(isAllocation, plansMap, usedOutMap, itemIndicesForUsed) {
        const rootPlanId = outI32[0];
        const nRecs = outI32[1];
        const nUpdates = outI32[2];
        const nUsed = outI32[3];
        const plans = new Array(nRecs);
        let ip = 4;
        let fp = 0;

        for (let i = 0; i < nRecs; i += 1) {
            const nodeIdx = outI32[ip];
            const origPathIndex = outI32[ip + 1];
            const flags = outI32[ip + 2];
            const height = outI32[ip + 3];
            const reqCount = outI32[ip + 4];
            const tripCount = outI32[ip + 5];
            const execPlanId = outI32[ip + 6];
            const intentPlanId = outI32[ip + 7];
            const quotedState = outI32[ip + 8];
            ip += 10;

            const branches = outF64[fp];
            const successProbability = outF64[fp + 1];
            const attemptProbability = outF64[fp + 2];
            const requestedAmount = outF64[fp + 3];
            const missingAmount = outF64[fp + 4];
            const batches = outF64[fp + 5];
            const basePrice = outF64[fp + 6];
            const baseEffort = outF64[fp + 7];
            const baseHours = outF64[fp + 8];
            const price = outF64[fp + 9];
            const effort = outF64[fp + 10];
            const hours = outF64[fp + 11];
            const availableUnits = outF64[fp + 12];
            fp += 13;

            const isOwnedOnly = (flags & 1) !== 0;
            const executable = (flags & 2) !== 0;
            const supported = (flags & 4) !== 0;
            const resolved = (flags & 8) !== 0;
            const untilSuccess = (flags & 16) !== 0;
            const awaitingIncoming = (flags & 32) !== 0;
            const overrideAvailableUnits = (flags & 64) !== 0;
            const hasNullExecution = (flags & 128) !== 0;

            if (isOwnedOnly) {
                ip += reqCount * 2 + tripCount;
                fp += reqCount;
                plans[i] = {
                    kind: 'owned',
                    requestedAmount,
                    missingAmount: 0,
                    awaitingIncoming,
                    executable,
                    supported: true,
                    resolved: true,
                    successProbability: 1,
                    branches: 1,
                    requirements: [],
                    tripEntries: [],
                    height: 0,
                    basePrice: 0,
                    price: 0,
                    baseHours: 0,
                    hours: 0,
                    baseEffort,
                    effort
                };
                continue;
            }

            const pIdx = origPathIndex < 0 ? 0 : origPathIndex;
            const jsPath = pathsByNode[nodeIdx][pIdx];
            const origInputs = isAllocation
                ? allocInputsByNode[nodeIdx][pIdx]
                : stocklessInputsByNode[nodeIdx][pIdx];

            const reqs = new Array(reqCount);
            for (let q = 0; q < reqCount; q += 1) {
                const origReqIdx = outI32[ip];
                const childPlanId = outI32[ip + 1];
                ip += 2;
                const reqAmount = outF64[fp];
                fp += 1;
                reqs[q] = {
                    key: origInputs[origReqIdx].key,
                    amount: reqAmount,
                    plan: plans[childPlanId]
                };
            }

            const tripEntries = new Array(tripCount);
            for (let t = 0; t < tripCount; t += 1) {
                tripEntries[t] = outI32[ip];
                ip += 1;
            }

            const plan = {
                ...jsPath,
                executable,
                supported,
                resolved,
                branches,
                quoted: quotedState === 1 ? true : (quotedState === 0 ? false : undefined),
                tripEntries,
                successProbability,
                attemptProbability,
                untilSuccess,
                ...(isAllocation ? {
                    requestedAmount,
                    missingAmount,
                    batches,
                    awaitingIncoming
                } : {}),
                basePrice,
                baseEffort,
                baseHours,
                price,
                effort,
                hours,
                requirements: reqs,
                height
            };
            if (overrideAvailableUnits) plan.availableUnits = availableUnits;
            if (execPlanId >= 0) plan.execution = plans[execPlanId];
            else if (hasNullExecution) plan.execution = null;
            if (intentPlanId >= 0) plan.intentionPath = plans[intentPlanId];
            plans[i] = plan;
        }

        if (plansMap && nUpdates > 0) {
            for (let u = 0; u < nUpdates; u += 1) {
                const uNodeIdx = outI32[ip];
                const uPlanId = outI32[ip + 1];
                ip += 2;
                plansMap.set(nodes[uNodeIdx].key, uPlanId >= 0 ? plans[uPlanId] : null);
            }
        } else {
            ip += nUpdates * 2;
        }

        if (usedOutMap && nUsed > 0 && itemIndicesForUsed) {
            for (let k = 0; k < itemIndicesForUsed.length; k += 1) {
                const idx = itemIndicesForUsed[k];
                const val = outF64[fp + idx];
                if (val > 0) usedOutMap.set(itemIdByNode[idx], val);
            }
        }

        const rootPlan = rootPlanId >= 0 ? plans[rootPlanId] : null;
        maybeShrinkOutBufs();
        return rootPlan;
    }

    function drainOverflow(status) {
        let cur = status;
        while (cur === -1) {
            ensureOutCapacity(outI32[0], outI32[1]);
            cur = graph.drainPendingBuf(outI32, outF64);
        }
        return cur;
    }

    return {
        solveStockless(key, planning, completionFirst, plansMap) {
            const rootIdx = idxByKey.get(key);
            if (rootIdx === undefined) throw new TypeError('missing_wish_requirement');
            let status;
            try {
                status = graph.solveStocklessBuf(
                    rootIdx,
                    Boolean(planning),
                    Boolean(completionFirst),
                    outI32,
                    outF64
                );
                if (status === -1) status = drainOverflow(status);
            } catch (err) {
                rethrowNativeError(err);
            }
            if (status === 0) return null;
            return unpackBuffer(false, plansMap, null, null);
        },
        solveAllocated(key, requested, usedMap, stockFor, planning, completionFirst) {
            const rootIdx = idxByKey.get(key);
            if (rootIdx === undefined) throw new TypeError('missing_wish_requirement');
            if (!Number.isSafeInteger(requested) || requested <= 0 || requested > MAX_SAFE_INT) {
                return FALLBACK;
            }
            const reachItems = reachableItemNodes(rootIdx);
            if (reachItems.length > 0 && typeof stockFor !== 'function') {
                return FALLBACK;
            }

            const useSharedStock = !stockScratchBusy;
            if (useSharedStock) stockScratchBusy = true;
            const stockOwned = useSharedStock ? inStockOwned : new Float64Array(n);
            const stockIncoming = useSharedStock ? inStockIncoming : new Float64Array(n);
            const usedBuf = useSharedStock ? inUsedBuf : new Float64Array(n);

            let status;
            try {
                stockOwned.fill(0, 0, n);
                stockIncoming.fill(0, 0, n);
                usedBuf.fill(0, 0, n);
                for (let k = 0; k < reachItems.length; k += 1) {
                    const idx = reachItems[k];
                    const itemId = itemIdByNode[idx];
                    const st = stockFor(itemId, key) || {};
                    const priorRaw = usedMap.get(itemId);
                    if (!isSafeNonNegStock(st.owned) || !isSafeNonNegStock(st.incoming)
                        || !isSafeNonNegPrior(priorRaw)) {
                        return FALLBACK;
                    }
                    stockOwned[idx] = safeNonNegStock(st.owned);
                    stockIncoming[idx] = safeNonNegStock(st.incoming);
                    usedBuf[idx] = priorRaw || 0;
                }
                try {
                    status = graph.solveAllocatedBuf(
                        rootIdx,
                        requested,
                        Boolean(planning),
                        Boolean(completionFirst),
                        n,
                        stockOwned,
                        stockIncoming,
                        usedBuf,
                        outI32,
                        outF64
                    );
                    if (status === -1) status = drainOverflow(status);
                } catch (err) {
                    rethrowNativeError(err);
                }
            } finally {
                if (useSharedStock) stockScratchBusy = false;
            }

            const outUsed = new Map(usedMap);
            if (status === 0) return { plan: null, used: outUsed };
            const plan = unpackBuffer(true, null, outUsed, reachItems);
            return { plan, used: outUsed };
        }
    };
}

module.exports = { loadNativeAddon, lockEnvironment, createNativeBackend, FALLBACK };
