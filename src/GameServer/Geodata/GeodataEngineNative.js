'use strict';
// Worker-safe optional native Rust adapter for `GeodataEngine` (Wave 5).
// Wraps `walkStraight` (powering both `canWalkStraight` and `straightMoveEnd`),
// `hasLineOfSight`, `findPath`, and `findPathSteps` (chunked resumable A* for
// responsive `PathfindingWorker` cancellation) with `NativeGeodataWorld`
// (`crates/l2-geodata-core` + Aeneas/Lean-verified `crates/l2-geodata-verified`).
//
// Zero edits to `GeodataEngine.js`, `GardenOfEvaBarriers.js`, or `VirtualObstacles/`
// (preserves `TableFingerprint.js`). Pure-JS fallback is always intact and selectable
// via `L2NODE_DISABLE_NATIVE=1`.

const fs = require('node:fs');
const path = require('node:path');
const { CASTLES } = require('../Siege/Rules');
const SiegeBarriers = require('../Siege/Barriers');
const GardenOfEvaBarriers = require('./GardenOfEvaBarriers');
const VirtualObstacles = require('./VirtualObstacles/index');
const { doors: GOE_DOORS } = require('../../../data/World/garden_of_eva_doors.json');

const ADDON_BASE_DIR = path.resolve(__dirname, '../../../crates/l2-napi');
const ADDON_CANDIDATES = [
    path.join(ADDON_BASE_DIR, `l2_napi.${process.platform}-${process.arch}.node`),
    path.join(ADDON_BASE_DIR, 'l2_napi.node')
];
const EXPECTED_ABI = 7;
const MAX_ASTAR_NODES_CAP = 500_000;
const MAX_OBSTACLES_PER_REGION = 4096;
const MAX_POLYGON_POINTS = 256;
const MAX_REGION_RETRIES = 64;
const MAX_LAYER_STEP = 64;
const MAX_RETAINED_PATH_FLOATS = 4096 * 3;
// Nodes expanded per generator yield inside `findPathSteps` (~1.5-2.5ms in Rust),
// ensuring `PathfindingWorker` checks `cancelFlag` and `SLICE_MS` promptly.
const STEP_CHUNK_NODES = 2048;
const FALLBACK = Symbol('geodata_native_fallback');
const INSTALLED = Symbol('geodata_native_installed');

let addon = undefined;
let envLocked = false;
let envDisabled = false;

function loadAddon() {
    if (addon !== undefined) return addon;
    for (let i = 0; i < ADDON_CANDIDATES.length; i++) {
        if (!fs.existsSync(ADDON_CANDIDATES[i])) continue;
        try {
            const mod = require(ADDON_CANDIDATES[i]);
            if (typeof mod?.nativeAbiVersion === 'function'
                && mod.nativeAbiVersion() === EXPECTED_ABI
                && typeof mod.NativeGeodataWorld === 'function') {
                addon = mod;
                return addon;
            }
        } catch {
            // Try next platform binary path; fall back cleanly to pure JS if absent.
        }
    }
    addon = null;
    return addon;
}

function isEnabled() {
    if (envLocked ? envDisabled : process.env.L2NODE_DISABLE_NATIVE === '1') return false;
    return loadAddon() !== null;
}

function setLockEnv(disabled = process.env.L2NODE_DISABLE_NATIVE === '1') {
    envLocked = true;
    envDisabled = Boolean(disabled);
}

const origVirtualCheck = VirtualObstacles.checkObstacle;
const origSiegeBlocks = SiegeBarriers.blocks;
const origGoeBlocks = GardenOfEvaBarriers.blocks;

function footprintFor({ bounds, footprint, group, position }) {
    const [minX, minY, minZ, maxX, maxY, maxZ] = bounds;
    const points = footprint || [[minX, minY], [maxX, minY], [maxX, maxY], [minX, maxY]];
    const edge = (a, b) => [points[b][0] - points[a][0], points[b][1] - points[a][1]];
    const [dx, dy] = [edge(0, 1), edge(1, 2)].sort((a, b) => Math.hypot(...b) - Math.hypot(...a))[0];
    const length = Math.hypot(dx, dy);
    const tx = dx / length, ty = dy / length;
    const nx = -ty, ny = tx;
    const along = points.map(([x, y]) => x * tx + y * ty);
    const across = points.map(([x, y]) => x * nx + y * ny);
    const padding = group === 'wall' ? 0 : 1;
    return {
        posX: position.locX,
        posY: position.locY,
        posZ: position.locZ,
        tx,
        ty,
        nx,
        ny,
        minZ,
        maxZ,
        min: Math.min(...along) - padding,
        max: Math.max(...along) + padding,
        plane: (Math.min(...across) + Math.max(...across)) / 2
    };
}

