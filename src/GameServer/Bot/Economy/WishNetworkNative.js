'use strict';

// Required native Rust (`l2-napi` -> `l2-wish-core` -> `l2-wish-verified`) solver
// backend for WishNetwork.createSolver.
// Uses per-thread reusable flat TypedArray scratch buffers guarded against synchronous
// re-entrancy (zero JS object/array FFI churn on hot paths, safe on nested builds).
// Pure module: zero Database / World / BotManager / Network imports (worker_threads safe).

const NativeAddon = require('../../../NativeAddon');

const MAX_NATIVE_NODES = 64;
const MAX_NATIVE_TRIPS = 256;
const MAX_SAFE_INT = Number.MAX_SAFE_INTEGER;
const BASE_OUT_CAP = 8192;
const MAX_RETAINED_OUT_CAP = 65536;
const ADMIT_BASE_OUT_I32 = 2048;
const ADMIT_BASE_OUT_F64 = 256;
const ADMIT_MAX_DESCS = 2048;
const ADMIT_MAX_CANDS = 512;
const NEEDS_SET = new Set(['power', 'status', 'care', 'scores']);
const PENDING_REASON_BY_CODE = Object.freeze({
    1: 'node_limit',
    2: 'no_path',
    3: 'evaluation_limit',
    4: 'not_ready_in_horizon'
});
const requireWishAddon = NativeAddon.createRequiredLoader(['NativeWishGraph', 'wishAdmitGear']);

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

// Reusable per-thread flat scratch buffers for `admitGearNative` (re-entrancy guarded).
let admitBusy = false;
const admitCountsI32 = new Int32Array(11);
const admitParamsF64 = new Float64Array(3);
let admitDescI32 = new Int32Array(128 * 3);
let admitDescF64 = new Float64Array(128);
let admitPathI32 = new Int32Array(512 * 8);
let admitPathF64 = new Float64Array(512 * 15);
let admitReqI32 = new Int32Array(2048 * 3);
let admitReqF64 = new Float64Array(2048 * 2);
let admitCandI32 = new Int32Array(64 * 9);
let admitCandF64 = new Float64Array(64 * 7);
let admitCandKeysI32 = new Int32Array(1024);
let admitCandStockI32 = new Int32Array(1024);
let admitCandOwnedF64 = new Float64Array(1024);
let admitCandIncomingF64 = new Float64Array(1024);
let admitOutI32 = new Int32Array(ADMIT_BASE_OUT_I32);
let admitOutF64 = new Float64Array(ADMIT_BASE_OUT_F64);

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

function loadNativeAddon() {
    return requireWishAddon();
}

function toSafeNonNegStock(value) {
    const n = Math.max(0, Number(value) || 0);
    if (!Number.isFinite(n)) return MAX_SAFE_INT;
    return Math.min(MAX_SAFE_INT, Math.trunc(n));
}

