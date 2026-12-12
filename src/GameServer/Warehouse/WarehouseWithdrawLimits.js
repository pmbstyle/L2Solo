'use strict';

const InventoryLimits = require('../Inventory/InventoryLimits');

const MAX_AMOUNT = 0x7fffffff;

const ERRORS = Object.freeze({
    slots: 'warehouse_inventory_full',
    weight: 'warehouse_weight_limit',
    overflow: 'warehouse amount overflow'
});

const SYSTEM_MESSAGES = Object.freeze(Object.assign(Object.create(null), {
    [ERRORS.slots]: 129,
    [ERRORS.weight]: 422
}));

function selfIdOf(item) {
    return Number(typeof item.fetchSelfId === 'function' ? item.fetchSelfId() : item.selfId);
}

function amountOf(item) {
    return Number(typeof item.fetchAmount === 'function' ? item.fetchAmount() : item.amount);
}

function enchantOf(item) {
    const value = typeof item.fetchEnchantLevel === 'function' ? item.fetchEnchantLevel() : item.enchant;
    const number = Number(value || 0);
    return Number.isFinite(number) ? Math.max(0, Math.floor(number)) : 0;
}

function hasPetData(item) {
    return typeof item.fetchPetData === 'function' ? !!item.fetchPetData() : !!item.petData;
}

function stackableOf(item) {
    return typeof item.fetchStackable === 'function' ? item.fetchStackable() === true : item.stackable === true;
}

function massOf(item, massForRow) {
    if (typeof item.fetchMass === 'function') {
        const value = Number(item.fetchMass());
        return Number.isFinite(value) ? Math.max(0, value) : 0;
    }
    if (item.mass !== undefined && item.mass !== null) {
        const value = Number(item.mass);
        return Number.isFinite(value) ? Math.max(0, value) : 0;
    }
    if (typeof massForRow === 'function') {
        const value = Number(massForRow(item));
        return Number.isFinite(value) ? Math.max(0, value) : 0;
    }
    return 0;
}

function stackKey(selfId, enchant) {
    return `${selfId}:${enchant}`;
}

function evaluate({
    items = [],
    slotLimit,
    maxLoad,
    incoming = [],
    countRowsAsSingleSlot = false,
    massForRow = null
} = {}) {
    const checkSlots = typeof slotLimit === 'number' && Number.isFinite(slotLimit);
    const checkWeight = typeof maxLoad === 'number' && Number.isFinite(maxLoad);
    const stacks = new Map();
    let currentSlots = 0;
    let currentLoad = 0;

    for (const item of items) {
        const count = amountOf(item);
        if (!(count > 0)) continue;
        const pet = hasPetData(item);
        if (countRowsAsSingleSlot) {
            currentSlots += 1;
            if (!pet) {
                const key = stackKey(selfIdOf(item), enchantOf(item));
                if (!stacks.has(key)) stacks.set(key, count);
            }
        } else {
            const stackable = stackableOf(item);
            currentSlots += stackable ? 1 : count;
            if (stackable && !pet) {
                const key = stackKey(selfIdOf(item), enchantOf(item));
                if (!stacks.has(key)) stacks.set(key, count);
            }
        }
        if (checkWeight) currentLoad += massOf(item, massForRow) * count;
    }

    let addedSlots = 0;
    let addedLoad = 0;
    let stackOverflow = false;

    for (const entry of incoming) {
        const item = entry?.item || entry;
        const amount = Number(entry?.amount);
        if (!item || !Number.isSafeInteger(amount) || amount <= 0 || amount > MAX_AMOUNT) {
            return { ok: false, reason: 'invalid', code: 'invalid warehouse withdrawal' };
        }
        const stackable = stackableOf(item) && !hasPetData(item);
        if (stackable) {
            const key = stackKey(selfIdOf(item), enchantOf(item));
            if (!stacks.has(key)) {
                addedSlots += 1;
                stacks.set(key, amount);
            } else {
                const total = stacks.get(key) + amount;
                if (!Number.isSafeInteger(total) || total > MAX_AMOUNT) stackOverflow = true;
                stacks.set(key, total);
            }
        } else {
            addedSlots += amount;
        }
        if (checkWeight) addedLoad += massOf(item, massForRow) * amount;
    }

    if (checkSlots && addedSlots > 0 && currentSlots + addedSlots > slotLimit) {
        return { ok: false, reason: 'slots', code: ERRORS.slots, currentSlots, addedSlots, slotLimit };
    }
    if (checkWeight && addedLoad > 0
        && (!Number.isFinite(currentLoad + addedLoad) || currentLoad + addedLoad > maxLoad)) {
        return { ok: false, reason: 'weight', code: ERRORS.weight, currentLoad, addedLoad, maxLoad };
    }
    if (stackOverflow) {
        return { ok: false, reason: 'overflow', code: ERRORS.overflow };
    }
    return { ok: true, currentSlots, addedSlots, currentLoad, addedLoad };
}

function assertActorCapacity(actor, incoming) {
    const result = evaluate({
        items: actor?.backpack?.fetchItems?.() || [],
        slotLimit: InventoryLimits.forActor(actor),
        maxLoad: actor?.fetchMaxLoad?.(),
        incoming
    });
    if (!result.ok) throw new Error(result.code);
    return result;
}

function assertDatabaseCapacity({ bagRows, slotLimit, maxLoad, incoming, massForRow }) {
    const result = evaluate({
        items: bagRows,
        slotLimit,
        maxLoad,
        incoming,
        countRowsAsSingleSlot: true,
        massForRow
    });
    if (!result.ok) throw new Error(result.code);
    return result;
}

function systemMessageFor(error) {
    const key = error?.message;
    return typeof key === 'string' && Object.hasOwn(SYSTEM_MESSAGES, key) ? SYSTEM_MESSAGES[key] : null;
}

module.exports = {
    MAX_AMOUNT,
    ERRORS,
    SYSTEM_MESSAGES,
    evaluate,
    assertActorCapacity,
    assertDatabaseCapacity,
    systemMessageFor
};
