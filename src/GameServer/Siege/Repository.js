const { MAX_ADENA, STARTING_TAX, SETTLEMENT_MS } = require('./CastleFinance');
const { isSiegeBotMember } = require('./Rules');
const Social = require('../Clan/ClanSocialPolicy');
const MINUTE = 60000;
const DAY_MINUTES = 24 * 60;
const AUTONOMOUS_LORD = `
    SELECT c.leaderId, leader.username, life.accountName, life.statsJson FROM clans c
    JOIN clan_simulation_clans s ON s.clanId = c.id
    JOIN characters leader ON leader.id = c.leaderId AND leader.clanId = c.id
    LEFT JOIN bot_life_state life ON life.characterId = leader.id
    WHERE s.mode = 'autonomous' AND c.id = ?
`;

function install(connection) {
    connection.exec(`
        CREATE TABLE IF NOT EXISTS castle_sieges (
            castleId INTEGER PRIMARY KEY,
            state TEXT NOT NULL CHECK(json_valid(state))
        )
    `);
}

function installTaxIncome(connection) {
    connection.exec(
        'CREATE TABLE IF NOT EXISTS castle_tax_income (' +
        'minute INTEGER NOT NULL, castleId INTEGER NOT NULL, amount INTEGER NOT NULL, PRIMARY KEY (minute, castleId)' +
        ') WITHOUT ROWID'
    );
}

function migrateAutonomousFinances(connection, generatedBotRow, now) {
    const findLord = connection.prepare(AUTONOMOUS_LORD);
    const save = connection.prepare('UPDATE castle_sieges SET state = ? WHERE castleId = ?');
    for (const row of connection.prepare('SELECT castleId, state FROM castle_sieges').all()) {
        const state = JSON.parse(row.state);
        if (!state?.owner) continue;
        const lord = findLord.get(state.owner);
        if (!lord || !generatedBotRow(lord)) continue;

        const residence = state.residence ??= {};
        if (residence.botFinance?.owner === state.owner) {
            if (residence.tax !== 5) continue;
            residence.tax = STARTING_TAX;
        } else {
            // The siege still owns the transition to the new owner's rate.
            if (state.battle?.captured) continue;
            residence.tax ??= STARTING_TAX;
            residence.botFinance = { owner: state.owner, settleAt: now + SETTLEMENT_MS };
        }
        save.run(JSON.stringify(state), row.castleId);
    }
}