function buildStaticBarrierBuffers() {
    const castleBounds = new Float64Array(CASTLES.length * 6);
    const castleDoorCounts = new Uint32Array(CASTLES.length);
    let totalDoors = 0;
    for (let i = 0; i < CASTLES.length; i++) {
        const doors = CASTLES[i].doors || [];
        castleDoorCounts[i] = doors.length;
        totalDoors += doors.length;
    }
    const doorF64 = new Float64Array(totalDoors * 12);
    let dCursor = 0;
    for (let i = 0; i < CASTLES.length; i++) {
        const doors = CASTLES[i].doors || [];
        let minX = Infinity, minY = Infinity, minZ = Infinity;
        let maxX = -Infinity, maxY = -Infinity, maxZ = -Infinity;
        for (let d = 0; d < doors.length; d++) {
            const b = doors[d].bounds;
            if (b[0] - 1 < minX) minX = b[0] - 1;
            if (b[1] - 1 < minY) minY = b[1] - 1;
            if (b[2] < minZ) minZ = b[2];
            if (b[3] + 1 > maxX) maxX = b[3] + 1;
            if (b[4] + 1 > maxY) maxY = b[4] + 1;
            if (b[5] > maxZ) maxZ = b[5];
            const fp = footprintFor(doors[d]);
            const fo = dCursor * 12;
            doorF64[fo] = fp.posX;
            doorF64[fo + 1] = fp.posY;
            doorF64[fo + 2] = fp.posZ;
            doorF64[fo + 3] = fp.tx;
            doorF64[fo + 4] = fp.ty;
            doorF64[fo + 5] = fp.nx;
            doorF64[fo + 6] = fp.ny;
            doorF64[fo + 7] = fp.minZ;
            doorF64[fo + 8] = fp.maxZ;
            doorF64[fo + 9] = fp.min;
            doorF64[fo + 10] = fp.max;
            doorF64[fo + 11] = fp.plane;
            dCursor++;
        }
        const bo = i * 6;
        castleBounds[bo] = minX;
        castleBounds[bo + 1] = minY;
        castleBounds[bo + 2] = minZ;
        castleBounds[bo + 3] = maxX;
        castleBounds[bo + 4] = maxY;
        castleBounds[bo + 5] = maxZ;
    }

    const goeDoorBounds = new Float64Array(GOE_DOORS.length * 6);
    for (let i = 0; i < GOE_DOORS.length; i++) {
        const box = GOE_DOORS[i].bounds;
        const o = i * 6;
        goeDoorBounds[o] = box.minX;
        goeDoorBounds[o + 1] = box.minY;
        goeDoorBounds[o + 2] = box.minZ;
        goeDoorBounds[o + 3] = box.maxX;
        goeDoorBounds[o + 4] = box.maxY;
        goeDoorBounds[o + 5] = box.maxZ;
    }

    return { castleBounds, castleDoorCounts, doorF64, goeDoorBounds };
}

let staticBarrierBuffers = null;

// Per-thread `NativeGeodataWorld` state + zero-alloc reusable scratch buffers.
let world = null;
let evalBusy = false;
// Monotonic token identifying the current stepped search session; abandoning a
// generator without calling `.return()` never permanently locks out native,
// while resuming a superseded generator falls back cleanly to pure JS.
let nextStepToken = 1;
let activeStepToken = 0;
let lastRegionsRef = null;
let lastMissingRef = null;
let trackedRegions = [];
const trackedRegionIndex = new Map();

let lastObstaclesRef = null;
let lastNavRevision = null;
let obstacleSnapshot = [];
let obstaclesUnsupported = false;

let cachedSiegeSab = null;
let siegeStateView = null;
let siegeMaskScratch = new Int32Array(CASTLES.length);
let cachedGoeSab = null;
let goeStateView = null;

const coordsF64 = new Float64Array(6);
const walkOutI32 = new Int32Array(2);
const walkOutF64 = new Float64Array(1);
const losOutI32 = new Int32Array(2);
const pathOptsF64 = new Float64Array(3);
const pathOptsI32 = new Int32Array(2);
const pathOutMeta = new Int32Array(2);
let pathOutPoints = new Float64Array(1024 * 3);