function toSafeNonNegPrior(value) {
    if (value === undefined || value === null) return 0;
    const n = Math.max(0, Number(value) || 0);
    if (!Number.isFinite(n)) return MAX_SAFE_INT;
    return Math.min(MAX_SAFE_INT, Math.trunc(n));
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
    const addon = requireWishAddon();
    const n = nodes.length;
    const nTrips = tripRows.length;
    if (n > MAX_NATIVE_NODES) {
        throw new RangeError(`WishNetwork node count (${n}) exceeds native bound (${MAX_NATIVE_NODES})`);
    }
    if (nTrips > MAX_NATIVE_TRIPS) {
        throw new RangeError(`WishNetwork trip count (${nTrips}) exceeds native bound (${MAX_NATIVE_TRIPS})`);
    }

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

                // Lean-4-verified `l2_wish_verified::command_draws` operates on positive integer `perCommand`.
                const perCmdRaw = Number(p.perCommand);
                const perCmd = !Number.isFinite(perCmdRaw)
                    ? (perCmdRaw === Infinity ? MAX_SAFE_INT : 1)
                    : (perCmdRaw >= 1 ? Math.min(MAX_SAFE_INT, Math.trunc(perCmdRaw)) : 1);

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

    // Track original path input descriptors for ready-craft proof extraction without
    // attaching any properties onto returned plan objects.
    const rawInputsByPlan = new WeakMap();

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
            rawInputsByPlan.set(plan, origInputs);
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
        rawInputsOf(plan) {
            return plan ? rawInputsByPlan.get(plan) || null : null;
        },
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
                return { plan: null, used: new Map(usedMap) };
            }
            const reachItems = reachableItemNodes(rootIdx);
            if (reachItems.length > 0 && typeof stockFor !== 'function') {
                throw new TypeError('stockFor is not a function');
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
                    stockOwned[idx] = toSafeNonNegStock(st.owned);
                    stockIncoming[idx] = toSafeNonNegStock(st.incoming);
                    usedBuf[idx] = toSafeNonNegPrior(usedMap.get(itemId));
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

// Coarse-grained native batch admission for `WishProviders.admitGear`.
// Encodes shared item descriptors once and executes all admission rounds + shared-stock
// re-allocation inside pure-safe Rust (`l2-wish-core::admit_gear`), avoiding per-candidate
// `createNativeBackend` / `solveAllocated` crossings and full JS plan-tree unpacking.
function admitGearNative({
    gear,
    descriptors,
    hourAdena = 0,
    riskWeight = 1,
    stockFor = null,
    wallet = 0,
    refillReserve = 0,
    luxury = false,
    completionKey = null,
    gearRootsLimit = 4,
    gearRoundsLimit = 4,
    maxNodes = 40,
    Valuation
}) {
    const nCands = gear.length;
    if (nCands === 0) {
        return { evaluations: 0, rounds: 0, gearRootsDropped: 0, admitted: [], pending: [] };
    }
    if (nCands > ADMIT_MAX_CANDS) {
        throw new RangeError(`admitGearNative candidate count ${nCands} exceeds ${ADMIT_MAX_CANDS}`);
    }

    const addon = requireWishAddon();
    const nonnegative = value => Math.max(0, Number(value) || 0);
    const travels = path => Boolean(path.town) && (Boolean(path.quoted) || path.activity === 'hunting');
    const tripKey = path => `${path.tripScope || ''}|${path.town}`;
    const adenaToHours = hourAdena > 0 ? 1 / hourAdena : Infinity;
    const priceOf = (path, ownInput = path.ownInputOpportunityValue) => {
        if (!Number.isFinite(adenaToHours)) {
            return nonnegative(path.price) + nonnegative(ownInput) + nonnegative(path.actualCashFees) > 0
                ? Infinity
                : nonnegative(path.costHours) + nonnegative(path.riskHours) * nonnegative(riskWeight);
        }
        const value = Valuation.opportunity({ moneyPrice: adenaToHours, riskWeight }, [{
            probability: 1,
            cashNow: nonnegative(path.price),
            foregoneBenefitHours: nonnegative(path.costHours),
            ownInputOpportunityValue: nonnegative(ownInput),
            actualCashFees: nonnegative(path.actualCashFees),
            riskHours: nonnegative(path.riskHours)
        }]);
        return value.known ? -value.valueHours : Infinity;
    };

    // Collect unique descriptors referenced across all candidate arenas.
    const descIdxByKey = new Map();
    const descNodes = [];
    const descItemIds = [];
    const descInvalid = [];
    for (let ci = 0; ci < nCands; ci += 1) {
        const keys = Array.isArray(gear[ci]?.keys) ? gear[ci].keys : [];
        for (let ki = 0; ki < keys.length; ki += 1) {
            const k = keys[ki];
            if (descIdxByKey.has(k)) continue;
            const node = descriptors.get(k);
            const idx = descNodes.length;
            descIdxByKey.set(k, idx);
            descNodes.push(node);
            const invalid = typeof node?.key !== 'string' || !node.key
                || (Boolean(node.need) && !NEEDS_SET.has(node.need))
                || (node.paths?.length || 0) > 4;
            descInvalid.push(invalid);
            const itemId = !invalid && node.key.startsWith('item:') ? Number(node.key.slice(5)) : 0;
            descItemIds.push(itemId > 0 && Number.isSafeInteger(itemId) ? itemId : 0);
        }
    }

    const nDescs = descNodes.length;
    if (nDescs > ADMIT_MAX_DESCS) {
        throw new RangeError(`admitGearNative descriptor count ${nDescs} exceeds ${ADMIT_MAX_DESCS}`);
    }

    // Assign stable IDs to unique trip keys while keeping per-path `{ fees, hours }`
    // so each candidate arena preserves its own first-seen trip row order.
    const tripKeyIds = new Map();
    for (let i = 0; i < nDescs; i += 1) {
        if (descInvalid[i]) continue;
        const paths = descNodes[i].paths || [];
        for (let p = 0; p < paths.length; p += 1) {
            const path = paths[p];
            if (travels(path)) {
                const tk = tripKey(path);
                if (!tripKeyIds.has(tk)) tripKeyIds.set(tk, tripKeyIds.size);
            }
        }
    }
    const nTripKeys = tripKeyIds.size;

    const useShared = !admitBusy;
    if (useShared) admitBusy = true;

    let countsI32 = useShared ? admitCountsI32 : new Int32Array(11);
    let paramsF64 = useShared ? admitParamsF64 : new Float64Array(3);
    let descI32 = useShared ? admitDescI32 : new Int32Array(Math.max(16, nDescs) * 3);
    let descF64 = useShared ? admitDescF64 : new Float64Array(Math.max(16, nDescs));
    let pathI32 = useShared ? admitPathI32 : new Int32Array(Math.max(32, nDescs * 3) * 8);
    let pathF64 = useShared ? admitPathF64 : new Float64Array(Math.max(32, nDescs * 3) * 15);
    let reqI32 = useShared ? admitReqI32 : new Int32Array(Math.max(64, nDescs * 6) * 3);
    let reqF64 = useShared ? admitReqF64 : new Float64Array(Math.max(64, nDescs * 6) * 2);
    let candI32 = useShared ? admitCandI32 : new Int32Array(nCands * 9);
    let candF64 = useShared ? admitCandF64 : new Float64Array(nCands * 7);
    let candKeysI32 = useShared ? admitCandKeysI32 : new Int32Array(Math.max(64, nCands * 16));
    let candStockI32 = useShared ? admitCandStockI32 : new Int32Array(Math.max(64, nCands * 16));
    let candOwnedF64 = useShared ? admitCandOwnedF64 : new Float64Array(Math.max(64, nCands * 16));
    let candIncomingF64 = useShared ? admitCandIncomingF64 : new Float64Array(Math.max(64, nCands * 16));
    let aOutI32 = useShared ? admitOutI32 : new Int32Array(ADMIT_BASE_OUT_I32);
    let aOutF64 = useShared ? admitOutF64 : new Float64Array(ADMIT_BASE_OUT_F64);

    try {
        if (nDescs * 3 > descI32.length) {
            descI32 = ensureBufCapacity(descI32, nDescs * 3, Int32Array);
            descF64 = ensureBufCapacity(descF64, nDescs, Float64Array);
            if (useShared) { admitDescI32 = descI32; admitDescF64 = descF64; }
        }
        if (nCands * 9 > candI32.length) {
            candI32 = ensureBufCapacity(candI32, nCands * 9, Int32Array);
            candF64 = ensureBufCapacity(candF64, nCands * 7, Float64Array);
            if (useShared) { admitCandI32 = candI32; admitCandF64 = candF64; }
        }

        const availEdges = new Array(nDescs);
        let totalPaths = 0;
        let totalReqs = 0;

        for (let i = 0; i < nDescs; i += 1) {
            const ni = i * 3;
            if (descInvalid[i]) {
                availEdges[i] = null;
                descI32[ni] = (descItemIds[i] > 0 ? 1 : 0) | 2;
                descI32[ni + 1] = totalPaths;
                descI32[ni + 2] = 0;
                descF64[i] = 0;
                continue;
            }
            const node = descNodes[i];
            const isSynthetic = !(node.paths && node.paths.length);
            const jsPaths = isSynthetic
                ? [{ kind: 'owned', activity: null, price: node.price, costHours: node.costHours, riskHours: node.riskHours }]
                : node.paths;
            const nodeEdges = [];
            availEdges[i] = nodeEdges;

            const pathStart = totalPaths;
            const needPaths = totalPaths + jsPaths.length;
            if (needPaths * 8 > pathI32.length || needPaths * 15 > pathF64.length) {
                pathI32 = ensureBufCapacity(pathI32, needPaths * 8, Int32Array);
                pathF64 = ensureBufCapacity(pathF64, needPaths * 15, Float64Array);
                if (useShared) { admitPathI32 = pathI32; admitPathF64 = pathF64; }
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

                const hasTrip = travels(p);
                const tripIndex = hasTrip ? tripKeyIds.get(tripKey(p)) : -1;

                const stocklessInputs = Array.isArray(p.requirements) ? p.requirements
                    : (Array.isArray(p.grossRequirements) ? p.grossRequirements : []);
                const allocInputs = Array.isArray(p.grossRequirements) ? p.grossRequirements
                    : (Array.isArray(p.requirements) ? p.requirements : []);

                const needReqs = totalReqs + stocklessInputs.length + allocInputs.length;
                if (needReqs * 3 > reqI32.length) {
                    reqI32 = ensureBufCapacity(reqI32, needReqs * 3, Int32Array);
                    reqF64 = ensureBufCapacity(reqF64, needReqs * 2, Float64Array);
                    if (useShared) { admitReqI32 = reqI32; admitReqF64 = reqF64; }
                }

                const sReqStart = totalReqs;
                for (let r = 0; r < stocklessInputs.length; r += 1) {
                    const row = stocklessInputs[r];
                    const childIdx = descIdxByKey.has(row.key) ? descIdxByKey.get(row.key) : -1;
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
                    const childIdx = descIdxByKey.has(row.key) ? descIdxByKey.get(row.key) : -1;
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
                const perCmd = !Number.isFinite(perCmdRaw)
                    ? (perCmdRaw === Infinity ? MAX_SAFE_INT : 1)
                    : (perCmdRaw >= 1 ? Math.min(MAX_SAFE_INT, Math.trunc(perCmdRaw)) : 1);

                const pi = totalPaths * 8;
                const pf = totalPaths * 15;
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
                pathF64[pf + 6] = priceOf(p, 0);
                pathF64[pf + 7] = Number(p.productCount || 1);
                pathF64[pf + 8] = perCmd;
                pathF64[pf + 9] = availUnits;
                pathF64[pf + 10] = Number(p.batchLimit || Infinity);
                pathF64[pf + 11] = nonnegative(p.acquisitionOrder);
                pathF64[pf + 12] = validProb ? prob : 1;
                pathF64[pf + 13] = hasTrip ? nonnegative(p.tripFees) : 0;
                pathF64[pf + 14] = hasTrip ? nonnegative(p.tripHours) : 0;
                totalPaths += 1;
            }

            descI32[ni] = descItemIds[i] > 0 ? 1 : 0;
            descI32[ni + 1] = pathStart;
            descI32[ni + 2] = jsPaths.length;
            descF64[i] = nonnegative(Number.isFinite(node.exitValue) ? node.exitValue : node.price);
        }

        // Exact JS `<` and `localeCompare` ranks across candidate keys (guard missing/non-string keys).
        const keyOf = i => (typeof gear[i]?.node?.key === 'string' ? gear[i].node.key : '');
        const lexIdx = new Array(nCands);
        const locIdx = new Array(nCands);
        for (let i = 0; i < nCands; i += 1) { lexIdx[i] = i; locIdx[i] = i; }
        lexIdx.sort((a, b) => (keyOf(a) < keyOf(b) ? -1 : keyOf(a) > keyOf(b) ? 1 : 0));
        locIdx.sort((a, b) => keyOf(a).localeCompare(keyOf(b)));
        const lexRank = new Int32Array(nCands);
        const locRank = new Int32Array(nCands);
        for (let r = 0; r < nCands; r += 1) {
            lexRank[lexIdx[r]] = r > 0 && keyOf(lexIdx[r]) === keyOf(lexIdx[r - 1])
                ? lexRank[lexIdx[r - 1]] : r;
            locRank[locIdx[r]] = r > 0 && keyOf(locIdx[r]).localeCompare(keyOf(locIdx[r - 1])) === 0
                ? locRank[locIdx[r - 1]] : r;
        }

        const hasStockFor = typeof stockFor === 'function';
        const familyIds = new Map();
        let totalCandKeys = 0;
        let totalCandStock = 0;
        const inCand = new Uint8Array(nDescs);
        const seenReach = new Uint8Array(nDescs);
        const bfsStack = [];

        for (let ci = 0; ci < nCands; ci += 1) {
            const row = gear[ci] || {};
            const node = row.node || {};
            let famId = familyIds.get(row.family);
            if (famId === undefined) {
                famId = familyIds.size;
                familyIds.set(row.family, famId);
            }
            const req0 = node.paths?.[0]?.requirements?.[0] ?? node.paths?.[0]?.grossRequirements?.[0];
            const targetKey = req0?.key;
            const targetDescIdx = typeof targetKey === 'string' && descIdxByKey.has(targetKey)
                ? descIdxByKey.get(targetKey) : -1;
            const keys = Array.isArray(row.keys) ? row.keys : [];
            const keysStart = totalCandKeys;
            const needKeys = totalCandKeys + keys.length;
            if (needKeys > candKeysI32.length) {
                candKeysI32 = ensureBufCapacity(candKeysI32, needKeys, Int32Array);
                if (useShared) admitCandKeysI32 = candKeysI32;
            }
            let arenaValid = typeof node?.key === 'string' && node.key.length > 0
                && (!node.need || NEEDS_SET.has(node.need))
                && (node.paths?.length || 0) <= 4
                && keys.length + 1 <= maxNodes;
            for (let ki = 0; ki < keys.length; ki += 1) {
                const di = descIdxByKey.get(keys[ki]);
                const dIdx = di === undefined ? -1 : di;
                candKeysI32[totalCandKeys] = dIdx;
                totalCandKeys += 1;
                if (dIdx < 0 || descInvalid[dIdx] || inCand[dIdx]) {
                    arenaValid = false;
                } else {
                    inCand[dIdx] = 1;
                }
            }

            const stockStart = totalCandStock;
            if (hasStockFor && arenaValid && targetDescIdx >= 0 && inCand[targetDescIdx]) {
                // Collect reachable `item:*` nodes via available edges inside this candidate's arena.
                bfsStack.length = 0;
                bfsStack.push(targetDescIdx);
                seenReach[targetDescIdx] = 1;
                const reached = [];
                while (bfsStack.length > 0) {
                    const cur = bfsStack.pop();
                    reached.push(cur);
                    if (descItemIds[cur] > 0) {
                        const needStock = totalCandStock + 1;
                        if (needStock > candStockI32.length) {
                            candStockI32 = ensureBufCapacity(candStockI32, needStock, Int32Array);
                            candOwnedF64 = ensureBufCapacity(candOwnedF64, needStock, Float64Array);
                            candIncomingF64 = ensureBufCapacity(candIncomingF64, needStock, Float64Array);
                            if (useShared) {
                                admitCandStockI32 = candStockI32;
                                admitCandOwnedF64 = candOwnedF64;
                                admitCandIncomingF64 = candIncomingF64;
                            }
                        }
                        const st = stockFor(descItemIds[cur], node.key) || {};
                        candStockI32[totalCandStock] = cur;
                        candOwnedF64[totalCandStock] = toSafeNonNegStock(st.owned);
                        candIncomingF64[totalCandStock] = toSafeNonNegStock(st.incoming);
                        totalCandStock += 1;
                    }
                    const edges = availEdges[cur];
                    if (edges) {
                        for (let e = 0; e < edges.length; e += 1) {
                            const nxt = edges[e];
                            if (inCand[nxt] && !seenReach[nxt]) {
                                seenReach[nxt] = 1;
                                bfsStack.push(nxt);
                            }
                        }
                    }
                }
                for (let r = 0; r < reached.length; r += 1) seenReach[reached[r]] = 0;
            }
            for (let ki = 0; ki < keys.length; ki += 1) {
                const di = candKeysI32[keysStart + ki];
                if (di >= 0) inCand[di] = 0;
            }

            const hasNodePrice = node.price !== undefined && node.price !== null;
            const hasNullHorizon = node.horizonHours === null;
            const cFlags = (row.candidate?.firstWeaponGrade ? 1 : 0)
                | (completionKey !== null && node.key === completionKey ? 2 : 0)
                | (arenaValid ? 0 : 4)
                | (hasNodePrice ? 8 : 0)
                | (hasNullHorizon ? 16 : 0);

            const bi = ci * 9;
            const bf = ci * 7;
            candI32[bi] = famId;
            candI32[bi + 1] = targetDescIdx;
            candI32[bi + 2] = keysStart;
            candI32[bi + 3] = keys.length;
            candI32[bi + 4] = lexRank[ci];
            candI32[bi + 5] = locRank[ci];
            candI32[bi + 6] = cFlags;
            candI32[bi + 7] = stockStart;
            candI32[bi + 8] = totalCandStock - stockStart;

            candF64[bf] = hasNodePrice ? nonnegative(node.price) : 0;
            candF64[bf + 1] = nonnegative(node.valueHours) * (1 - Math.min(1, nonnegative(node.progress)));
            candF64[bf + 2] = nonnegative(node.progressionPriority);
            candF64[bf + 3] = nonnegative(node.benefitPerHour);
            candF64[bf + 4] = nonnegative(node.notBeforeHours);
            candF64[bf + 5] = node.horizonHours === undefined || node.horizonHours === null
                ? Infinity : Number(node.horizonHours);
            candF64[bf + 6] = nonnegative(node.reserved);
        }

        countsI32[0] = nDescs;
        countsI32[1] = totalPaths;
        countsI32[2] = totalReqs;
        countsI32[3] = nTripKeys;
        countsI32[4] = nCands;
        countsI32[5] = totalCandKeys;
        countsI32[6] = totalCandStock;
        countsI32[7] = (hasStockFor ? 1 : 0) | (luxury ? 2 : 0);
        countsI32[8] = gearRootsLimit;
        countsI32[9] = gearRoundsLimit;
        countsI32[10] = maxNodes;

        paramsF64[0] = Number(hourAdena) || 0;
        paramsF64[1] = Number(wallet) || 0;
        paramsF64[2] = Number(refillReserve) || 0;

        let status = addon.wishAdmitGear(
            countsI32, paramsF64,
            descI32, descF64,
            pathI32, pathF64,
            reqI32, reqF64,
            candI32, candF64,
            candKeysI32,
            candStockI32, candOwnedF64, candIncomingF64,
            aOutI32, aOutF64
        );
        if (status === -1) {
            const needI32 = aOutI32[0];
            const needF64 = aOutI32[1];
            aOutI32 = ensureBufCapacity(aOutI32, needI32, Int32Array);
            aOutF64 = ensureBufCapacity(aOutF64, needF64, Float64Array);
            if (useShared) { admitOutI32 = aOutI32; admitOutF64 = aOutF64; }
            status = addon.wishAdmitGear(
                countsI32, paramsF64,
                descI32, descF64,
                pathI32, pathF64,
                reqI32, reqF64,
                candI32, candF64,
                candKeysI32,
                candStockI32, candOwnedF64, candIncomingF64,
                aOutI32, aOutF64
            );
        }
        if (status !== 1) {
            throw new Error(`wishAdmitGear failed with status ${status}`);
        }

        const evaluations = aOutI32[0];
        const rounds = aOutI32[1];
        const gearRootsDropped = aOutI32[2];
        const nAdmitted = aOutI32[3];
        const nPending = aOutI32[4];

        const admitted = new Array(nAdmitted);
        let ip = 5;
        let fp = 0;
        for (let i = 0; i < nAdmitted; i += 1) {
            const ci = aOutI32[ip];
            const cEvals = aOutI32[ip + 1];
            const flags = aOutI32[ip + 2];
            ip += 3;
            const row = gear[ci];
            admitted[i] = {
                row,
                witness: {
                    key: row?.node?.key,
                    family: row?.family,
                    scratch: Array.isArray(row?.keys) ? row.keys.length : 0,
                    evaluations: cEvals,
                    price: aOutF64[fp],
                    effort: aOutF64[fp + 1],
                    valueHours: aOutF64[fp + 2],
                    supported: (flags & 1) !== 0,
                    resolved: (flags & 2) !== 0
                }
            };
            fp += 3;
        }

        const pending = new Array(nPending);
        for (let i = 0; i < nPending; i += 1) {
            const ci = aOutI32[ip];
            const reasonCode = aOutI32[ip + 1];
            ip += 2;
            pending[i] = {
                key: gear[ci]?.node?.key,
                reason: PENDING_REASON_BY_CODE[reasonCode] || 'evaluation_limit'
            };
        }

        return { evaluations, rounds, gearRootsDropped, admitted, pending };
    } finally {
        if (useShared) admitBusy = false;
    }
}

module.exports = { loadNativeAddon, createNativeBackend, admitGearNative };
