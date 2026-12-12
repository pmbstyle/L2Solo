const Limits = require('./GameServer/Warehouse/PersonalWarehouseLimits');
const InventoryLimits = require('./GameServer/Inventory/InventoryLimits');
const WithdrawLimits = require('./GameServer/Warehouse/WarehouseWithdrawLimits');
const MAX_AMOUNT = 0x7fffffff;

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
        const result = Number(amount || 0) + added;
        if (!Number.isSafeInteger(result) || result > MAX_AMOUNT) throw Error('warehouse amount overflow');
        return result;
    }

    return {
        fetchPlayerWarehouseItems(characterId, accountId) {
            return inTransaction(() => all(`SELECT * FROM account_warehouse_items
                WHERE accountName = ? AND amount > 0 ORDER BY id`, [owner(characterId, accountId).username]), 'warehouse:player-list');
        },
        transferPlayerWarehouseBatch(characterId, accountId, lines, mode, validate, { maxLoad } = {}) {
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
                return results;
            }, `warehouse:player-${mode}`));
        }
    };
}

module.exports = { migrate, create };