function ensureWorld() {
    if (world) return world;
    const mod = loadAddon();
    if (!mod) return null;
    const next = new mod.NativeGeodataWorld();
    if (!staticBarrierBuffers) staticBarrierBuffers = buildStaticBarrierBuffers();
    next.setSiegeCastles(
        staticBarrierBuffers.castleBounds,
        staticBarrierBuffers.castleDoorCounts,
        staticBarrierBuffers.doorF64
    );
    next.setGardenOfEvaDoors(staticBarrierBuffers.goeDoorBounds);
    world = next;
    return world;
}

function clearTrackedRegions(w) {
    if (w) w.clearRegions();
    trackedRegions = [];
    trackedRegionIndex.clear();
}

function reset() {
    world = null;
    activeStepToken = 0;
    lastRegionsRef = null;
    lastMissingRef = null;
    trackedRegions = [];
    trackedRegionIndex.clear();
    lastObstaclesRef = null;
    lastNavRevision = null;
    obstacleSnapshot = [];
    obstaclesUnsupported = false;
}

function readBarrierMasks() {
    const sBuf = SiegeBarriers.sharedBuffer();
    if (sBuf !== cachedSiegeSab) {
        cachedSiegeSab = sBuf;
        siegeStateView = new Int32Array(sBuf);
        if (siegeMaskScratch.length !== siegeStateView.length) {
            siegeMaskScratch = new Int32Array(siegeStateView.length);
        }
    }
    for (let i = 0; i < siegeStateView.length; i++) {
        siegeMaskScratch[i] = Atomics.load(siegeStateView, i);
    }

    const gBuf = GardenOfEvaBarriers.sharedBuffer();
    if (gBuf !== cachedGoeSab) {
        cachedGoeSab = gBuf;
        goeStateView = new Int32Array(gBuf);
    }
    return Atomics.load(goeStateView, 0) === 1;
}

function doorWallCode(wall) {
    if (wall === 'N') return 1;
    if (wall === 'S') return 2;
    if (wall === 'W') return 3;
    if (wall === 'E') return 4;
    return 0;
}

function obstaclesDrifted(obsMap, navRev) {
    if (obsMap !== lastObstaclesRef || navRev !== lastNavRevision) return true;
    let keyCount = 0;
    for (const k in obsMap) {
        if (Object.prototype.hasOwnProperty.call(obsMap, k)) keyCount++;
    }
    if (keyCount !== obstacleSnapshot.length) return true;
    for (let i = 0; i < obstacleSnapshot.length; i++) {
        const snap = obstacleSnapshot[i];
        const locs = obsMap[snap.key];
        if (locs !== snap.locs) return true;
        const len = Array.isArray(locs) ? locs.length : -1;
        if (len !== snap.len) return true;
        if (len > 0) {
            const items = snap.items;
            for (let j = 0; j < len; j++) {
                const loc = locs[j];
                const prev = items[j];
                if (loc !== prev.loc) return true;
                if (!loc) continue;
                const b = loc.buildings;
                const w = loc.walls;
                if (b !== prev.buildings || (Array.isArray(b) ? b.length : -1) !== prev.bLen) return true;
                if (w !== prev.walls || (Array.isArray(w) ? w.length : -1) !== prev.wLen) return true;
            }
        }
    }
    return false;
}

