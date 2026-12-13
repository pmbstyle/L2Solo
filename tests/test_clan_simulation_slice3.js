const assert = require('assert');
const fs = require('fs');
const path = require('path');
const { DatabaseSync } = require('node:sqlite');

require('../src/Global');

const rootDir = path.resolve(__dirname, '..');
const DataCache = invoke('GameServer/DataCache');
DataCache.init();
const databasePath = path.join(rootDir, 'tmp', 'test-clan-simulation-slice3.sqlite');
const Database = invoke('Database');
const ClanEconomyService = invoke('GameServer/Clan/ClanEconomyService');

function removeDatabaseFiles() {
    [databasePath, `${databasePath}-wal`, `${databasePath}-shm`].forEach((file) => fs.rmSync(file, { force: true }));
}

function seedDatabase() {
    removeDatabaseFiles();
    const seed = new DatabaseSync(databasePath);
    seed.exec(fs.readFileSync(path.join(rootDir, 'database', 'sql', 'sqlite.sql'), 'utf8'));
    seed.prepare('INSERT INTO accounts(username, password) VALUES (?, ?)').run('bot_pop_slice3', 'test-only');
    const insertCharacter = seed.prepare(`INSERT INTO characters(
        id, username, name, classId, race, level, maxHp, maxMp,
        sex, face, hair, hairColor, locX, locY, locZ
    ) VALUES (?, 'bot_pop_slice3', ?, ?, 0, 20, 500, 250, 0, 0, 0, 0, 83400, 148600, -3400)`);
    const insertState = seed.prepare(`INSERT INTO bot_life_state(
        characterId, accountName, characterName, level, adena, activity, phase,
        inventorySummary, statsJson, updatedAt
    ) VALUES (?, 'bot_pop_slice3', ?, 20, ?, 'hunting', 'cold', ?, ?, ?)`);
    const insertItem = seed.prepare(`INSERT INTO items(selfId, name, amount, enchant, equipped, slot, characterId)
        VALUES (?, ?, ?, 0, 0, 0, ?)`);
    for (let index = 1; index <= 5; index += 1) {
        const id = 4300000 + index;
        const name = `SliceThree${index}`;
        const adena = index === 1 ? 0 : index === 4 ? 10000 : 4000000;
        const inventory = { '57': { selfId: 57, name: 'Adena', amount: adena } };
        insertCharacter.run(id, name, index === 1 ? 4 : index === 2 ? 15 : index === 3 ? 21 : 11);
        insertState.run(id, name, adena, JSON.stringify(inventory), JSON.stringify({
            generatedCold: true,
            generatedIndex: index,
            classId: index === 1 ? 4 : index === 2 ? 15 : index === 3 ? 21 : 11
        }), index);
        if (adena > 0) insertItem.run(57, 'Adena', adena, id);
        if (index === 2) insertItem.run(1864, 'Stem', 10, id);
        if (index === 3) insertItem.run(1864, 'Stem', 5, id);
        if (index === 4) insertItem.run(5339, 'Recipe: Sealed Majestic Leather Armor(100%)', 2, id);
    }
    // Existing successful-upgrade fixture must fund the leader's player-rule SP cost.
    const levelSp = invoke('GameServer/Clan/ClanRules').LEVEL_REQUIREMENTS[1].sp;
    seed.prepare('UPDATE characters SET sp = ?').run(levelSp);
    seed.prepare('UPDATE bot_life_state SET sp = ?').run(levelSp);
    seed.close();
}