function create({ one, all, write, enqueue, performTransaction, withCharacterFlush, generatedBotRow, saveClanSocialSnapshot }) {
    let pruneTaxAt = 0;

    function loadCastleSiege(castleId) {
        const row = one('SELECT state FROM castle_sieges WHERE castleId = ?', [castleId]);
        return row ? JSON.parse(row.state) : null;
    }

    function saveCastleSiege(castleId, state) {
        write(`INSERT INTO castle_sieges (castleId, state) VALUES (?, ?)
            ON CONFLICT(castleId) DO UPDATE SET state = excluded.state`, [castleId, JSON.stringify(state)]);
    }

    function recordAssault(assault) {
        const rows = all(`SELECT c.id, m.snapshotJson FROM clans c LEFT JOIN clan_social_memory m ON m.clanId = c.id
            WHERE c.id IN (?, ?)`, [assault.attacker, assault.owner]);
        if (rows.length !== 2) return;
        for (const row of rows) {
            const snapshot = row.snapshotJson ? JSON.parse(row.snapshotJson) : Social.empty(row.id);
            saveClanSocialSnapshot(Social.castleAssault(snapshot, assault), assault.at);
        }
    }

    function recordCastleTax(castleId, amount, now) {
        const minute = Math.floor(now / MINUTE);
        write(
            'INSERT INTO castle_tax_income (minute, castleId, amount) VALUES (?, ?, ?) ' +
            'ON CONFLICT (minute, castleId) DO UPDATE SET amount = amount + excluded.amount',
            [minute, castleId, amount]
        );
        if (minute < pruneTaxAt) return;
        write('DELETE FROM castle_tax_income WHERE minute <= ?', [minute - DAY_MINUTES]);
        pruneTaxAt = minute + 60;
    }

    function autonomousLord(clanId) {
        const lord = one(AUTONOMOUS_LORD, [clanId]);
        return lord && generatedBotRow(lord) ? lord : null;
    }

    function garrisonLord(clanId) {
        const members = all(`SELECT c.leaderId, member.id, COALESCE(NULLIF(life.accountName, ''), member.username) AS accountName,
            json_extract(life.statsJson, '$.generatedCold') AS generatedCold
            FROM clans c JOIN clan_simulation_clans s ON s.clanId = c.id
            JOIN characters member ON member.clanId = c.id LEFT JOIN bot_life_state life ON life.characterId = member.id
            WHERE c.id = ? AND s.mode = 'autonomous'`, [clanId]);
        return members.every(member => isSiegeBotMember(member.accountName, member.generatedCold))
            && members.find(member => member.id === member.leaderId);
    }

    function transferSurplus(castleId, clanId, leaderId, treasury, reserve, now) {
        if (treasury <= reserve) return 0;
        const adena = one('SELECT id, amount FROM clan_warehouse_items WHERE clanId = ? AND selfId = 57 AND enchant = 0', [clanId]);
        const transferred = Math.min(treasury - reserve, MAX_ADENA - (adena?.amount ?? 0));
        if (transferred <= 0) return 0;

        if (adena) {
            write('UPDATE clan_warehouse_items SET amount = amount + ?, updatedAt = ? WHERE id = ?', [
                transferred, now, adena.id
            ]);
        } else {
            write('INSERT INTO clan_warehouse_items (clanId, selfId, name, kind, amount, enchant, createdAt, updatedAt) ' +
                "VALUES (?, 57, 'Adena', 'Other.Currency', ?, 0, ?, ?)", [clanId, transferred, now, now]);
        }
        recordWarehouseChange(castleId, clanId, leaderId, transferred, 'castle_tax', now);
        return transferred;
    }

    function recordWarehouseChange(castleId, clanId, leaderId, amount, operation, now) {
        const latest = one(
            'SELECT MAX(warehouseRevision) AS revision FROM clan_warehouse_ledger WHERE clanId = ?', [clanId]
        );
        const simulation = one(
            "SELECT json_extract(stateJson, '$.warehouseRevision') AS revision FROM clan_simulation_clans WHERE clanId = ?", [clanId]
        );
        const revision = Math.max(Number(latest?.revision) || 0, Number(simulation?.revision) || 0) + 1;
        write(
            "UPDATE clan_simulation_clans SET stateJson = json_set(stateJson, '$.warehouseRevision', ?, '$.updatedAt', ?), " +
            'updatedAt = ? WHERE clanId = ?', [revision, now, now, clanId]
        );
        write(
            'INSERT INTO clan_warehouse_ledger (clanId, characterId, selfId, amount, operation, resolveKey, warehouseRevision, createdAt) ' +
            'VALUES (?, ?, 57, ?, ?, ?, ?, ?)',
            [clanId, leaderId, amount, operation, 'castle:' + castleId + ':' + revision, revision, now]
        );
    }

    function spendCastleFunds(state, amount, useTreasury, now) {
        const treasuryShare = useTreasury ? Math.min(amount, state.residence?.treasury || 0) : 0;
        const fromWarehouse = amount - treasuryShare;
        let remaining = fromWarehouse;
        const rows = remaining ? all('SELECT id, amount, reservedAmount FROM clan_warehouse_items WHERE clanId = ? AND selfId = 57 ORDER BY id', [state.owner]) : [];
        if (!state.owner || rows.reduce((sum, row) => sum + row.amount - row.reservedAmount, 0) < remaining) return null;
        if (treasuryShare) state.residence.treasury -= treasuryShare;
        for (const row of rows) {
            const debit = Math.min(remaining, row.amount - row.reservedAmount);
            if (!debit) continue;
            if (debit === row.amount) write('DELETE FROM clan_warehouse_items WHERE id = ?', [row.id]);
            else write('UPDATE clan_warehouse_items SET amount = amount - ?, updatedAt = ? WHERE id = ?', [debit, now, row.id]);
            remaining -= debit;
            if (!remaining) break;
        }
        return fromWarehouse;
    }

    return {
        loadCastleSiege,
        saveCastleSiege,
        castleSiegeDiplomacy(clanId) {
            const row = one('SELECT snapshotJson FROM clan_social_memory WHERE clanId = ?', [clanId]);
            const wars = all('SELECT toClanId AS enemy FROM clan_war_declarations WHERE fromClanId = ? AND active = 1 ' +
                'UNION SELECT fromClanId AS enemy FROM clan_war_declarations WHERE toClanId = ? AND active = 1', [clanId, clanId]);
            return { relations: row ? JSON.parse(row.snapshotJson).relations : [], enemies: new Set(wars.map(war => war.enemy)) };
        },
        saveCastleAssault(castleId, state, assault) {
            performTransaction(() => {
                recordAssault(assault);
                saveCastleSiege(castleId, state);
            }, 'castle:assault');
        },
        saveSiegeOrders(updates) {
            performTransaction(() => {
                for (const [id, state] of updates) saveCastleSiege(id, state);
            }, 'siege:orders');
        },
        recordCastleTax,
        hireCastleGarrison(castleId, startsAt, fee, now) {
            let warehouseChanged = false;
            const result = performTransaction(() => {
                const state = loadCastleSiege(castleId);
                if (state?.startsAt !== startsAt || !state.battle || state.battle.captured || !state.owner) return null;
                // Older saves used zero for a rejected contract, including bot clans the old lord check missed.
                const legacyDenial = state.battle.garrisonFee === 0;
                if (state.battle.garrisonFee !== undefined && !legacyDenial) return state;
                const lord = garrisonLord(state.owner);
                const canHire = lord && (!legacyDenial || !autonomousLord(state.owner));
                const debit = canHire ? spendCastleFunds(state, fee, true, now) : null;
                state.battle.garrisonFee = debit === null ? null : fee;
                if (debit) {
                    recordWarehouseChange(castleId, state.owner, lord.leaderId, debit, 'castle_garrison', now);
                    warehouseChanged = true;
                }
                saveCastleSiege(castleId, state);
                return state;
            }, 'castle:garrison');
            if (warehouseChanged) require('../Clan/ClanReviewEvents').changed(result.owner, 'warehouse');
            return result;
        },
        castleTaxIncome24h(now) {
            const minute = Math.floor(now / MINUTE);
            return all(
                'SELECT castleId, SUM(amount) AS amount FROM castle_tax_income WHERE minute > ? AND minute <= ? GROUP BY castleId',
                [minute - DAY_MINUTES, minute]
            );
        },
        settleCastleFinances(castleId, owner, now, { startingTax, reserve, period }) {
            const state = loadCastleSiege(castleId);
            if (state?.owner !== owner || state.battle) return null;
            const { residence } = state;
            const finance = residence?.botFinance;
            if (finance?.owner === owner && now < finance.settleAt) return null;
            const lord = autonomousLord(owner);
            if (!lord && !finance) return null;

            return performTransaction(() => {
                const next = { ...state, residence: { ...residence } };
                let transferred = 0;
                if (!lord) {
                    delete next.residence.botFinance;
                } else {
                    if (finance?.owner === owner) {
                        const treasury = residence.treasury || 0;
                        transferred = transferSurplus(castleId, owner, lord.leaderId, treasury, reserve, now);
                        if (transferred) next.residence.treasury = treasury - transferred;
                    } else {
                        next.residence.tax = startingTax;
                    }
                    next.residence.botFinance = { owner, settleAt: now + period };
                }
                saveCastleSiege(castleId, next);
                return { state: next, transferred };
            }, 'castle:finance-settlement');
        },
        transferCastleOwnership(castleId, state, formerOwner, circletId, assault) {
            performTransaction(() => {
                if (assault) recordAssault(assault);
                saveCastleSiege(castleId, state);
                write(`DELETE FROM items WHERE selfId IN (?, 6841)
                    AND characterId IN (SELECT id FROM characters WHERE clanId = ?)`, [circletId, formerOwner]);
            }, 'castle:ownership');
        },
        renewCastleFunctions(castleId, state, now, update) {
            performTransaction(() => {
                const useTreasury = state.owner && autonomousLord(state.owner);
                update(amount => spendCastleFunds(state, amount, useTreasury, now) !== null);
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
                    for (const [id, amount] of plan.taxIncome) recordCastleTax(id, amount, plan.taxAt);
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

module.exports = { install, installTaxIncome, migrateAutonomousFinances, create };