function syncObstaclesIfNeeded(w, engine) {
    const obsMap = VirtualObstacles?.obstaclesByRegion;
    const navRev = engine.navigationRevision || 0;
    if (!obsMap || typeof obsMap !== 'object') {
        if (lastObstaclesRef !== null) {
            w.clearObstacles();
            lastObstaclesRef = null;
            lastNavRevision = navRev;
            obstacleSnapshot = [];
            obstaclesUnsupported = false;
        }
        return true;
    }
    if (!obstaclesDrifted(obsMap, navRev)) {
        return !obstaclesUnsupported;
    }
    w.clearObstacles();
    lastObstaclesRef = obsMap;
    lastNavRevision = navRev;
    obstacleSnapshot = [];
    obstaclesUnsupported = false;

    const keys = Object.keys(obsMap);
    for (let k = 0; k < keys.length; k++) {
        const key = keys[k];
        const locs = obsMap[key];
        const isArr = Array.isArray(locs);
        const items = isArr ? new Array(locs.length) : null;
        if (isArr) {
            for (let i = 0; i < locs.length; i++) {
                const loc = locs[i];
                const b = loc?.buildings;
                const wallList = loc?.walls;
                items[i] = {
                    loc,
                    buildings: b,
                    bLen: Array.isArray(b) ? b.length : -1,
                    walls: wallList,
                    wLen: Array.isArray(wallList) ? wallList.length : -1
                };
            }
        }
        obstacleSnapshot.push({ key, locs, len: isArr ? locs.length : -1, items });
        if (!isArr || locs.length === 0) continue;
        const sep = key.indexOf('_');
        if (sep <= 0) continue;
        const rx = Number(key.slice(0, sep));
        const ry = Number(key.slice(sep + 1));
        if (!Number.isInteger(rx) || !Number.isInteger(ry)) continue;

        const types = [];
        const f64s = [];
        const polyXY = [];

        for (let i = 0; i < locs.length; i++) {
            const loc = locs[i];
            if (!loc) continue;
            if (Array.isArray(loc.buildings)) {
                for (let j = 0; j < loc.buildings.length; j++) {
                    const b = loc.buildings[j];
                    if (!b) continue;
                    if (b.type === 'circle') {
                        types.push(0);
                        f64s.push(Number(b.x), Number(b.y), Number(b.r) * Number(b.r), 0, 0, 0, 0);
                    } else if (b.type === 'polygon' && Array.isArray(b.points) && b.points.length >= 3) {
                        if (b.points.length > MAX_POLYGON_POINTS) {
                            obstaclesUnsupported = true;
                            return false;
                        }
                        const start = polyXY.length / 2;
                        let minX = Infinity, maxX = -Infinity, minY = Infinity, maxY = -Infinity;
                        for (let p = 0; p < b.points.length; p++) {
                            const px = Number(b.points[p][0]);
                            const py = Number(b.points[p][1]);
                            if (px < minX) minX = px;
                            if (px > maxX) maxX = px;
                            if (py < minY) minY = py;
                            if (py > maxY) maxY = py;
                            polyXY.push(px, py);
                        }
                        types.push(1);
                        f64s.push(start, b.points.length, minX, maxX, minY, maxY, 0);
                    } else if (b.type === 'box_door') {
                        types.push(2);
                        f64s.push(
                            Number(b.minX), Number(b.maxX), Number(b.minY), Number(b.maxY),
                            doorWallCode(b.doorWall), Number(b.doorMin), Number(b.doorMax)
                        );
                    }
                }
            }
            if (Array.isArray(loc.walls)) {
                for (let j = 0; j < loc.walls.length; j++) {
                    const wall = loc.walls[j];
                    if (!wall) continue;
                    if (wall.type === 'horizontal') {
                        types.push(3);
                        f64s.push(
                            Number(wall.y), Number(wall.minX), Number(wall.maxX),
                            Number(wall.gateX), Number(wall.gateWidth) / 2, 0, 0
                        );
                    } else if (wall.type === 'vertical') {
                        types.push(4);
                        f64s.push(
                            Number(wall.x), Number(wall.minY), Number(wall.maxY),
                            Number(wall.gateY), Number(wall.gateWidth) / 2, 0, 0
                        );
                    }
                }
            }
        }
        if (types.length > MAX_OBSTACLES_PER_REGION) {
            obstaclesUnsupported = true;
            return false;
        }
        if (types.length > 0) {
            w.setRegionObstacles(
                rx,
                ry,
                Uint8Array.from(types),
                Float64Array.from(f64s),
                Float64Array.from(polyXY)
            );
        }
    }
    return true;
}

function syncTrackedRegions(w, engine) {
    const regions = engine.regions;
    const missing = engine.missing;
    if (regions !== lastRegionsRef || missing !== lastMissingRef) {
        clearTrackedRegions(w);
        lastRegionsRef = regions;
        lastMissingRef = missing;
        return;
    }
    for (let i = 0; i < trackedRegions.length; i++) {
        const entry = trackedRegions[i];
        if (regions[entry.key] !== entry.buffer
            || engine[entry.indexProp] !== entry.index
            || Boolean(missing[entry.key]) !== entry.missing) {
            clearTrackedRegions(w);
            return;
        }
    }
}

function recordTrackedRegion(key, indexProp, buffer, index, missing) {
    const pos = trackedRegionIndex.get(key);
    const entry = { key, indexProp, buffer, index, missing };
    if (pos !== undefined) {
        trackedRegions[pos] = entry;
    } else {
        trackedRegionIndex.set(key, trackedRegions.length);
        trackedRegions.push(entry);
    }
}

