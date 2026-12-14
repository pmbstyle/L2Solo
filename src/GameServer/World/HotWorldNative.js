'use strict';

// Worker-safe thin facade over the Rust `l2-hot-world-core` AoSoA-16 hot-world simulation
// and Multi-Rate 32 Hz LOD scheduler. Zero Database / World / BotManager / Network / Global deps.

const NativeAddon = require('../../NativeAddon');

const REQUIRED_EXPORTS = Object.freeze([
    'NativeHotWorld',
    'NativeMultiRateClock',
    'hotWorldIsTierDue',
    'hotWorldPeriodFromTargetMs',
    'hotWorldAssignLodTier'
]);

const loadAddon = NativeAddon.createRequiredLoader(REQUIRED_EXPORTS);

const ENTITY_SPEC_STRIDE = 18;
const DEFAULT_CELL_SIZE = 1024;

const BASE_HZ = 32;
const BASE_DT_US = 31_250;
const BASE_DT_SEC = 0.03125;

const TIER_FULL_32HZ = 0;
const TIER_NEAR_16HZ = 1;
const TIER_MID_8HZ = 2;
const TIER_FAR_4HZ = 3;
const TIER_OUTER_2HZ = 4;
const TIER_IDLE_1HZ = 5;

const FLAG_ALIVE = 1 << 0;
const FLAG_MOVING = 1 << 1;
const FLAG_COMBAT = 1 << 2;
const FLAG_SEATED = 1 << 3;
const FLAG_HOSTILE = 1 << 4;
const FLAG_SIEGE_GUARD = 1 << 5;
const FLAG_RAID_BOSS = 1 << 6;
const FLAG_SILENT_MOVING = 1 << 7;
const FLAG_REAL_PLAYER = 1 << 8;
const FLAG_TOWN_GUARD = 1 << 9;
const FLAG_BOT = 1 << 10;
const FLAG_NPC = 1 << 11;
const FLAG_PROMOTED = 1 << 12;

function packEntitySpec(spec, target = null, offset = 0) {
    const out = target || new Float64Array(ENTITY_SPEC_STRIDE);
    out[offset + 0] = Number(spec.entityId ?? 0);
    out[offset + 1] = Number(spec.flags ?? 0);
    out[offset + 2] = Number(spec.hp ?? 0);
    out[offset + 3] = Number(spec.maxHp ?? 0);
    out[offset + 4] = Number(spec.mp ?? 0);
    out[offset + 5] = Number(spec.maxMp ?? 0);
    out[offset + 6] = Number(spec.cp ?? 0);
    out[offset + 7] = Number(spec.maxCp ?? 0);
    out[offset + 8] = Number(spec.hpRegen ?? 0);
    out[offset + 9] = Number(spec.mpRegen ?? 0);
    out[offset + 10] = Number(spec.cpRegen ?? 0);
    out[offset + 11] = Number(spec.x ?? 0);
    out[offset + 12] = Number(spec.y ?? 0);
    out[offset + 13] = Number(spec.z ?? 0);
    out[offset + 14] = Number(spec.moveSpeed ?? 0);
    out[offset + 15] = Number(spec.aggroRadius ?? 0);
    out[offset + 16] = Number(spec.aggroEligibleAtMs ?? 0);
    out[offset + 17] = Number(spec.lodTier ?? 0);
    return out;
}

function packEntitySpecs(specs) {
    const out = new Float64Array(specs.length * ENTITY_SPEC_STRIDE);
    for (let i = 0; i < specs.length; i++) {
        packEntitySpec(specs[i], out, i * ENTITY_SPEC_STRIDE);
    }
    return out;
}

function decodeEntitySnapshot(raw) {
    if (!raw) return null;
    return {
        entityId: raw[0],
        flags: raw[1],
        hp: raw[2],
        maxHp: raw[3],
        mp: raw[4],
        maxMp: raw[5],
        cp: raw[6],
        maxCp: raw[7],
        x: raw[8],
        y: raw[9],
        z: raw[10],
        destX: raw[11],
        destY: raw[12],
        destZ: raw[13],
        moveSpeed: raw[14],
        aggroRadius: raw[15],
        lodTier: raw[16]
    };
}

function decodeAggroPairs(flat) {
    const pairs = [];
    for (let i = 0; i + 1 < flat.length; i += 2) {
        pairs.push({ actorId: flat[i], npcId: flat[i + 1] });
    }
    return pairs;
}

function decodeLodResults(flat) {
    const rows = [];
    for (let i = 0; i + 2 < flat.length; i += 3) {
        rows.push({
            entityId: flat[i],
            tier: flat[i + 1],
            nearestDist: flat[i + 2] < 0 ? Infinity : flat[i + 2]
        });
    }
    return rows;
}

function decodeFlowSteering(flat) {
    const rows = [];
    for (let i = 0; i + 4 < flat.length; i += 5) {
        rows.push({
            entityId: flat[i],
            nextX: flat[i + 1],
            nextY: flat[i + 2],
            nextZ: flat[i + 3],
            distToGoal: flat[i + 4]
        });
    }
    return rows;
}

function createHotWorld(cellSize = DEFAULT_CELL_SIZE) {
    const Addon = loadAddon();
    return new Addon.NativeHotWorld(cellSize);
}

function createMultiRateClock(startMs = 0) {
    const Addon = loadAddon();
    return new Addon.NativeMultiRateClock(startMs);
}

function isTierDue(tick, tier, phase = 0) {
    const Addon = loadAddon();
    return Addon.hotWorldIsTierDue(tick, tier, phase);
}

function periodFromTargetMs(baseHz, targetMs) {
    const Addon = loadAddon();
    return Addon.hotWorldPeriodFromTargetMs(baseHz, targetMs);
}

function assignLodTier(nearestDist, prevTier, inCombat, promoted, fullEnter, fullExit, midRadius, visRadius, keepHotRadius) {
    const Addon = loadAddon();
    return Addon.hotWorldAssignLodTier(
        nearestDist,
        prevTier,
        inCombat,
        promoted,
        fullEnter,
        fullExit,
        midRadius,
        visRadius,
        keepHotRadius
    );
}

module.exports = {
    ENTITY_SPEC_STRIDE,
    DEFAULT_CELL_SIZE,
    BASE_HZ,
    BASE_DT_US,
    BASE_DT_SEC,
    TIER_FULL_32HZ,
    TIER_NEAR_16HZ,
    TIER_MID_8HZ,
    TIER_FAR_4HZ,
    TIER_OUTER_2HZ,
    TIER_IDLE_1HZ,
    FLAG_ALIVE,
    FLAG_MOVING,
    FLAG_COMBAT,
    FLAG_SEATED,
    FLAG_HOSTILE,
    FLAG_SIEGE_GUARD,
    FLAG_RAID_BOSS,
    FLAG_SILENT_MOVING,
    FLAG_REAL_PLAYER,
    FLAG_TOWN_GUARD,
    FLAG_BOT,
    FLAG_NPC,
    FLAG_PROMOTED,
    packEntitySpec,
    packEntitySpecs,
    decodeEntitySnapshot,
    decodeAggroPairs,
    decodeLodResults,
    decodeFlowSteering,
    createHotWorld,
    createMultiRateClock,
    isTierDue,
    periodFromTargetMs,
    assignLodTier
};
