'use strict';

const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const InventorySummary = require('./InventorySummary');
const DataCache = invoke('GameServer/DataCache');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botRoundLootKeep',
    'botRoundLootAddPlan',
    'botRoundLootRemoveFrom'
])();

// A far bot's loot in its bag, one rule for the round that picks it up and the step that keeps it.
// Adena is the wallet's, not a stack here: the caller adds it.
const itemTemplate = (selfId) => ItemTemplateIndex.find(DataCache.items, selfId) || null;
const itemName = (selfId, fallback = '') => itemTemplate(selfId)?.template?.name || fallback || `Item ${selfId}`;

function itemStackable(selfId, item = {}) {
    const template = itemTemplate(selfId);
    if (template) return template.etc?.stackable === true;
    if (typeof item.fetchStackable === 'function') return !!item.fetchStackable();
    return item.stackable === true;
}

function keep(bag, loot, limit, maxLoad) {
    if (!loot?.length) return { kept: [], refused: 0 };
    const counts = invoke('GameServer/Bot/Population/SurvivalFloor').stateInventory({ inventory: bag || {} }, DataCache.items);
    const res = addon.botRoundLootKeep(counts.slots, counts.load, Number(limit), Number(maxLoad), loot.map(item => ({
        selfId: Number(item.selfId),
        stackable: itemStackable(item.selfId, item),
        amount: Number(item.amount || 0),
        mass: Math.max(0, Number(itemTemplate(item.selfId)?.template?.mass ?? item.mass ?? 0)),
        initiallyHeld: Number(bag?.[item.selfId]?.amount) > 0
    })));
    return { kept: res.keptIndices.map(i => loot[i]), refused: res.refused };
}

function addTo(bag, items) {
    const inventory = { ...(bag || {}) };
    if (!items?.length) return inventory;
    const seen = new Set();
    const existing = [];
    for (const item of items) {
        const key = String(item.selfId);
        if (Number(item.selfId) === 57 || seen.has(key) || !inventory[key]) continue;
        seen.add(key);
        const prev = inventory[key];
        existing.push({
            key, amount: Number(prev.amount || 0), starterMobLootAmount: Number(prev.starterMobLootAmount || 0),
            kind: String(prev.kind || ''), rank: String(prev.rank || ''), slot: Number(prev.slot || 0), name: String(prev.name || '')
        });
    }
    const updates = addon.botRoundLootAddPlan(existing, items.map((item, origIndex) => {
        const key = String(item.selfId);
        const tpl = itemTemplate(item.selfId);
        return {
            key, selfId: Number(item.selfId), amount: Number(item.amount || 0), sourceMobLevel: Number(item.sourceMobLevel || 0),
            kind: String(item.kind || ''), fallbackKind: String(tpl?.template?.kind || ''),
            rank: String(item.rank || ''), fallbackRank: String(tpl?.etc?.rank || ''),
            stackable: itemStackable(item.selfId, item), slot: Number(tpl?.etc?.slot || 0),
            name: item.name ? String(item.name) : '', fallbackName: itemName(item.selfId), origIndex
        };
    }));
    for (const u of updates) {
        const prev = inventory[u.key] || {};
        const acquired = {
            ...prev, selfId: items[u.itemIndex].selfId, name: u.name, amount: u.amount, kind: u.kind,
            rank: u.rank, stackable: u.stackable, slot: u.slot,
            ...(u.starterMobLootAmount > 0 ? { starterMobLootAmount: u.starterMobLootAmount } : {})
        };
        if (acquired.stackable) delete acquired.instances;
        else acquired.instances = prev.instances || [];
        inventory[u.key] = InventorySummary.completeInstances(acquired);
    }
    return inventory;
}

function removeFrom(bag, items) {
    const inventory = { ...(bag || {}) };
    if (!items?.length) return inventory;
    const seen = new Set();
    const existing = [];
    for (const item of items) {
        const key = String(item.selfId);
        const row = inventory[key];
        if (!row || seen.has(key)) continue;
        seen.add(key);
        existing.push({
            key, amount: Number(row.amount || 0), equippedCount: Number(row.equippedCount ?? (row.equipped ? 1 : 0)),
            instances: Array.isArray(row.instances)
                ? row.instances.map(inst => ({ id: Number(inst.id), equipped: Boolean(inst.equipped), enchant: Number(inst.enchant || 0) }))
                : []
        });
    }
    const updates = addon.botRoundLootRemoveFrom(existing, items.map(item => ({
        key: String(item.selfId), count: Number(item.count) || 0, enchant: Number(item.enchant || 0),
        objectIds: item.objectIds?.length ? item.objectIds.map(Number) : []
    })));
    for (const u of updates) {
        const row = inventory[u.key];
        inventory[u.key] = { ...row, amount: u.amount, ...(u.keptInstanceIndices ? { instances: u.keptInstanceIndices.map(i => row.instances[i]) } : {}) };
    }
    return inventory;
}

module.exports = { addTo, removeFrom, keep, itemTemplate, itemName, itemStackable };