async function main() {
    seedDatabase();
    options.default.Database.path = path.relative(rootDir, databasePath);
    Database.init();
    await Database.initClanHalls(); // creates the dues cursor table, as the server start does

    try {
        const created = await Database.createAutonomousClan({
            name: 'SliceThreeClan',
            leaderId: 4300001,
            memberIds: [4300001, 4300002, 4300003, 4300004, 4300005],
            founderQuorum: 5,
            maxBotClans: 40,
            maxBotMemberShare: 1,
            stateJson: { level: 0, goal: null }
        });
        assert.strictEqual(created.ok, true);

        const [simulation] = await Database.execute(['SELECT stateJson FROM clan_simulation_clans WHERE clanId = ?', [created.clanId]]);
        const state = JSON.parse(simulation.stateJson);
        state.level = 1;
        await Database.execute(['UPDATE clans SET level = 1 WHERE id = ?', [created.clanId]]);
        await Database.execute(['UPDATE clan_simulation_clans SET stateJson = ? WHERE clanId = ?', [JSON.stringify(state), created.clanId]]);

        // Level 1 dues: a share of new earnings, paid into the clan warehouse.
        for (const memberId of [4300002, 4300003]) {
            await Database.settleClanDues({ clanId: created.clanId, characterId: memberId, rate: 0.35, timestamp: 1 });
            await Database.execute(['UPDATE items SET amount = amount + 4000000 WHERE characterId = ? AND selfId = 57', [memberId]]);
            assert.strictEqual((await Database.settleClanDues({ clanId: created.clanId, characterId: memberId, rate: 0.35, timestamp: 2 })).amount, 1400000);
        }

        const resolved = await ClanEconomyService.resolveBatch(4, { budgetMs: 1000 });
        assert.strictEqual(resolved.levelUps, 1, 'level 1 must advance after a real treasury contribution');

        const [clan] = await Database.execute(['SELECT level FROM clans WHERE id = ?', [created.clanId]]);
        assert.strictEqual(Number(clan.level), 2);
        const [contributions] = await Database.execute(['SELECT COUNT(*) AS entries, SUM(amount) AS amount FROM clan_contributions WHERE clanId = ? AND targetLevel = 1', [created.clanId]]);
        assert.strictEqual(Number(contributions.amount), 2800000);

        const levelWarehouse = await Database.fetchClanWarehouseItems(created.clanId);
        const adena = levelWarehouse.find((item) => Number(item.selfId) === 57);
        // Level 1 Adena was collected in the clan warehouse; the level-up spent 2.5M of it.
        assert.strictEqual(Number(adena.amount), 300000, 'the level-up spends the collected Adena');
        const [spent] = await Database.execute([`SELECT amount FROM clan_warehouse_ledger
            WHERE clanId = ? AND selfId = 57 AND operation = 'level_up_consume'`, [created.clanId]]);
        assert.strictEqual(Number(spent.amount), 2500000);
        // Level 2 supplies need active native item goals. Keep the preceding
        // goal:null dues/level-up case independent from paid physical delivery.
        const GoalPolicy = invoke('GameServer/Clan/ClanGoalPolicy');
        const Warehouse = invoke('GameServer/Clan/ClanWarehouseService');
        const stemTemplate = DataCache.items.find(item => Number(item.selfId) === 1864);
        const recipeTemplate = DataCache.items.find(item => Number(item.selfId) === 5339);
        const supplyClan = (await ClanEconomyService.clanProjection()).find(row => row.id === created.clanId);
        assert.strictEqual(supplyClan.level, 2);
        supplyClan.state.goal = { ...GoalPolicy.buildGoal(supplyClan, {
            itemId: 1864, itemName: stemTemplate.template.name, required: 15, progress: 0
        }), goalKey: `slice3-supply:${created.clanId}:1864` };
        supplyClan.state.productionGoal = { ...GoalPolicy.buildGoal(supplyClan, {
            itemId: 5339, itemName: recipeTemplate.template.name, required: 1, progress: 0
        }), goalKey: `slice3-supply:${created.clanId}:5339` };
        for (const goal of [supplyClan.state.goal, supplyClan.state.productionGoal]) {
            assert.strictEqual(goal.type, 'item');
            assert(['preparing', 'executing'].includes(goal.status));
        }
        await Database.execute(['UPDATE clan_simulation_clans SET stateJson = ? WHERE clanId = ?',
            [JSON.stringify(supplyClan.state), created.clanId]]);
        const wallet = async id => Number((await Database.fetchItems(id)).find(row => Number(row.selfId) === 57)?.amount || 0);
        const rewards = [[4300002, 500], [4300003, 250], [4300004, 77300]];
        const beforeDelivery = new Map();
        for (const [id] of rewards) beforeDelivery.set(id, await wallet(id));
        const freshClan = (await ClanEconomyService.clanProjection()).find(row => row.id === created.clanId);
        const delivery = await Warehouse.resolveClan(freshClan, { batchSize: 4 });
        assert.strictEqual(delivery.deposited, 3, 'both active goals consume only the three real item rows');
        const warehouse = await Database.fetchClanWarehouseItems(created.clanId);
        const stems = warehouse.find((item) => Number(item.selfId) === 1864);
        const recipe = warehouse.find((item) => Number(item.selfId) === 5339);
        assert.strictEqual(Number(warehouse.find(item => Number(item.selfId) === 57).amount), 221950,
            'the treasury pays 15 native Stem buybacks at 50 plus one recipe buyback at 77300');
        for (const [id, reward] of rewards) {
            const paid = beforeDelivery.get(id) + reward;
            assert.strictEqual(await wallet(id), paid, 'delivery pays each physical owner exactly once');
            const [saved] = await Database.execute(['SELECT adena, inventorySummary FROM bot_life_state WHERE characterId = ?', [id]]);
            assert.strictEqual(Number(saved.adena), paid);
            assert.strictEqual(Number(JSON.parse(saved.inventorySummary)[57].amount), paid,
                'the saved wallet matches the physical delivery payment');
        }
        assert.strictEqual(300000 - 221950, rewards.reduce((total, [, reward]) => total + reward, 0),
            'all treasury spending reaches the original item owners');
        const replayClan = (await ClanEconomyService.clanProjection()).find(row => row.id === created.clanId);
        assert.strictEqual((await Warehouse.resolveClan(replayClan, { batchSize: 4 })).deposited, 0,
            'filled goals cannot take duplicate stock or repeat payment');
        assert.strictEqual(Number((await Database.fetchClanWarehouseItems(created.clanId))
            .find(item => Number(item.selfId) === 57).amount), 221950);
        for (const [id, reward] of rewards) assert.strictEqual(await wallet(id), beforeDelivery.get(id) + reward);
        assert.strictEqual(Number(stems.amount), 15, 'the active goal receives all owned Stem stock atomically');
        assert.strictEqual(Number(recipe.amount), 1, 'the clan warehouse keeps one recipe instance');

        const [leaderAdena] = await Database.execute(['SELECT amount FROM items WHERE characterId = ? AND selfId = 57', [4300001]]);
        assert.strictEqual(leaderAdena, undefined, 'level 1 treasury must not mint Adena in the leader inventory');
        const [remainingRecipe] = await Database.execute(['SELECT amount FROM items WHERE characterId = ? AND selfId = 5339', [4300004]]);
        assert.strictEqual(Number(remainingRecipe.amount), 1, 'duplicate recipe must remain under normal disposition policy');

        const [stateAfter] = await Database.execute(['SELECT statsJson, simulationRevision FROM bot_life_state WHERE characterId = ?', [4300002]]);
        const warehouseState = JSON.parse((await Database.execute(['SELECT stateJson FROM clan_simulation_clans WHERE clanId = ?', [created.clanId]]))[0].stateJson);
        assert(Number(warehouseState.warehouseRevision) > 0, 'warehouse revision must advance with each real transfer');
        assert(Number(stateAfter.simulationRevision) > 0, 'cold character revision must fence inventory mutation');

        const staleReserve = await Database.reserveClanWarehouseItem({
            clanId: created.clanId,
            selfId: 1864,
            amount: 5,
            goalKey: 'slice3-stale',
            expectedWarehouseRevision: 0
        });
        assert.strictEqual(staleReserve.ok, false);
        assert.strictEqual(staleReserve.code, 'ownership_conflict');

        const reserve = await Database.reserveClanWarehouseItem({
            clanId: created.clanId,
            selfId: 1864,
            amount: 5,
            goalKey: 'slice3-readiness',
            beneficiaryId: 4300002,
            expectedWarehouseRevision: Number(warehouseState.warehouseRevision)
        });
        assert.strictEqual(reserve.ok, true);
        const duplicateReserve = await Database.reserveClanWarehouseItem({
            clanId: created.clanId,
            selfId: 1864,
            amount: 5,
            goalKey: 'slice3-readiness'
        });
        assert.strictEqual(duplicateReserve.ok, false);
        assert.strictEqual(duplicateReserve.code, 'warehouse_reservation_exists');
        const released = await Database.releaseClanWarehouseReservation({
            clanId: created.clanId,
            selfId: 1864,
            goalKey: 'slice3-readiness',
            expectedWarehouseRevision: Number(reserve.warehouseRevision)
        });
        assert.strictEqual(released.ok, true);

        const handoff = await Database.transferClanWarehouseToMember({
            clanId: created.clanId,
            characterId: 4300002,
            selfId: 1864,
            amount: 5,
            goalKey: 'slice3-equipment:4300002:1864',
            expectedWarehouseRevision: Number(released.warehouseRevision),
            expectedSimulationRevision: Number(stateAfter.simulationRevision)
        });
        assert.strictEqual(handoff.ok, true);
        assert.strictEqual(handoff.code, 'warehouse_withdraw_applied');
        const [memberStem] = await Database.execute(['SELECT amount FROM items WHERE characterId = ? AND selfId = ?', [4300002, 1864]]);
        assert.strictEqual(Number(memberStem.amount), 5, 'craft materials must move from clan warehouse to the beneficiary inventory');
        const [warehouseStem] = await Database.execute(['SELECT amount FROM clan_warehouse_items WHERE clanId = ? AND selfId = ?', [created.clanId, 1864]]);
        assert.strictEqual(Number(warehouseStem.amount), 10, 'warehouse stock must decrease by the handed-off amount');
        const [withdrawLedger] = await Database.execute(["SELECT COUNT(*) AS count FROM clan_warehouse_ledger WHERE clanId = ? AND operation = 'withdraw' AND resolveKey = ?", [created.clanId, 'slice3-equipment:4300002:1864']]);
        assert.strictEqual(Number(withdrawLedger.count), 1, 'warehouse handoff must be idempotently auditable');
        const duplicateHandoff = await Database.transferClanWarehouseToMember({
            clanId: created.clanId,
            characterId: 4300002,
            selfId: 1864,
            amount: 5,
            goalKey: 'slice3-equipment:4300002:1864'
        });
        assert.strictEqual(duplicateHandoff.code, 'warehouse_withdraw_already_applied');

        console.log('Clan simulation Slice 3 checks passed');
    } finally {
        await Database.close();
    }
}

main().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
