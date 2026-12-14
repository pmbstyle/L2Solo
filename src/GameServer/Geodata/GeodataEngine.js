const path = require('path');
const { isMainThread } = require('worker_threads');
const SharedGeodata = require('./SharedGeodata');
const GardenOfEvaBarriers = require('./GardenOfEvaBarriers');
const SiegeBarriers = require('../Siege/Barriers');
const GeodataEngineNative = require('./GeodataEngineNative');
const VirtualObstacles = invoke('GameServer/Geodata/VirtualObstacles/index');

const REGION_OFFSET_X = 20;
const REGION_OFFSET_Y = 18;
// A layer count is one byte in the L2J block format.
const MAX_CELL_LAYERS = 256;
// Where the latest straightMoveEnd walk stopped: scratch of that one call,
// read before it returns and never kept (no allocation on the sight path).
const walkStop = { cx: 0, cy: 0, cz: 0 };
// Scratch of one getHeight or getCellData read, overwritten by the next.
const heightCell = newCellSlot();
let sharedGeodata = null;

function getSharedGeodata(directory) {
    if (!sharedGeodata) {
        if (!isMainThread) throw new Error('Worker geodata requires a shared descriptor before use');
        sharedGeodata = SharedGeodata.create(directory);
    }
    return sharedGeodata;
}

function getRegionX(x) {
    return (x >> 15) + REGION_OFFSET_X;
}

function getRegionY(y) {
    return (y >> 15) + REGION_OFFSET_Y;
}

function getLocalX(x, regionX) {
    return x - ((regionX - REGION_OFFSET_X) << 15);
}

function getLocalY(y, regionY) {
    return y - ((regionY - REGION_OFFSET_Y) << 15);
}

// The layers of a geodata cell, filled into a caller's slot { n, z, nswe }
// (an Int16Array and a Uint8Array of MAX_CELL_LAYERS): n layers, each its
// floor and its NSWE sides. The one decoder of the L2J block format (Lisvus
// FlatBlock, ComplexBlock, MultilayerBlock): a flat block is one layer open on
// every side, a complex block one layer with its own sides, a multilayer block
// the cell's layers (none for an empty cell, as for an unknown block type).
function decodeCell(buffer, blockOffset, cellX, cellY, slot) {
    const type = buffer.readUInt8(blockOffset);
    if (type === 0) {
        slot.n = 1;
        slot.z[0] = buffer.readInt16LE(blockOffset + 1);
        slot.nswe[0] = 15;
        return slot;
    }
    if (type === 1) {
        const value = buffer.readInt16LE(blockOffset + 1 + (((cellX * 8) + cellY) * 2));
        slot.n = 1;
        slot.z[0] = ((value & 0xFFF0) << 16) >> 17;
        slot.nswe[0] = value & 0x000F;
        return slot;
    }
    slot.n = 0;
    if (type !== 2) return slot;
    let offset = blockOffset + 1;
    const cellId = (cellX * 8) + cellY;
    for (let i = 0; i < cellId; i++) offset += 1 + (buffer.readUInt8(offset) * 2);
    const layers = buffer.readUInt8(offset);
    offset += 1;
    for (let l = 0; l < layers; l++) {
        const value = buffer.readInt16LE(offset + (l * 2));
        slot.z[l] = ((value & 0xFFF0) << 16) >> 17;
        slot.nswe[l] = value & 0x000F;
    }
    slot.n = layers;
    return slot;
}

function newCellSlot() {
    return { n: 0, closed: false, z: new Int16Array(MAX_CELL_LAYERS), nswe: new Uint8Array(MAX_CELL_LAYERS) };
}

// The layer of a decoded cell nearest a height, the first one on a tie
// (Lisvus MultilayerBlock._getNearestLayer); -1 for a cell with no layer.
function nearestLayer(slot, z) {
    let best = -1;
    let bestDiff = Infinity;
    for (let l = 0; l < slot.n; l++) {
        const diff = Math.abs(slot.z[l] - z);
        if (diff < bestDiff) {
            bestDiff = diff;
            best = l;
        }
    }
    return best;
}