function registerRegionOnDemand(w, engine, rx, ry) {
    const key = `${rx}_${ry}`;
    const indexProp = `index_${key}`;
    if (!engine.regions[key] && !engine.missing[key]) {
        engine.getRegionBuffer(rx, ry);
    }
    const buf = engine.regions[key];
    const idx = engine[indexProp];
    if (buf && idx) {
        if (!(buf instanceof Uint8Array) || !(idx instanceof Int32Array) || idx.length !== 65536) {
            return false;
        }
        w.registerRegion(rx, ry, idx, buf);
        recordTrackedRegion(key, indexProp, buf, idx, Boolean(engine.missing[key]));
        return true;
    }
    if (!buf && !idx) {
        w.registerMissingRegion(rx, ry);
        recordTrackedRegion(key, indexProp, undefined, undefined, Boolean(engine.missing[key]));
        return true;
    }
    // Partial test fixture (buffer without offset index or index without raw buffer): defer to JS.
    return false;
}

function coordsValid(a, b, c, d, e, f) {
    return Number.isFinite(a) && Number.isFinite(b) && Number.isFinite(c)
        && Number.isFinite(d) && Number.isFinite(e) && Number.isFinite(f);
}

function finishPathResult(w, rc, options) {
    let nodesExpanded;
    let exhausted = false;
    let targetFound = false;
    let scratch = pathOutPoints;
    if (rc === -1) {
        const needed = pathOutMeta[0];
        nodesExpanded = pathOutMeta[1];
        targetFound = true;
        const neededFloats = Math.max(needed, 1) * 3;
        if (neededFloats <= MAX_RETAINED_PATH_FLOATS) {
            pathOutPoints = new Float64Array(neededFloats);
            scratch = pathOutPoints;
        } else {
            scratch = new Float64Array(neededFloats);
        }
        rc = w.drainPendingPath(scratch);
        if (rc < 0) return FALLBACK;
    } else {
        nodesExpanded = pathOutMeta[0];
        const flags = pathOutMeta[1];
        exhausted = rc === 0 && (flags & 1) !== 0;
        targetFound = rc > 0 || (flags & 2) !== 0;
    }

    const found = rc > 0;
    if (nodesExpanded > 0) {
        if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true
            && options.debug !== false) {
            console.log(`findPath :: nodesExpanded = ${nodesExpanded}, targetNodeFound = ${targetFound}`);
        }
        if (options.searchStats) {
            options.searchStats.exhausted = !found && exhausted;
        }
    }
    if (!found) return null;
    const result = new Array(rc);
    for (let i = 0; i < rc; i++) {
        const o = i * 3;
        result[i] = {
            locX: scratch[o],
            locY: scratch[o + 1],
            locZ: scratch[o + 2]
        };
    }
    return result;
}

function parseFindPathOptions(maxNodes, opts) {
    const effectiveMaxNodes = maxNodes === undefined ? 2000 : Number(maxNodes);
    if (!Number.isFinite(effectiveMaxNodes) || effectiveMaxNodes < 0 || effectiveMaxNodes > MAX_ASTAR_NODES_CAP) {
        return null;
    }
    const options = opts || {};
    const preserveTurns = options.preserveTurns === true;
    const goalRadius = Math.max(0, Number(options.goalRadius || 0));
    const goalZTolerance = goalRadius > 0
        ? Math.max(MAX_LAYER_STEP, Number(options.goalZTolerance || MAX_LAYER_STEP))
        : 0;
    const heuristicWeight = Math.max(1, Number(options.heuristicWeight || 1));
    if (!Number.isFinite(goalRadius) || !Number.isFinite(goalZTolerance) || !Number.isFinite(heuristicWeight)) {
        return null;
    }
    return {
        options,
        effectiveMaxNodes: Math.trunc(effectiveMaxNodes),
        preserveTurns,
        goalRadius,
        goalZTolerance,
        heuristicWeight
    };
}

