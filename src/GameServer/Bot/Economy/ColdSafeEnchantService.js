'use strict';

const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
// lazy: ColdSimulationWorker reads scrollPurchase; keep main-only Database/LifeState off top-level load.
const DataCache = invoke('GameServer/DataCache');

const native = require('../../../NativeAddon').createRequiredLoader([
    'botEcoEnchantNormalWeaponScrollIds', 'botEcoEnchantCanAttempt', 'botEcoEnchantHasPotential',
    'botEcoEnchantTargetNeeds', 'botEcoEnchantInventoryScrolls', 'botEcoEnchantScrollPurchase',
    'botEcoEnchantScrollRestock', 'botEcoEnchantWarehouseRequests', 'botEcoEnchantPlan',
    'botEcoEnchantSummary', 'botEcoEnchantConsumedInventory'
]);

const MAX_OPERATIONS = 64;
const ENCHANT_WALLET_WEAPONS = 3;
const templateFor = selfId => ItemTemplateIndex.findLast(DataCache.items, selfId, templateFor) || null;
const toMaxNum = v => (v == null || typeof v === 'boolean' || (typeof v === 'string' && v.trim() === '') ? 0 : Number(v));

function toConfig(options = {}) {
    const cfg = { ...(globalThis.options?.default?.Enchant || {}), ...(options?.config || {}) };
    return { safeMax: cfg.safeMax == null ? 3 : Number(cfg.safeMax), safeMaxFull: cfg.safeMaxFull == null ? 4 : Number(cfg.safeMaxFull),
        maxWeapon: toMaxNum(cfg.maxWeapon), maxArmor: toMaxNum(cfg.maxArmor), maxAccessory: toMaxNum(cfg.maxAccessory) };
}

function toItem(item, key) {
    const rawId = item?.selfId ?? (Number.isSafeInteger(Number(key)) ? key : 0), tpl = templateFor(rawId);
    return { selfId: Number(rawId), amount: Number(item?.amount || 0), enchant: Number(item?.enchant || 0),
        equipped: Boolean(item?.equipped), slot: Number(item?.slot || 0),
        equippedSlots: Array.isArray(item?.equippedSlots) ? item.equippedSlots.map(s => Number(s || 0)) : [],
        equippedCount: Number(item?.equippedCount || 0),
        instances: Array.isArray(item?.instances)
            ? item.instances.map(i => ({ equipped: Boolean(i?.equipped), enchant: Number(i?.enchant || 0), slot: Number(i?.slot || 0) }))
            : undefined,
        kind: String(item?.kind || tpl?.template?.kind || ''), rank: String(item?.rank || tpl?.etc?.rank || 'none') };
}

function toState(state = {}) {
    const s = state || {};
    return { characterId: Number(s.characterId || 0), phase: String(s.phase || ''),
        level: Number(s.level || 0), adena: Number(s.adena || 0),
        inventory: Object.entries(s.inventory || {}).map(([key, item]) => toItem(item, key)) };
}

function toRow(row) {
    const tpl = templateFor(row?.selfId);
    return { id: Number(row?.id || 0), selfId: Number(row?.selfId || 0), amount: Number(row?.amount || 0),
        enchant: Number(row?.enchant || 0), equipped: Number(row?.equipped || 0), slot: Number(row?.slot || 0),
        kind: String(row?.kind || tpl?.template?.kind || ''), rank: String(row?.rank || tpl?.etc?.rank || 'none'),
        basePrice: Number(tpl?.template?.price || 0) };
}

const toOp = op => ({ scrollId: Number(op?.scrollId || 0), scrollSelfId: Number(op?.scrollSelfId || 0),
    targetId: Number(op?.targetId || 0), targetSelfId: Number(op?.targetSelfId || 0),
    expectedEnchant: Number(op?.expectedEnchant || 0), enchantLevel: Number(op?.enchantLevel || 0) });

const toCountMap = entries => Object.fromEntries(entries.map(e => [e.key, e.count]));
const hasPotential = (state = {}) => native().botEcoEnchantHasPotential(toState(state));
const targetNeeds = (state = {}, options = {}) => toCountMap(native().botEcoEnchantTargetNeeds(toState(state), toConfig(options)));
const inventoryScrolls = (state = {}) => toCountMap(native().botEcoEnchantInventoryScrolls(toState(state)));