// The floor nearest z of a cell, or z for a cell with no layer.
function readHeight(buffer, blockOffset, cellX, cellY, z) {
    const layer = nearestLayer(decodeCell(buffer, blockOffset, cellX, cellY, heightCell), z);
    return layer < 0 ? z : heightCell.z[layer];
}

function regionFailure(engine, store, key, error) {
    // Files are immutable until restart; do not retry a corrupt region on every query.
    engine.missing[key] = true;
    delete engine.regions[key];
    delete engine[`index_${key}`];
    if (error && error.code !== 'ENOENT') {
        console.error(`GeodataEngine :: Failed to load region ${key}:`, error);
    } else {
        const directory = store?.descriptor.directory || engine.getGeodataDir();
        utils.infoWarn("GeodataEngine", "Geodata file not found: %s", path.join(directory, `${key}.l2j`));
    }
}

const GeodataEngine = {
    regions: {}, // Loaded region buffers, keyed by "XX_YY"
    missing: {}, // Keys of missing regions, to prevent console spam and repeat disk checks

    init() {
        this.navigationRevision = Number(this.navigationRevision || 0) + 1;
        if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info("GeodataEngine :: Initializing...");
        VirtualObstacles.init();
        // Preload active regions on startup
        // L2J geodata file names follow client map regions, e.g. T_22_19.
        const activeRegions = [
            // Talking Island (x≈-84k, y≈244k)
            { x: 17, y: 25 }, // Talking Island Village (core)
            { x: 17, y: 24 }, // Talking Island (south)

            // Gludin (x≈-80k, y≈149k)
            { x: 17, y: 22 }, // Gludin Town (core)
            { x: 17, y: 21 }, // Gludin (south)
            { x: 17, y: 23 }, // Gludin (north)

            // Gludio (x≈-12k, y≈122k)
            { x: 19, y: 21 }, // Gludio Town (core)
            { x: 19, y: 20 }, // Gludio (south)
            { x: 19, y: 22 }, // Gludio (north)

            // Dion (x≈15k, y≈142k)
            { x: 20, y: 22 }, // Dion Town (core)
            { x: 20, y: 21 }, // Dion (south)

            // Dark Elven Village (x≈9k, y≈15k)
            { x: 20, y: 18 }, // Dark Elven Village (core)
            { x: 19, y: 18 }, // Dark Elven (west)
            { x: 20, y: 19 }, // Dark Elven (north)

            // Orc Village area (x≈84k, y≈-112k)
            { x: 22, y: 14 }, // Orc Village area
            { x: 21, y: 14 }, // Orc Village adjacent area

            // Neutral Zone / Elven Forest (x≈-10k, y≈75k)
            { x: 19, y: 20 }, // Neutral Zone area (already loaded for Gludio south)

            // General world areas for pathfinding
            { x: 20, y: 20 }, // Central area
            { x: 19, y: 19 }, // Between cities
        ];
        activeRegions.forEach(reg => {
            this.loadRegion(reg.x, reg.y);
        });
    },

    getGeodataDir() {
        return sharedGeodata?.descriptor.directory
            || path.resolve(process.env.L2NODE_GEODATA_DIR || path.join(__dirname, '../../../data/Geodata'));
    },

    sharedDescriptor() {
        return { ...getSharedGeodata(this.getGeodataDir()).descriptor,
            gardenOfEvaBarriers: GardenOfEvaBarriers.sharedBuffer(), siegeBarriers: SiegeBarriers.sharedBuffer() };
    },

    attachShared(descriptor) {
        if (descriptor?.gardenOfEvaBarriers) GardenOfEvaBarriers.attach(descriptor.gardenOfEvaBarriers);
        if (descriptor?.siegeBarriers) SiegeBarriers.attach(descriptor.siegeBarriers);
        if (sharedGeodata) {
            if (sharedGeodata.descriptor.arena !== descriptor?.arena) {
                throw new Error('Cannot replace the shared geodata arena before restart');
            }
            return;
        }
        sharedGeodata = SharedGeodata.attach(descriptor);
    },

    storageStats() {
        let attachedBytes = 0;
        const attached = new Set(Object.keys(this.regions));
        for (const buffer of Object.values(this.regions)) attachedBytes += buffer.byteLength;
        for (const key of Object.keys(this)) {
            if (!key.startsWith('index_') || !this[key]) continue;
            attached.add(key.slice(6));
            attachedBytes += this[key].byteLength || 0;
        }
        return { ...(sharedGeodata?.stats() || { reservedBytes: 0, loadedBytes: 0, loadedRegions: 0,
            rawRegions: 0, indexOnlyRegions: 0, heightFileReads: 0 }),
            attachedBytes, attachedRegions: attached.size };
    },

    getRegionKey(x, y) {
        return `${getRegionX(x)}_${getRegionY(y)}`;
    },

    loadRegion(regionX, regionY) {
        const key = `${regionX}_${regionY}`;
        if (this.regions[key]) return true;
        if (this.missing[key]) {
            return false;
        }
        const store = getSharedGeodata(this.getGeodataDir());
        try {
            const loaded = store.load(key, (buffer, index) => this.buildOffsetIndex(buffer, index), this[`index_${key}`]);
            if (loaded) {
                this.regions[key] = loaded.buffer;
                this[`index_${key}`] = loaded.index;
                if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) utils.infoSuccess("GeodataEngine", "Loaded region geodata: %s (Size: %s MB)", key, (loaded.buffer.length / (1024 * 1024)).toFixed(2));
                return true;
            }
        } catch (err) {
            regionFailure(this, store, key, err);
            return false;
        }
        regionFailure(this, store, key);
        return false;
    },

    getRegionBuffer(regionX, regionY) {
        const key = `${regionX}_${regionY}`;
        if (this.regions[key]) {
            return this.regions[key];
        }
        // Try to load dynamically
        if (this.loadRegion(regionX, regionY)) {
            return this.regions[key];
        }
        return null;
    },

    hasGeo(x, y) {
        const key = this.getRegionKey(x, y);
        return !!(this.regions[key] || this[`index_${key}`]);
    },

    getHeight(x, y, z) {
        const regionX = getRegionX(x);
        const regionY = getRegionY(y);
        const key = `${regionX}_${regionY}`;
        const localX = getLocalX(x, regionX);
        const localY = getLocalY(y, regionY);
        const blockId = ((localX >> 7) * 256) + (localY >> 7);
        const cellX = (localX >> 4) & 7;
        const cellY = (localY >> 4) & 7;
        const localBuffer = this.regions[key];
        if (!localBuffer && this.missing[key]) return z;
        let buffer = localBuffer;
        let index = this[`index_${key}`];
        let blockOffset = index?.[blockId];
        if (!buffer) {
            // Missing worker bootstrap must fail before the ordinary missing-file fallback.
            const store = getSharedGeodata(this.getGeodataDir());
            let loaded;
            try {
                loaded = store.loadHeightBlock(key, blockId, (data, target) => this.buildOffsetIndex(data, target), index);
            } catch (error) {
                regionFailure(this, store, key, error);
                return z;
            }
            if (!loaded) {
                regionFailure(this, store, key);
                return z;
            }
            ({ buffer, index, blockOffset } = loaded);
            // Attach after the local load, as full-region reads do. A decoder error
            // in one block must not invalidate the region's other blocks.
            this[`index_${key}`] = index;
            if (loaded.raw) this.regions[key] = buffer;
        }
        if (blockOffset === undefined || !buffer.length) return z;
        return readHeight(buffer, blockOffset, cellX, cellY, z);
    },

    checkVirtualObstacles(x, y, regionKey) {
        return VirtualObstacles.checkObstacle(x, y, regionKey);
    },

    getCellData(x, y, z) {
        const regionX = getRegionX(x);
        const regionY = getRegionY(y);
        const regionKey = `${regionX}_${regionY}`;

        if (this.checkVirtualObstacles(x, y, regionKey)) {
            return { z: z, nswe: 0 }; // Fully blocked
        }

        const buffer = this.getRegionBuffer(regionX, regionY);
        if (!buffer) {
            return { z: z, nswe: 15 };
        }

        const offsetIndex = this[`index_${regionKey}`];
        if (!offsetIndex) {
            return { z: z, nswe: 15 };
        }

        const localX = getLocalX(x, regionX);
        const localY = getLocalY(y, regionY);
        const blockOffset = offsetIndex[((localX >> 7) * 256) + (localY >> 7)];
        if (blockOffset === undefined) {
            return { z: z, nswe: 15 };
        }

        const layer = nearestLayer(decodeCell(buffer, blockOffset, (localX >> 4) & 7, (localY >> 4) & 7, heightCell), z);
        return layer < 0 ? { z: z, nswe: 15 } : { z: heightCell.z[layer], nswe: heightCell.nswe[layer] };
    },

    // Line-of-sight, straight walk, and A* pathfinding are evaluated directly
    // by the Rust `l2-geodata-core` engine (`GeodataEngineNative`).
    hasLineOfSight(fromX, fromY, fromZ, toX, toY, toZ) {
        return GeodataEngineNative.hasLineOfSight(this, fromX, fromY, fromZ, toX, toY, toZ);
    },

    // May a body walk straight from one point to another: the straight walk
    // reaches the target's cell and floor (movement goals, route legs, the
    // bots' target choice and hit gate).
    canWalkStraight(fromX, fromY, fromZ, toX, toY, toZ) {
        return this.walkStraight(fromX, fromY, fromZ, toX, toY, toZ, null);
    },

    // How far a straight move from a point toward another goes: the target when
    // the walk reaches it, otherwise the centre of the last cell the walk
    // stood on, or the start point when it could not take one step.
    straightMoveEnd(fromX, fromY, fromZ, toX, toY, toZ) {
        const reached = this.walkStraight(fromX, fromY, fromZ, toX, toY, toZ, walkStop);
        if (reached) return { locX: toX, locY: toY, locZ: walkStop.cz, reached };
        if (walkStop.cx === fromX >> 4 && walkStop.cy === fromY >> 4) {
            return { locX: fromX, locY: fromY, locZ: walkStop.cz, reached };
        }
        return { locX: (walkStop.cx << 4) + 8, locY: (walkStop.cy << 4) + 8, locZ: walkStop.cz, reached };
    },

    walkStraight(fromX, fromY, fromZ, toX, toY, toZ, stop) {
        return GeodataEngineNative.walkStraight(this, fromX, fromY, fromZ, toX, toY, toZ, stop);
    },

    // Runs the whole search in one go via Rust `l2-geodata-core`.
    findPath(startX, startY, startZ, endX, endY, endZ, maxNodes = 2000, options = {}) {
        return GeodataEngineNative.findPath(this, startX, startY, startZ, endX, endY, endZ, maxNodes, options);
    },

    // Chunked resumable A* search yielding between Rust expansion chunks so
    // PathfindingWorker can check cancellation flags and turn budgets promptly.
    findPathSteps(startX, startY, startZ, endX, endY, endZ, maxNodes = 2000, options = {}) {
        return GeodataEngineNative.findPathSteps(this, startX, startY, startZ, endX, endY, endZ, maxNodes, options);
    },

    // Coarse-grained native BFS siege field-post flood-fill (zero per-step FFI hops).
    findNearbyFieldPosts(center, field, step, maxRadius = 448, maxVisited = 16384) {
        return GeodataEngineNative.findNearbyFieldPosts(this, center, field, step, maxRadius, maxVisited);
    },

    buildOffsetIndex(buffer, index = new Int32Array(256 * 256)) {
        let offset = 0;
        let blockCount = 0;
        const totalBlocks = 256 * 256;

        while (offset < buffer.length && blockCount < totalBlocks) {
            index[blockCount] = offset;
            const type = buffer.readUInt8(offset);
            offset += 1;

            if (type === 0) {
                offset += 2;
            } else if (type === 1) {
                offset += 128;
            } else if (type === 2) {
                for (let i = 0; i < 64; i++) {
                    const layers = buffer.readUInt8(offset);
                    offset += 1 + (layers * 2);
                }
            }
            blockCount++;
        }
        return index;
    }
};

module.exports = GeodataEngine;