function install(engine, options = {}) {
    if (!engine || engine[INSTALLED]) return engine;
    if (options.lockEnv) setLockEnv(process.env.L2NODE_DISABLE_NATIVE === '1');

    const orig = {
        getCellData: engine.getCellData,
        readCell: engine.readCell,
        stepTo: engine.stepTo,
        checkVirtualObstacles: engine.checkVirtualObstacles,
        getRegionBuffer: engine.getRegionBuffer,
        hasGeo: engine.hasGeo,
        walkStraight: engine.walkStraight,
        canWalkStraight: engine.canWalkStraight,
        hasLineOfSight: engine.hasLineOfSight,
        findPath: engine.findPath,
        findPathSteps: engine.findPathSteps
    };

    function canUseNative(target, requireWrappedWalk = false) {
        if (evalBusy || !isEnabled()) return false;
        if (target.getCellData !== orig.getCellData
            || target.readCell !== orig.readCell
            || target.stepTo !== orig.stepTo
            || target.checkVirtualObstacles !== orig.checkVirtualObstacles
            || target.getRegionBuffer !== orig.getRegionBuffer
            || target.hasGeo !== orig.hasGeo
            || target.canWalkStraight !== orig.canWalkStraight) {
            return false;
        }
        if (requireWrappedWalk && target.walkStraight !== wrappedWalkStraight) return false;
        if (VirtualObstacles.checkObstacle !== origVirtualCheck) return false;
        if (SiegeBarriers.blocks !== origSiegeBlocks) return false;
        if (GardenOfEvaBarriers.blocks !== origGoeBlocks) return false;
        return true;
    }

    function runWalkStraight(target, fromX, fromY, fromZ, toX, toY, toZ, stop) {
        if (!canUseNative(target) || !coordsValid(fromX, fromY, fromZ, toX, toY, toZ)) {
            return orig.walkStraight.call(target, fromX, fromY, fromZ, toX, toY, toZ, stop);
        }
        const w = ensureWorld();
        if (!w) {
            return orig.walkStraight.call(target, fromX, fromY, fromZ, toX, toY, toZ, stop);
        }
        evalBusy = true;
        try {
            if (!syncObstaclesIfNeeded(w, target)) {
                return orig.walkStraight.call(target, fromX, fromY, fromZ, toX, toY, toZ, stop);
            }
            syncTrackedRegions(w, target);
            const gardenClosed = readBarrierMasks();
            coordsF64[0] = fromX;
            coordsF64[1] = fromY;
            coordsF64[2] = fromZ;
            coordsF64[3] = toX;
            coordsF64[4] = toY;
            coordsF64[5] = toZ;

            for (let attempt = 0; attempt < MAX_REGION_RETRIES; attempt++) {
                const hints = (target.hasGeo(fromX, fromY) ? 1 : 0) | (target.hasGeo(toX, toY) ? 2 : 0);
                const rc = w.walkStraight(coordsF64, gardenClosed, siegeMaskScratch, hints, walkOutI32, walkOutF64);
                if (rc === -2) {
                    if (!registerRegionOnDemand(w, target, walkOutI32[0], walkOutI32[1])) break;
                    continue;
                }
                if (stop) {
                    stop.cx = walkOutI32[0];
                    stop.cy = walkOutI32[1];
                    stop.cz = walkOutF64[0];
                }
                return rc === 1;
            }
        } catch {
            // Fall back transparently to pure JS on any native error.
        } finally {
            evalBusy = false;
        }
        return orig.walkStraight.call(target, fromX, fromY, fromZ, toX, toY, toZ, stop);
    }

    function runHasLineOfSight(target, fromX, fromY, fromZ, toX, toY, toZ) {
        if (!canUseNative(target) || !coordsValid(fromX, fromY, fromZ, toX, toY, toZ)) {
            return orig.hasLineOfSight.call(target, fromX, fromY, fromZ, toX, toY, toZ);
        }
        const w = ensureWorld();
        if (!w) {
            return orig.hasLineOfSight.call(target, fromX, fromY, fromZ, toX, toY, toZ);
        }
        evalBusy = true;
        try {
            if (!syncObstaclesIfNeeded(w, target)) {
                return orig.hasLineOfSight.call(target, fromX, fromY, fromZ, toX, toY, toZ);
            }
            syncTrackedRegions(w, target);
            const gardenClosed = readBarrierMasks();
            coordsF64[0] = fromX;
            coordsF64[1] = fromY;
            coordsF64[2] = fromZ;
            coordsF64[3] = toX;
            coordsF64[4] = toY;
            coordsF64[5] = toZ;

            for (let attempt = 0; attempt < MAX_REGION_RETRIES; attempt++) {
                const rc = w.hasLineOfSight(coordsF64, gardenClosed, siegeMaskScratch, losOutI32);
                if (rc === -2) {
                    if (!registerRegionOnDemand(w, target, losOutI32[0], losOutI32[1])) break;
                    continue;
                }
                return rc === 1;
            }
        } catch {
            // Fall back transparently to pure JS on any native error.
        } finally {
            evalBusy = false;
        }
        return orig.hasLineOfSight.call(target, fromX, fromY, fromZ, toX, toY, toZ);
    }

    function runFindPathOneShot(target, startX, startY, startZ, endX, endY, endZ, maxNodes, opts) {
        if (!canUseNative(target, true) || !coordsValid(startX, startY, startZ, endX, endY, endZ)) {
            return FALLBACK;
        }
        const parsed = parseFindPathOptions(maxNodes, opts);
        if (!parsed) return FALLBACK;
        const w = ensureWorld();
        if (!w) return FALLBACK;

        // Supersede any abandoned stepped session cleanly (if a paused generator
        // resumes later, its token check falls back to pure JS instead of clobbering).
        const myToken = ++nextStepToken;
        activeStepToken = myToken;
        evalBusy = true;
        try {
            if (!syncObstaclesIfNeeded(w, target)) return FALLBACK;
            syncTrackedRegions(w, target);
            const gardenClosed = readBarrierMasks();

            coordsF64[0] = startX;
            coordsF64[1] = startY;
            coordsF64[2] = startZ;
            coordsF64[3] = endX;
            coordsF64[4] = endY;
            coordsF64[5] = endZ;

            pathOptsF64[0] = parsed.goalRadius;
            pathOptsF64[1] = parsed.goalZTolerance;
            pathOptsF64[2] = parsed.heuristicWeight;
            pathOptsI32[0] = parsed.effectiveMaxNodes;
            pathOptsI32[1] = parsed.preserveTurns ? 1 : 0;

            let started = false;
            for (let attempt = 0; attempt < MAX_REGION_RETRIES; attempt++) {
                const hints = (target.hasGeo(startX, startY) ? 1 : 0) | (target.hasGeo(endX, endY) ? 2 : 0);
                const rc = w.startFindPath(
                    coordsF64,
                    pathOptsF64,
                    pathOptsI32,
                    gardenClosed,
                    siegeMaskScratch,
                    hints,
                    pathOutPoints,
                    pathOutMeta
                );
                if (rc === -2) {
                    if (!registerRegionOnDemand(w, target, pathOutMeta[0], pathOutMeta[1])) {
                        return FALLBACK;
                    }
                    continue;
                }
                if (rc === -3) {
                    started = true;
                    break;
                }
                return finishPathResult(w, rc, parsed.options);
            }
            if (!started) return FALLBACK;

            for (let attempt = 0; attempt < MAX_REGION_RETRIES; attempt++) {
                const rc = w.stepFindPath(
                    MAX_ASTAR_NODES_CAP + 1,
                    gardenClosed,
                    siegeMaskScratch,
                    pathOutPoints,
                    pathOutMeta
                );
                if (rc === -2) {
                    if (!registerRegionOnDemand(w, target, pathOutMeta[0], pathOutMeta[1])) {
                        return FALLBACK;
                    }
                    continue;
                }
                if (rc === -4) return FALLBACK;
                if (rc === -3) continue;
                return finishPathResult(w, rc, parsed.options);
            }
        } catch {
            // Fall back transparently to pure JS on any native error.
        } finally {
            if (w === world && activeStepToken === myToken) {
                try {
                    w.cancelFindPath();
                } catch {
                    // Ignore cleanup failure on aborted native session.
                }
                activeStepToken = 0;
            }
            evalBusy = false;
        }
        return FALLBACK;
    }

    function wrappedWalkStraight(fromX, fromY, fromZ, toX, toY, toZ, stop) {
        return runWalkStraight(this, fromX, fromY, fromZ, toX, toY, toZ, stop);
    }

    function wrappedHasLineOfSight(fromX, fromY, fromZ, toX, toY, toZ) {
        return runHasLineOfSight(this, fromX, fromY, fromZ, toX, toY, toZ);
    }

    function wrappedFindPath(startX, startY, startZ, endX, endY, endZ, maxNodes = 2000, opts = {}) {
        const res = runFindPathOneShot(this, startX, startY, startZ, endX, endY, endZ, maxNodes, opts);
        if (res !== FALLBACK) return res;
        return orig.findPath.call(this, startX, startY, startZ, endX, endY, endZ, maxNodes, opts);
    }

    function* wrappedFindPathSteps(startX, startY, startZ, endX, endY, endZ, maxNodes = 2000, opts = {}) {
        yield;
        if (!canUseNative(this, true) || !coordsValid(startX, startY, startZ, endX, endY, endZ)) {
            const gen = orig.findPathSteps.call(this, startX, startY, startZ, endX, endY, endZ, maxNodes, opts);
            gen.next();
            return yield* gen;
        }
        const parsed = parseFindPathOptions(maxNodes, opts);
        const w = parsed ? ensureWorld() : null;
        if (!parsed || !w) {
            const gen = orig.findPathSteps.call(this, startX, startY, startZ, endX, endY, endZ, maxNodes, opts);
            gen.next();
            return yield* gen;
        }

        const myToken = ++nextStepToken;
        activeStepToken = myToken;
        let fallbackToJs = false;
        try {
            let started = false;
            evalBusy = true;
            try {
                if (!syncObstaclesIfNeeded(w, this)) {
                    fallbackToJs = true;
                } else {
                    syncTrackedRegions(w, this);
                    const gardenClosed = readBarrierMasks();
                    coordsF64[0] = startX;
                    coordsF64[1] = startY;
                    coordsF64[2] = startZ;
                    coordsF64[3] = endX;
                    coordsF64[4] = endY;
                    coordsF64[5] = endZ;
                    pathOptsF64[0] = parsed.goalRadius;
                    pathOptsF64[1] = parsed.goalZTolerance;
                    pathOptsF64[2] = parsed.heuristicWeight;
                    pathOptsI32[0] = parsed.effectiveMaxNodes;
                    pathOptsI32[1] = parsed.preserveTurns ? 1 : 0;

                    for (let attempt = 0; attempt < MAX_REGION_RETRIES; attempt++) {
                        const hints = (this.hasGeo(startX, startY) ? 1 : 0) | (this.hasGeo(endX, endY) ? 2 : 0);
                        const rc = w.startFindPath(
                            coordsF64,
                            pathOptsF64,
                            pathOptsI32,
                            gardenClosed,
                            siegeMaskScratch,
                            hints,
                            pathOutPoints,
                            pathOutMeta
                        );
                        if (rc === -2) {
                            if (!registerRegionOnDemand(w, this, pathOutMeta[0], pathOutMeta[1])) {
                                fallbackToJs = true;
                                break;
                            }
                            continue;
                        }
                        if (rc === -3) {
                            started = true;
                            break;
                        }
                        const immediate = finishPathResult(w, rc, parsed.options);
                        if (immediate === FALLBACK) {
                            fallbackToJs = true;
                            break;
                        }
                        return immediate;
                    }
                    if (!started && !fallbackToJs) fallbackToJs = true;
                }
            } catch {
                fallbackToJs = true;
            } finally {
                evalBusy = false;
            }

            if (!fallbackToJs) {
                let regionLoads = 0;
                for (;;) {
                    let stepRc = -3;
                    let stepRes = FALLBACK;
                    evalBusy = true;
                    try {
                        if (w !== world || activeStepToken !== myToken) {
                            fallbackToJs = true;
                        } else {
                            const gardenClosed = readBarrierMasks();
                            stepRc = w.stepFindPath(
                                STEP_CHUNK_NODES,
                                gardenClosed,
                                siegeMaskScratch,
                                pathOutPoints,
                                pathOutMeta
                            );
                            if (stepRc === -2) {
                                regionLoads++;
                                if (regionLoads > MAX_REGION_RETRIES
                                    || !registerRegionOnDemand(w, this, pathOutMeta[0], pathOutMeta[1])) {
                                    fallbackToJs = true;
                                }
                            } else if (stepRc === -4) {
                                fallbackToJs = true;
                            } else if (stepRc !== -3) {
                                stepRes = finishPathResult(w, stepRc, parsed.options);
                                if (stepRes === FALLBACK) fallbackToJs = true;
                            }
                        }
                    } catch {
                        fallbackToJs = true;
                    } finally {
                        evalBusy = false;
                    }

                    if (fallbackToJs) break;
                    if (stepRc === -2) continue;
                    if (stepRc === -3) {
                        yield;
                        // Abort cleanly to JS if native was disabled, reset, superseded, or mutated across yield.
                        if (w !== world || activeStepToken !== myToken || !canUseNative(this, true)) {
                            fallbackToJs = true;
                            break;
                        }
                        continue;
                    }
                    return stepRes;
                }
            }
        } finally {
            if (w === world && activeStepToken === myToken) {
                try {
                    w.cancelFindPath();
                } catch {
                    // Ignore cleanup failure on aborted native session.
                }
                activeStepToken = 0;
            }
        }

        const gen = orig.findPathSteps.call(this, startX, startY, startZ, endX, endY, endZ, maxNodes, opts);
        gen.next();
        return yield* gen;
    }

    engine.walkStraight = wrappedWalkStraight;
    engine.hasLineOfSight = wrappedHasLineOfSight;
    engine.findPath = wrappedFindPath;
    engine.findPathSteps = wrappedFindPathSteps;
    engine[INSTALLED] = true;
    return engine;
}

module.exports = {
    EXPECTED_ABI,
    isEnabled,
    setLockEnv,
    install,
    reset
};
