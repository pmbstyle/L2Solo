function install(connection) {
    connection.exec(`
        CREATE TABLE IF NOT EXISTS castle_sieges (
            castleId INTEGER PRIMARY KEY,
            state TEXT NOT NULL CHECK(json_valid(state))
        )
    `);
}

function create({ one, all, write, enqueue, performTransaction, withCharacterFlush }) {
    function saveCastleSiege(castleId, state) {
        write(`INSERT INTO castle_sieges (castleId, state) VALUES (?, ?)
            ON CONFLICT(castleId) DO UPDATE SET state = excluded.state`, [castleId, JSON.stringify(state)]);
    }

    return {
        loadCastleSiege(castleId) {
            const row = one('SELECT state FROM castle_sieges WHERE castleId = ?', [castleId]);
            return row ? JSON.parse(row.state) : null;
        },
        saveCastleSiege,
        transferCastleOwnership(castleId, state, formerOwner, circletId) {
            performTransaction(() => {
                saveCastleSiege(castleId, state);
                write(`DELETE FROM items WHERE selfId IN (?, 6841)
                    AND characterId IN (SELECT id FROM characters WHERE clanId = ?)`, [circletId, formerOwner]);
            }, 'castle:ownership');
        },
        renewCastleFunctions(castleId, state, now, update) {
            performTransaction(() => {
                const rows = all('SELECT id, amount, reservedAmount FROM clan_warehouse_items WHERE clanId = ? AND selfId = 57 ORDER BY id', [state.owner]);
                update(amount => {
                    if (!state.owner || rows.reduce((sum, row) => sum + row.amount - row.reservedAmount, 0) < amount) return false;
                    for (const row of rows) {
                        const debit = Math.min(amount, row.amount - row.reservedAmount);
                        if (!debit) continue;
                        row.amount -= debit;
                        amount -= debit;
                        if (row.amount) write('UPDATE clan_warehouse_items SET amount = ?, updatedAt = ? WHERE id = ?', [row.amount, now, row.id]);
                        else write('DELETE FROM clan_warehouse_items WHERE id = ?', [row.id]);
                        if (!amount) break;
                    }
                    return true;
                });
                saveCastleSiege(castleId, state);
            }, 'castle:function-upkeep');
        },
        castleServiceTransaction(castleId, characterId, prepare) {
            const operation = 'castle:service';
            return withCharacterFlush(characterId, () => enqueue(() => {
                const plan = prepare();
                const result = performTransaction(() => {
                    const rows = all('SELECT id, selfId, name, amount, slot, equipped FROM items WHERE characterId = ? ORDER BY id', [characterId]);
                    const original = new Map(rows.map(row => [row.id, row.amount]));
                    const eligible = row => !row.equipped && plan.usable(row);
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
                    if (plan.state) saveCastleSiege(castleId, plan.state);
                    for (const [id, state] of plan.otherCastles) saveCastleSiege(id, state);
                    return { changed, inserted };
                }, operation);
                plan.publish(result);
            }, { operation }));
        },
        placeCastleHeadquarters(castleId, characterId, prepare) {
            const operation = 'siege:headquarters';
            return withCharacterFlush(characterId, () => enqueue(() => {
                const plan = prepare();
                if (typeof plan === 'string') return plan;
                const { itemId, selfId, amount, count, state, publish } = plan;
                const paid = performTransaction(() => {
                    const debit = write(`UPDATE items SET amount = amount - ?
                        WHERE id = ? AND characterId = ? AND selfId = ? AND amount = ? AND equipped = 0`,
                    [count, itemId, characterId, selfId, amount]);
                    if (!debit.affectedRows) return false;
                    saveCastleSiege(castleId, state);
                    return true;
                }, operation);
                if (!paid) return 'The required items changed before the cast completed.';
                // Publish before the queue can admit any later inventory writes.
                publish();
                return null;
            }, { operation }));
        }
    };
}

module.exports = { install, create };
