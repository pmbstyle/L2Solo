'use strict';

// Worker-safe thin facade over the Rust `l2-economy-verified` and `l2-sim-clock` crates.
// Zero Database / World / BotManager / Network dependencies.

const NativeAddon = require('../NativeAddon');

const MAX_ADENA = 2_147_483_647;
const MAX_STACK = 2_147_483_647;
const WAREHOUSE_DEPOSIT_FEE_PER_SLOT = 30;
const MAX_ENCHANT_HARD_LIMIT = 32_767;

const REQUIRED_EXPORTS = Object.freeze([
    'ecoTransferAdena',
    'ecoSplitStack',
    'ecoMergeStacks',
    'ecoWarehouseDepositFee',
    'ecoWarehouseDeposit',
    'ecoWarehouseWithdraw',
    'ecoApplyEnchant',
    'ecoSiegeMassTeleporterDelayMs',
    'NativeSimClock',
    'NativeSimRng',
    'NativeTimingWheel'
]);

const loadAddon = NativeAddon.createRequiredLoader(REQUIRED_EXPORTS);

function transferAdena(fromAdena, toAdena, amount) {
    const out = loadAddon().ecoTransferAdena(Number(fromAdena), Number(toAdena), Number(amount));
    if (!out) return null;
    return { fromAdena: out[0], toAdena: out[1] };
}

function splitStack(current, take) {
    const out = loadAddon().ecoSplitStack(Number(current), Number(take));
    if (!out) return null;
    return { remaining: out[0], taken: out[1] };
}

function mergeStacks(dst, src, maxStack = MAX_STACK) {
    const out = loadAddon().ecoMergeStacks(Number(dst), Number(src), Number(maxStack));
    if (!out) return null;
    return { dst: out[0], leftover: out[1] };
}

function warehouseDepositFee(slotCount) {
    const fee = loadAddon().ecoWarehouseDepositFee(Number(slotCount));
    return fee === null || fee === undefined ? null : fee;
}

function warehouseDeposit(state, itemCount, fee = WAREHOUSE_DEPOSIT_FEE_PER_SLOT) {
    if (!state || typeof state !== 'object') return null;
    const out = loadAddon().ecoWarehouseDeposit(
        Number(state.invAdena),
        Number(state.whAdena),
        Number(state.invItem),
        Number(state.whItem),
        Number(itemCount),
        Number(fee)
    );
    if (!out) return null;
    return { invAdena: out[0], whAdena: out[1], invItem: out[2], whItem: out[3] };
}

function warehouseWithdraw(state, itemCount) {
    if (!state || typeof state !== 'object') return null;
    const out = loadAddon().ecoWarehouseWithdraw(
        Number(state.invAdena),
        Number(state.whAdena),
        Number(state.invItem),
        Number(state.whItem),
        Number(itemCount)
    );
    if (!out) return null;
    return { invAdena: out[0], whAdena: out[1], invItem: out[2], whItem: out[3] };
}

function applyEnchant(level, safeLevel, maxLevel = 0, success = false, blessed = false) {
    const out = loadAddon().ecoApplyEnchant(
        Number(level),
        Number(safeLevel),
        maxLevel === null ? 0 : Number(maxLevel),
        success === true,
        blessed === true
    );
    if (!out) return null;
    return { level: out[0], broken: out[1] === 1 };
}

function siegeMassTeleporterDelayMs(allLifeTowersDead) {
    return loadAddon().ecoSiegeMassTeleporterDelayMs(allLifeTowersDead === true);
}

function createSimClock(startMs = 0) {
    const Addon = loadAddon();
    return new Addon.NativeSimClock(Number(startMs));
}

function createSimRng(seedLo = 1, seedHi = 0) {
    const Addon = loadAddon();
    return new Addon.NativeSimRng(seedLo >>> 0, seedHi >>> 0);
}

function createTimingWheel(startMs = 0) {
    const Addon = loadAddon();
    return new Addon.NativeTimingWheel(Number(startMs));
}

module.exports = {
    MAX_ADENA,
    MAX_STACK,
    WAREHOUSE_DEPOSIT_FEE_PER_SLOT,
    MAX_ENCHANT_HARD_LIMIT,
    transferAdena,
    splitStack,
    mergeStacks,
    warehouseDepositFee,
    warehouseDeposit,
    warehouseWithdraw,
    applyEnchant,
    siegeMassTeleporterDelayMs,
    createSimClock,
    createSimRng,
    createTimingWheel
};
