const Limits = require('./GameServer/Warehouse/PersonalWarehouseLimits');
const InventoryLimits = require('./GameServer/Inventory/InventoryLimits');
const WithdrawLimits = require('./GameServer/Warehouse/WarehouseWithdrawLimits');
const EconomyNative = require('./GameServer/EconomyNative');
const MAX_AMOUNT = EconomyNative.MAX_STACK;

function migrate(connection) {
    // Preserve object IDs and individual equipment/pet rows. The new owner is
    // the account, so deleting even its last character cannot delete its stock.
    connection.exec(`
        INSERT INTO account_warehouse_items (id, accountName, selfId, name, amount, enchant, petData)
        SELECT stock.id, account.username, stock.selfId, stock.name, stock.amount, stock.enchant, stock.petData
        FROM warehouse_items stock JOIN characters owner ON owner.id = stock.characterId
        JOIN accounts account ON account.username = owner.username COLLATE NOCASE
        WHERE stock.amount > 0 AND substr(lower(owner.username), 1, 4) <> 'bot_'
            AND NOT EXISTS (SELECT 1 FROM bot_life_state life WHERE life.characterId = owner.id);
        DELETE FROM warehouse_items WHERE characterId IN (
            SELECT owner.id FROM characters owner WHERE substr(lower(owner.username), 1, 4) <> 'bot_'
                AND NOT EXISTS (SELECT 1 FROM bot_life_state life WHERE life.characterId = owner.id)
        );
    `);
}

