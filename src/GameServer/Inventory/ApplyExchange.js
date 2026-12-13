'use strict';

// Invoked inside the caller's SQLite transaction, after flushing the character.
module.exports = function applyExchange({ all, write }, characterId, plan) {
    const rows = all('SELECT id, selfId, name, amount, slot, equipped FROM items WHERE characterId = ? ORDER BY id', [characterId]);
    const original = new Map(rows.map(row => [row.id, row.amount]));
    const usableIds = new Set(rows.filter(row => !row.equipped && plan.usable(row)).map(row => row.id));
    const eligible = row => usableIds.has(row.id);
    for (const [selfId, count, objectId] of plan.take) {
        let remaining = count;
        for (const row of rows) {
            if (row.selfId !== selfId || objectId !== undefined && row.id !== objectId || !eligible(row)) continue;
            const take = Math.min(remaining, row.amount);
            row.amount -= take;
            remaining -= take;
            if (!remaining) break;
        }
        if (remaining) throw Error('You do not have the required items.');
    }
    const grants = [];
    const newStacks = new Map();
    for (const { selfId, name, amount, slot, stackable } of plan.give) {
        const stack = stackable && rows.find(row => row.selfId === selfId && eligible(row));
        if (stack) stack.amount += amount;
        else if (stackable && newStacks.has(selfId)) newStacks.get(selfId).amount += amount;
        else {
            const grant = { selfId, name, slot, amount: stackable ? amount : 1, slots: stackable ? 1 : amount };
            grants.push(grant);
            if (stackable) newStacks.set(selfId, grant);
        }
    }
    const addedSlots = grants.reduce((sum, grant) => sum + grant.slots, 0);
    if (addedSlots && rows.filter(row => row.amount > 0).length + addedSlots > plan.capacity)
        throw Error('Your inventory is full.');
    if (plan.overweight) throw Error('Your load is too heavy.');
    const changed = rows.filter(row => original.get(row.id) !== row.amount);
    if (changed.some(row => row.amount > 2147483647) || grants.some(row => row.amount > 2147483647))
        throw Error('This would exceed the item stack limit.');
    for (const row of changed) {
        if (row.amount) write('UPDATE items SET amount = ? WHERE id = ? AND characterId = ?', [row.amount, row.id, characterId]);
        else write('DELETE FROM items WHERE id = ? AND characterId = ?', [row.id, characterId]);
    }
    const inserted = [];
    for (const { slots, ...row } of grants) {
        for (let index = 0; index < slots; index++) {
            const id = Number(write('INSERT INTO items (characterId, selfId, name, amount, slot, equipped) VALUES (?, ?, ?, ?, ?, 0)',
                [characterId, row.selfId, row.name, row.amount, row.slot]).insertId);
            inserted.push({ ...row, id });
        }
    }
    return { changed, inserted };
};
