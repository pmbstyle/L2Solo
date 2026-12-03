const { CASTLES } = require('./Rules');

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
    // One unit past each gate leaf closes the two-unit seam in the C4 data.
    const padding = group === 'wall' ? 0 : 1;
    return { position, tx, ty, nx, ny, minZ, maxZ,
        min: Math.min(...along) - padding, max: Math.max(...along) + padding,
        plane: (Math.min(...across) + Math.max(...across)) / 2 };
}

const slots = new Map(CASTLES.map((castle, index) => {
    const bounds = castle.doors.reduce(([minX,minY,minZ,maxX,maxY,maxZ], { bounds: b }) => [
        Math.min(minX,b[0]-1), Math.min(minY,b[1]-1), Math.min(minZ,b[2]),
        Math.max(maxX,b[3]+1), Math.max(maxY,b[4]+1), Math.max(maxZ,b[5])
    ], [Infinity,Infinity,Infinity,-Infinity,-Infinity,-Infinity]);
    if (castle.doors.length > 32) throw new Error(`Too many ${castle.name} castle barriers`);
    return [castle.id, { index, bounds, doors: castle.doors.map(door => ({ id: door.id, ...footprintFor(door) })) }];
}));
let state = new Int32Array(new SharedArrayBuffer(Int32Array.BYTES_PER_ELEMENT * slots.size));

function blocks(x, y, z, tx, ty, tz, allowDoorTarget = false) {
    const dx = tx - x, dy = ty - y, dz = tz - z;
    for (const { index, bounds: [minX,minY,minZ,maxX,maxY,maxZ], doors } of slots.values()) {
        const mask = Atomics.load(state, index);
        if (!mask || Math.max(x, tx) < minX || Math.min(x, tx) > maxX || Math.max(y, ty) < minY ||
            Math.min(y, ty) > maxY || Math.max(z, tz) < minZ || Math.min(z, tz) > maxZ) continue;
        for (let bit = 0; bit < doors.length; bit++) {
            if (!(mask & (1 << bit))) continue;
            const door = doors[bit];
            const p = door.position;
            if (allowDoorTarget && ((tx === p.locX && ty === p.locY && tz === p.locZ) ||
                (x === p.locX && y === p.locY && z === p.locZ))) continue;
            const delta = dx * door.nx + dy * door.ny;
            if (delta === 0) continue;
            const ratio = (door.plane - (x * door.nx + y * door.ny)) / delta;
            if (ratio < 0 || ratio > 1) continue;
            const height = z + ratio * dz;
            const along = (x + ratio * dx) * door.tx + (y + ratio * dy) * door.ty;
            if (height >= door.minZ && height <= door.maxZ && along >= door.min && along <= door.max) return true;
        }
    }
    return false;
}

function setClosed(castleId, ids) {
    const { index, doors } = slots.get(castleId);
    Atomics.store(state, index, doors.reduce((mask, door, bit) => ids.has(door.id) ? mask | (1 << bit) : mask, 0));
}

function closedMask(castleId) {
    return Atomics.load(state, slots.get(castleId).index);
}

function attach(buffer) {
    if (!(buffer instanceof SharedArrayBuffer) || buffer.byteLength !== state.byteLength) {
        throw new Error('Invalid shared castle barrier state');
    }
    state = new Int32Array(buffer);
}

module.exports = { setClosed, closedMask, blocks, sharedBuffer: () => state.buffer, attach };