function create({ one, all, write, inTransaction, withCharacterFlush, itemMass = () => 0 }) {
    function owner(characterId, accountId) {
        const row = one(`SELECT account.username, c.race FROM characters c
            JOIN accounts account ON account.username = c.username COLLATE NOCASE
            WHERE c.id = ? AND c.username = ? COLLATE NOCASE
                AND substr(lower(c.username), 1, 4) <> 'bot_'
                AND NOT EXISTS (SELECT 1 FROM bot_life_state life WHERE life.characterId = c.id)`, [characterId, accountId]);
        if (!row) throw Error('player warehouse owner changed');
        return row;
    }

    function validateLines(lines) {
        const seen = new Set();
        if (!Array.isArray(lines) || lines.length > 100) throw Error('invalid player warehouse transfer');
        for (const item of lines) {
            if (!Number.isSafeInteger(item?.id) || item.id <= 0 || seen.has(item.id)
                || !Number.isSafeInteger(item?.selfId) || item.selfId <= 0
                || !Number.isSafeInteger(item.amount) || item.amount <= 0 || item.amount > MAX_AMOUNT) {
                throw Error('invalid player warehouse transfer');
            }
            seen.add(item.id);
        }
    }

    function sum(amount, added) {
        const merged = EconomyNative.mergeStacks(Number(amount || 0), added, MAX_AMOUNT);
        if (!merged || merged.leftover > 0) throw Error('warehouse amount overflow');
        return merged.dst;
    }

    function computeDepositFee(slotCount, feePerSlot) {
        if (feePerSlot === 0) return 0;
        if (!Number.isSafeInteger(feePerSlot) || feePerSlot < 0) throw Error('invalid warehouse deposit fee');
        if (slotCount <= 0) return 0;
        if (feePerSlot === EconomyNative.WAREHOUSE_DEPOSIT_FEE_PER_SLOT) {
            const fee = EconomyNative.warehouseDepositFee(slotCount);
            if (fee === null) throw Error('warehouse deposit fee overflow');
            return fee;
        }
        const fee = slotCount * feePerSlot;
        if (!Number.isSafeInteger(fee) || fee > EconomyNative.MAX_ADENA) throw Error('warehouse deposit fee overflow');
        return fee;
    }

    function deductAdenaFee(characterId, totalFee) {
        const feeDeductions = [];
        if (totalFee <= 0) return feeDeductions;
        const rows = all(`SELECT id, amount FROM items
            WHERE characterId = ? AND selfId = 57 AND equipped = 0 AND amount > 0 ORDER BY id`, [characterId]);
        let remaining = totalFee;
        for (const row of rows) {
            if (remaining <= 0) break;
            const current = Number(row.amount || 0);
            if (current <= 0) continue;
            const take = Math.min(remaining, current);
            const split = EconomyNative.splitStack(current, take);
            if (!split) throw Error('not enough adena for warehouse deposit fee');
            if (split.remaining > 0) {
                write('UPDATE items SET amount = ? WHERE id = ? AND characterId = ?', [split.remaining, row.id, characterId]);
            } else {
                write('DELETE FROM items WHERE id = ? AND characterId = ?', [row.id, characterId]);
            }
            feeDeductions.push({ id: Number(row.id), inventoryAmount: split.remaining });
            remaining -= split.taken;
        }
        if (remaining > 0) throw Error('not enough adena for warehouse deposit fee');
        return feeDeductions;
    }

    return {
        fetchPlayerWarehouseItems(characterId, accountId) {
            return inTransaction(() => all(`SELECT * FROM account_warehouse_items
                WHERE accountName = ? AND amount > 0 ORDER BY id`, [owner(characterId, accountId).username]), 'warehouse:player-list');
        },
        transferPlayerWarehouseBatch(characterId, accountId, lines, mode, validate, { maxLoad, feePerSlot = 0 } = {}) {
            validateLines(lines);
            if (!['deposit', 'withdraw'].includes(mode)) throw Error('invalid player warehouse mode');
            return withCharacterFlush(characterId, () => inTransaction(() => {
                validate?.();
                const ownerRow = owner(characterId, accountId);
                const account = ownerRow.username;
                const results = [];
                if (mode === 'withdraw') {
                    if (!lines.length) return results;
                    const prepared = lines.map((request) => {
                        const source = one('SELECT * FROM account_warehouse_items WHERE id = ? AND accountName = ?', [request.id, account]);
                        if (!source || Number(source.selfId) !== request.selfId || Number(source.amount) < request.amount) {
                            throw Error('warehouse item changed');
                        }
                        const stackable = request.stackable === true && !source.petData;
                        if (!stackable && request.amount !== 1) throw Error('invalid player warehouse transfer');
                        return {
                            request,
                            source,
                            selfId: Number(source.selfId),
                            enchant: Math.max(0, Number(source.enchant) || 0),
                            amount: request.amount,
                            stackable,
                            petData: source.petData,
                            mass: itemMass(source.selfId, request.mass)
                        };
                    });
                    const skill = one('SELECT level FROM skills WHERE characterId = ? AND selfId = 1372', [characterId]);
                    const slotLimit = InventoryLimits.capacity(ownerRow.race, skill?.level);
                    const bagRows = all(`SELECT id, selfId, amount, enchant, petData
                        FROM items WHERE characterId = ? AND amount > 0 ORDER BY id`, [characterId]);
                    const resolvedMaxLoad = typeof maxLoad === 'function' ? maxLoad() : maxLoad;
                    WithdrawLimits.assertDatabaseCapacity({
                        bagRows,
                        slotLimit,
                        maxLoad: resolvedMaxLoad,
                        incoming: prepared.map((entry) => ({
                            selfId: entry.selfId,
                            enchant: entry.enchant,
                            stackable: entry.stackable,
                            petData: entry.petData,
                            mass: entry.mass,
                            amount: entry.amount
                        })),
                        massForRow: (row) => itemMass(row.selfId)
                    });
                    for (const { request, source, selfId, enchant, stackable } of prepared) {
                        const target = stackable ? one(`SELECT id, amount FROM items
                            WHERE characterId = ? AND selfId = ? AND enchant = ? AND petData IS NULL AND amount > 0 ORDER BY id LIMIT 1`,
                        [characterId, selfId, enchant]) : null;
                        const inventoryAmount = sum(target?.amount, request.amount);
                        const inventoryId = target ? target.id : write(`INSERT INTO items
                            (selfId, name, amount, enchant, petData, equipped, slot, characterId) VALUES (?, ?, ?, ?, ?, 0, 0, ?)`,
                        [selfId, source.name, request.amount, enchant, source.petData, characterId]).insertId;
                        if (target) write('UPDATE items SET amount = ? WHERE id = ? AND characterId = ?', [inventoryAmount, inventoryId, characterId]);
                        const warehouseAmount = Number(source.amount) - request.amount;
                        if (warehouseAmount) write('UPDATE account_warehouse_items SET amount = ? WHERE id = ?', [warehouseAmount, source.id]);
                        else write('DELETE FROM account_warehouse_items WHERE id = ?', [source.id]);
                        results.push({ sourceItemId: request.id, inventoryId: Number(inventoryId), inventoryAmount, warehouseAmount,
                            selfId, enchant, petData: source.petData });
                    }
                    return results;
                }
                const totalFee = computeDepositFee(lines.length, feePerSlot);
                if (totalFee > 0) {
                    const depositedAdena = lines.reduce((acc, entry) => acc + (entry.selfId === 57 ? entry.amount : 0), 0);
                    const ownedAdena = Number(one(`SELECT COALESCE(SUM(amount), 0) AS total FROM items
                        WHERE characterId = ? AND selfId = 57 AND equipped = 0 AND amount > 0`, [characterId])?.total || 0);
                    if (ownedAdena - depositedAdena < totalFee) {
                        throw Error('not enough adena for warehouse deposit fee');
                    }
                }
                for (const item of lines) {
                    const source = one('SELECT * FROM items WHERE id = ? AND characterId = ?', [item.id, characterId]);
                    if (!source || source.equipped || Number(source.selfId) !== item.selfId
                        || Number(source.amount) < item.amount) throw Error('inventory item changed');
                    const target = item.stackable && !source.petData ? one(`SELECT id, amount FROM account_warehouse_items
                        WHERE accountName = ? AND selfId = ? AND enchant = ? AND petData IS NULL ORDER BY id LIMIT 1`,
                    [account, source.selfId, source.enchant]) : null;
                    const slots = Number(one(`SELECT COUNT(*) AS total FROM account_warehouse_items
                        WHERE accountName = ? AND amount > 0`, [account]).total);
                    if (!target && slots >= Limits.playerCapacity()) throw Error('personal warehouse is full');
                    const warehouseAmount = sum(target?.amount, item.amount);
                    const warehouseId = target ? target.id : write(`INSERT INTO account_warehouse_items
                        (accountName, selfId, name, amount, enchant, petData) VALUES (?, ?, ?, ?, ?, ?)`,
                    [account, source.selfId, source.name, item.amount, source.enchant, source.petData]).insertId;
                    if (target) write('UPDATE account_warehouse_items SET amount = ? WHERE id = ?', [warehouseAmount, warehouseId]);
                    const inventoryAmount = Number(source.amount) - item.amount;
                    if (inventoryAmount) write('UPDATE items SET amount = ? WHERE id = ? AND characterId = ?', [inventoryAmount, source.id, characterId]);
                    else write('DELETE FROM items WHERE id = ? AND characterId = ?', [source.id, characterId]);
                    results.push({ sourceItemId: item.id, warehouseId: Number(warehouseId), warehouseAmount, inventoryAmount });
                }
                const feeDeductions = deductAdenaFee(characterId, totalFee);
                Object.defineProperty(results, 'feeDeductions', { value: feeDeductions, enumerable: false });
                return results;
            }, `warehouse:player-${mode}`));
        }
    };
}

module.exports = { migrate, create };
