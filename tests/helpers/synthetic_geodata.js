'use strict';

// Compile synthetic geodata cell maps into real L2J `.l2j` region buffers and
// `Int32Array(65536)` offset indices loaded into `GeodataEngine` (plus optional
// `VirtualObstacles` circles for `closed: true` cells) so unit tests exercise
// the real Rust `NativeGeodataWorld` engine end-to-end.

const GeodataEngineNative = require('../../src/GameServer/Geodata/GeodataEngineNative');
const VirtualObstacles = require('../../src/GameServer/Geodata/VirtualObstacles/index');

const REGION_OFFSET_X = 20;
const REGION_OFFSET_Y = 18;
const CELLS_PER_REGION = 2048;

function regionOfCell(cx, cy) {
    const rx = ((cx << 4) >> 15) + REGION_OFFSET_X;
    const ry = ((cy << 4) >> 15) + REGION_OFFSET_Y;
    const lcx = cx - ((rx - REGION_OFFSET_X) * CELLS_PER_REGION);
    const lcy = cy - ((ry - REGION_OFFSET_Y) * CELLS_PER_REGION);
    return { rx, ry, key: `${rx}_${ry}`, lcx, lcy };
}

function encodeLayerWord(z, nswe) {
    // Matches `GeodataEngine.decodeCell` (`z = ((raw & 0xFFF0) << 16) >> 17`)
    // and `l2-geodata-verified::decode_cell_z/nswe`.
    const q = Math.round(Number(z) / 8);
    return (((q << 4) & 0xFFF0) | (Number(nswe) & 0x0F)) & 0xFFFF;
}

function buildRegion(rx, ry, blockCoords, cellAt, defaultZ, defaultNswe) {
    const chunks = [];
    // Offset 0: shared default block (flat if defaultNswe === 15, else complex)
    let defaultOffset = 0;
    if (defaultNswe === 15) {
        const flat = Buffer.alloc(3);
        flat.writeUInt8(0, 0);
        flat.writeInt16LE(defaultZ, 1);
        chunks.push(flat);
    } else {
        const complex = Buffer.alloc(1 + 64 * 2);
        complex.writeUInt8(1, 0);
        const word = encodeLayerWord(defaultZ, defaultNswe);
        for (let i = 0; i < 64; i++) complex.writeUInt16LE(word, 1 + i * 2);
        chunks.push(complex);
    }
    let byteOffset = chunks[0].length;
    const index = new Int32Array(256 * 256);
    index.fill(defaultOffset);

    const originCx = (rx - REGION_OFFSET_X) * CELLS_PER_REGION;
    const originCy = (ry - REGION_OFFSET_Y) * CELLS_PER_REGION;
    const closedCircles = [];

    for (const blockId of blockCoords) {
        const bx = Math.floor(blockId / 256);
        const by = blockId % 256;
        const cellLayers = new Array(64);
        let blockBytes = 1;
        for (let x = 0; x < 8; x++) {
            for (let y = 0; y < 8; y++) {
                const cx = originCx + bx * 8 + x;
                const cy = originCy + by * 8 + y;
                const raw = cellAt(cx, cy);
                const layers = Array.isArray(raw)
                    ? raw
                    : (Array.isArray(raw?.layers) ? raw.layers : [{ z: raw?.z ?? defaultZ, nswe: raw?.nswe ?? defaultNswe }]);
                if (raw?.closed) {
                    closedCircles.push({ type: 'circle', x: (cx << 4) + 8, y: (cy << 4) + 8, r: 7 });
                }
                cellLayers[x * 8 + y] = layers;
                blockBytes += 1 + layers.length * 2;
            }
        }
        const buf = Buffer.alloc(blockBytes);
        buf.writeUInt8(2, 0);
        let pos = 1;
        for (let i = 0; i < 64; i++) {
            const layers = cellLayers[i];
            buf.writeUInt8(layers.length, pos++);
            for (let l = 0; l < layers.length; l++) {
                buf.writeUInt16LE(encodeLayerWord(layers[l].z, layers[l].nswe), pos);
                pos += 2;
            }
        }
        index[blockId] = byteOffset;
        chunks.push(buf);
        byteOffset += blockBytes;
    }

    return { buffer: Buffer.concat(chunks), index, closedCircles };
}

/**
 * Installs a synthetic geodata map over cell bounds `[minCx..maxCx, minCy..maxCy]`
 * into `Geo` (backing real Rust `NativeGeodataWorld` queries) and returns a
 * `restore()` function that restores prior regions, indices, and obstacles.
 */
function installSyntheticMap(Geo, cellAt, {
    minCx = -16,
    maxCx = 32,
    minCy = -16,
    maxCy = 32,
    defaultZ = 0,
    defaultNswe = 15
} = {}) {
    const regionBlocks = new Map();
    for (let cx = minCx; cx <= maxCx; cx++) {
        for (let cy = minCy; cy <= maxCy; cy++) {
            const info = regionOfCell(cx, cy);
            let rec = regionBlocks.get(info.key);
            if (!rec) {
                rec = { rx: info.rx, ry: info.ry, blocks: new Set() };
                regionBlocks.set(info.key, rec);
            }
            const blockId = ((info.lcx >> 3) * 256) + (info.lcy >> 3);
            rec.blocks.add(blockId);
        }
    }

    const savedRegions = Geo.regions;
    const savedMissing = Geo.missing;
    const savedObstacles = VirtualObstacles.obstaclesByRegion;
    const savedIndices = new Map();

    const nextRegions = { ...savedRegions };
    const nextMissing = { ...savedMissing };
    const nextObstacles = { ...savedObstacles };

    for (const [key, rec] of regionBlocks.entries()) {
        const indexProp = `index_${key}`;
        savedIndices.set(indexProp, Geo[indexProp]);
        const built = buildRegion(rec.rx, rec.ry, cellAt ? rec.blocks : new Set(), cellAt, defaultZ, defaultNswe);
        nextRegions[key] = built.buffer;
        delete nextMissing[key];
        Geo[indexProp] = built.index;
        if (built.closedCircles.length) {
            nextObstacles[key] = [{ name: 'synthetic', region: key, buildings: built.closedCircles, walls: [] }];
        } else {
            delete nextObstacles[key];
        }
    }

    Geo.regions = nextRegions;
    Geo.missing = nextMissing;
    VirtualObstacles.obstaclesByRegion = nextObstacles;
    GeodataEngineNative.reset();

    return function restore() {
        Geo.regions = savedRegions;
        Geo.missing = savedMissing;
        for (const [prop, prev] of savedIndices.entries()) {
            if (prev === undefined) delete Geo[prop];
            else Geo[prop] = prev;
        }
        VirtualObstacles.obstaclesByRegion = savedObstacles;
        GeodataEngineNative.reset();
    };
}

module.exports = { installSyntheticMap };