function scrollPurchase(state = {}, weaponPrice = () => 0) {
    const st = toState(state), cfg = toConfig();
    const needs = toCountMap(native().botEcoEnchantTargetNeeds(st, cfg));
    const held = toCountMap(native().botEcoEnchantInventoryScrolls(st));
    const weaponPrices = [];
    for (const grade of ['C', 'B', 'A']) {
        if (Math.max(0, Number(needs[`${grade}:weapon`] || 0) - Number(held[`${grade}:weapon`] || 0)) <= 0) continue;
        const w = st.inventory.find(i => i.equipped && i.rank.trim().toUpperCase() === grade && i.kind.startsWith('Weapon.'));
        weaponPrices.push({ selfId: w ? w.selfId : 0, price: Number(weaponPrice(w ? w.selfId : NaN) || 0) });
        break;
    }
    return weaponPrices.length ? (native().botEcoEnchantScrollPurchase(st, weaponPrices, cfg) ?? null) : null;
}

function scrollRestock(state = {}, sold = () => false, price = () => 0) {
    const ids = native().botEcoEnchantNormalWeaponScrollIds();
    return native().botEcoEnchantScrollRestock(
        toState(state), ids.filter(id => sold(id)), ids.map(id => ({ selfId: id, price: Number(price(id) || 0) }))
    );
}

function warehouseRequests(state = {}, warehouseItems = [], options = {}) {
    const s = state || {};
    let coldMaterials = [];
    if (s.phase === 'cold') {
        const Decision = require('../Population/ColdEconomyDecision');
        const economy = Decision.economyFor(s);
        coldMaterials = (economy.materials || Decision.capture(economy, s).materials || [])
            .map(([selfId, missing]) => ({ selfId: Number(selfId), missing: Number(missing) }));
    }
    const whRows = (warehouseItems || []).map(r => ({ selfId: Number(r?.selfId || 0), amount: Number(r?.amount || 0) }));
    return native().botEcoEnchantWarehouseRequests(toState(s), whRows, coldMaterials, toConfig(options));
}

const plan = (rows = [], options = {}) => native().botEcoEnchantPlan(
    (rows || []).map(toRow), options?.maxOperations != null ? Number(options.maxOperations) : undefined, toConfig(options)
);
const summary = (operations = []) => native().botEcoEnchantSummary((operations || []).map(toOp));

async function enchantSafe(state, options = {}) {
    if (!state || !native().botEcoEnchantCanAttempt(toState(state))) return { state, enchanted: false, operations: [] };
    const Database = invoke('Database');
    const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
    const rows = await Database.fetchItems(state.characterId, 'cold_safe_enchant');
    const operations = plan(rows, options);
    if (!operations.length) return { state, enchanted: false, operations: [] };

    const persisted = await Database.enchantColdInventoryItems(state.characterId, operations);
    const inventory = { ...(state.inventory || {}) };
    for (const u of native().botEcoEnchantConsumedInventory(toState(state), persisted.operations.map(toOp))) {
        if (u.amount == null) delete inventory[String(u.selfId)];
        else inventory[String(u.selfId)] = { ...inventory[String(u.selfId)], amount: u.amount };
    }
    const refreshed = await LifeState.refreshInventory({ ...state, inventory });
    const timestamp = Number(options.now) || Date.now();
    const nextState = { ...refreshed, updatedAt: timestamp, stats: { ...(refreshed.stats || {}),
        lastSafeEnchant: { at: timestamp, operations: persisted.operations.length, items: summary(persisted.operations) } } };
    const saved = await LifeState.upsertState(nextState, 'cold_safe_enchant');
    return { state: saved || nextState, enchanted: true, operations: persisted.operations, items: nextState.stats.lastSafeEnchant.items };
}

module.exports = {
    MAX_OPERATIONS, ENCHANT_WALLET_WEAPONS, enchantSafe, hasPotential, inventoryScrolls,
    plan, scrollPurchase, scrollRestock, summary, targetNeeds, warehouseRequests
};
