'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
require('./helpers/databaseIsolation');
const fixture = require('./helpers/isolatedSocialDatabase')('active-craft-warehouse');
require('../src/Global'); fixture.assertConfigured(options.default);
const Data = invoke('GameServer/DataCache'), Database = invoke('Database');
const Life = invoke('GameServer/Bot/Population/BotLifeState');
const Recipes = invoke('GameServer/Items/C4RecipeItems');
const Shops = invoke('GameServer/Bot/Economy/CraftShopService');
const Market = invoke('GameServer/Bot/Economy/BotAfkMarketService');
const Warehouse = invoke('GameServer/Bot/Economy/BotWarehouseService');
const Index = invoke('GameServer/Bot/Economy/PersonalWarehouseIndex');
const Craft = invoke('GameServer/Bot/Economy/ColdCraftingService');
const Profit = require('../src/GameServer/Bot/Economy/CraftProfitPolicy');
const root = { recipeId: 99001, productId: 300, productCount: 1, successRate: 100, recipeItemId: 4191,
    materials: [{ selfId: 4191, amount: 1 }, { selfId: 4113, amount: 2 },
        { selfId: 1890, amount: 3 }, { selfId: 1459, amount: 4 }] };
const component = { recipeId: 99002, productId: 1890, productCount: 1, successRate: 100, recipeItemId: 4120,
    materials: [{ selfId: 1864, amount: 2 }, { selfId: 1869, amount: 3 }] };
const original = { byId: Recipes.resolveByRecipeId, byProduct: Recipes.resolveByProductId,
    stations: Shops.publishedStationRecipes, sale: Market.saleDecision };
Recipes.resolveByRecipeId = id => Number(id) === root.recipeId ? root : Number(id) === component.recipeId ? component : original.byId(id);
Recipes.resolveByProductId = id => Number(id) === component.productId ? component : original.byProduct(id);
Shops.publishedStationRecipes = () => ({ stationByRecipeId: new Map([[root.recipeId, { id: 'root' }], [component.recipeId, { id: 'component' }]]) });
Market.saleDecision = () => ({ listings: [{ selfId: 1864, count: 20 }, { selfId: 1459, count: 4 }], npc: [], answers: [] });
const economy = { network: { queue: [] } };
async function run() {
    try {
        Data.init(); await Database.init(); await Life.init();
        await Database.createAccount('bot_warehouse_stage', 'fixture');
        const id = Number((await Database.createCharacter('bot_warehouse_stage', { name: 'WarehouseStage', race: 0,
            classId: 0, maxHp: 1000, maxMp: 1000, sex: 0, face: 0, hair: 0, hairColor: 0,
            locX: 83396, locY: 147904, locZ: -3400 })).insertId);
        const add = async (selfId, amount) => {
            const item = Data.items.find(row => row.selfId === selfId);
            await Database.setItem(id, { selfId, name: item.template.name, amount, stackable: item.etc.stackable });
        };
        for (const [selfId, amount] of [[57, 100000], [4113, 2], [1864, 2], [1869, 2], [1459, 4]]) await add(selfId, amount);
        let state = await Life.upsertState({ characterId: id, accountName: 'bot_warehouse_stage', name: 'WarehouseStage',
            level: 55, phase: 'cold', activity: 'hunting', currentRegion: 'Giran', adena: 100000,
            loc: { locX: 83396, locY: 147904, locZ: -3400 }, vitals: { hp: 1000, maxHp: 1000, mp: 1000, maxMp: 1000 },
            inventory: Life.inventorySummaryFromItems(await Database.fetchItems(id)), timing: {},
            stats: { classId: 0, equipmentPlan: { status: 'active', strategy: 'craft', target: { selfId: 300, slot: 14 },
                recipeId: root.recipeId, materials: root.materials, componentRecipes: { 1890: component.recipeId },
                craftProviders: { [root.recipeId]: { publicStation: true }, [component.recipeId]: { publicStation: true } } } } }, 'warehouse_stage_fixture');
        let projected = [];
        Index.useRowSource(owner => Number(owner) === id ? Index.prepareRow([id, 1, projected]) : undefined, () => true);
        const refreshWarehouse = async () => {
            projected = (await Database.fetchWarehouseItems(id)).filter(row => row.amount > 0)
                .map(row => [Number(row.selfId), Number(row.amount), Number(row.enchant || 0)]);
        };
        const deposited = await Warehouse.depositCold(state); state = deposited.state;
        assert.equal(deposited.count, 8, 'the active kit deposits raw materials and its crystals');
        await refreshWarehouse();
        assert.equal((await Database.fetchWarehouseItems(id)).reduce((n, row) => n + row.amount, 0), 8);
        assert.equal((await Database.execute(['SELECT json_extract(statsJson,\'$.craftWarehouseDepositKind\') kind FROM bot_life_state WHERE characterId=?', [id]]))[0].kind, 'active');
        const waiting = await Warehouse.releaseCold(state, { inTown: true, economy });
        assert.equal(waiting.released, false, 'an incomplete stage remains stored despite market demand');
        await add(1864, 4); await add(1869, 7);
        state = await Life.syncExternalInventory(id, 'warehouse_stage_new_loot');
        const released = await Warehouse.releaseCold(state, { inTown: true, economy }); state = released.state;
        assert.deepEqual(released.items.map(row => [row.selfId, row.amount, row.reason]), [[1864, 2, 'craft'], [1869, 2, 'craft']]);
        await refreshWarehouse();
        let physical = await Database.fetchItems(id);
        const input = Profit.materials(physical, component, 3);
        assert(input, 'the physical bag contains the whole component stage');
        const crafted = await Database.craftInventoryItems(id, { materials: input,
            product: { selfId: 1890, name: 'Cokes', amount: 3, stackable: true }, mp: 1000, coldState: state });
        state = Life.acceptInventoryProjection(crafted.coldLifeRow);
        const storedComponent = await Warehouse.depositCold(state); state = storedComponent.state;
        assert.equal(storedComponent.items.find(row => row.selfId === 1890)?.amount, 3,
            'the crafted intermediate is physically deposited');
        await refreshWarehouse();
        const finalRelease = await Warehouse.releaseCold(state, { inTown: true, economy }); state = finalRelease.state;
        assert(finalRelease.items.some(row => row.selfId === 1890 && row.amount === 3 && row.reason === 'craft'));
        physical = await Database.fetchItems(id);
        assert(Craft.hasMaterials({ ...state, inventory: Life.inventorySummaryFromItems(physical) }, root),
            'physical final materials are ready, with no station scroll');

        // A visible bot uses its real backpack and the same stage rule at the
        // actual warehouse boundary; a release must not be deposited back.
        await Database.createAccount('bot_warehouse_hot', 'fixture');
        const hotId = Number((await Database.createCharacter('bot_warehouse_hot', { name: 'WarehouseHot', race: 0,
            classId: 0, maxHp: 1000, maxMp: 1000, sex: 0, face: 0, hair: 0, hairColor: 0,
            locX: 83396, locY: 147904, locZ: -3400 })).insertId);
        const addHot = async (selfId, amount) => {
            const item = Data.items.find(row => row.selfId === selfId);
            await Database.setItem(hotId, { selfId, name: item.template.name, amount, stackable: item.etc.stackable });
        };
        for (const [selfId, amount] of [[57, 100000], [4113, 2], [1864, 2], [1869, 2]]) await addHot(selfId, amount);
        const hotState = await Life.upsertState({ ...state, characterId: hotId, accountName: 'bot_warehouse_hot',
            name: 'WarehouseHot', phase: 'hot', activity: 'shopping', inventory: Life.inventorySummaryFromItems(await Database.fetchItems(hotId)),
            stats: { classId: 0, equipmentPlan: state.stats.equipmentPlan } }, 'warehouse_hot_fixture');
        const wrap = row => ({ ...row, setAmount(amount) { this.amount = amount; }, fetchId() { return this.id; },
            fetchSelfId() { return this.selfId; }, fetchAmount() { return this.amount; }, fetchEquipped() { return !!this.equipped; } });
        const backpack = { items: (await Database.fetchItems(hotId)).map(wrap), fetchItems() { return this.items; },
            fetchItemRaw(itemId) { return this.items.find(item => Number(item.id) === Number(itemId)); },
            insertItem(itemId, selfId, details) { this.items.push(wrap({ id: itemId, selfId, ...details })); } };
        const actor = { backpack, fetchId: () => hotId, fetchLevel: () => 55, fetchClassId: () => 0,
            fetchLocX: () => 83396, fetchLocY: () => 147904, fetchLocZ: () => -3400, isDead: () => false };
        let hotRows = [];
        Index.useRowSource(owner => Number(owner) === hotId ? Index.prepareRow([hotId, 1, hotRows]) : undefined, () => true);
        const hotDeposit = await Warehouse.depositActor(actor, hotState);
        assert.equal(hotDeposit.count, 4, 'the visible bot stores its active raw materials');
        hotRows = (await Database.fetchWarehouseItems(hotId)).map(row => [Number(row.selfId), Number(row.amount), Number(row.enchant || 0)]);
        await addHot(1864, 4); await addHot(1869, 7);
        backpack.items = (await Database.fetchItems(hotId)).map(wrap);
        const World = invoke('GameServer/World/World'), Listing = invoke('GameServer/Bot/Economy/MarketListingPolicy');
        const ColdDecision = invoke('GameServer/Bot/Population/ColdEconomyDecision');
        const oldNpc = World.npc, oldSale = Listing.npcSaleForActor, oldEconomy = ColdDecision.economyFor;
        const npc = { fetchId: () => 991, fetchSelfId: () => 992, fetchTitle: () => 'Warehouse Keeper',
            fetchLocX: () => 83396, fetchLocY: () => 147904, fetchLocZ: () => -3400 };
        World.npc = { spawns: [npc] }; Listing.npcSaleForActor = () => new Map(); ColdDecision.economyFor = () => economy;
        try {
            const visit = await Warehouse.depositActorAtWarehouse(actor, hotState,
                { actor, coldLifeState: hotState, shoppingNpcSale: new Map() },
                { actorId: 991, npcSelfId: 992, serviceRole: 'warehouse' });
            assert.deepEqual(visit.released.map(row => [row.selfId, row.amount, row.reason]), [[1864, 2, 'craft'], [1869, 2, 'craft']]);
            assert.equal(visit.count, 0, 'the hot warehouse visit does not deposit the released stage again');

            const shotId = 1463, swordId = 129;
            await Database.setItem(hotId, { selfId: swordId, amount: 1, equipped: true, slot: 7 });
            await addHot(shotId, 50000);
            backpack.items = (await Database.fetchItems(hotId)).map(wrap);
            backpack.fetchEquippedWeapon = () => backpack.items.find(entry => entry.selfId === swordId);
            backpack.fetchTotalLoad = () => backpack.items.reduce((sum, entry) => sum
                + entry.amount * Data.items.find(item => item.selfId === entry.selfId).template.mass, 0);
            actor.fetchMaxLoad = () => 120000;
            const Packet = invoke('GameServer/Bot/Economy/StatsPacket');
            const personal = { ...hotState, stats: { classId: 0, earning: { shotsPerHour: 1000, potionsPerHour: 0 },
                kitRates: Packet.kitRates({ shotId, potionId: 1060, shotsPay: true, shotsCanRestock: true, bagHours: 1 }) } };
            const session = { actor, coldLifeState: personal, shoppingNpcSale: new Map() };
            const target = { actorId: 991, npcSelfId: 992, serviceRole: 'warehouse' };
            const unloaded = await Warehouse.depositActorAtWarehouse(actor, personal, session, target);
            assert(unloaded.items.some(item => item.selfId === shotId), 'the hot bot banks its heavy personal shots');
            const shots = backpack.items.find(entry => entry.selfId === shotId);
            const kept = shots.amount;
            assert(kept > 1 && backpack.fetchTotalLoad() < actor.fetchMaxLoad() / 2);
            shots.setAmount(1);
            await Database.updateItemAmount(hotId, shots.id, 1);
            hotRows = (await Database.fetchWarehouseItems(hotId)).map(row => [Number(row.selfId), Number(row.amount), Number(row.enchant || 0)]);
            assert(Warehouse.hasActorShotWithdrawal(actor, personal));
            const refilled = await Warehouse.depositActorAtWarehouse(actor, personal, session, target);
            assert.deepEqual(refilled.released, [{ selfId: shotId, amount: kept - 1, reason: 'shots' }]);
            assert.equal(shots.amount, kept, 'the hot bot refills from the matching physical stack');
        } finally { World.npc = oldNpc; Listing.npcSaleForActor = oldSale; ColdDecision.economyFor = oldEconomy; }

        // A build that ran while resting or shopping cannot start a warehouse
        // craft return there because beginCraftReturn requires hunting; once
        // the bot resumes hunting on a non-build step (buildTaken: false),
        // PopulationService must still start the craft_warehouse trip while
        // preserving BotWarehouseService's unchanged-visit deduplication.
        const Population = invoke('GameServer/Bot/Population/PopulationService');
        const fieldLoc = { locX: 50000, locY: 140000, locZ: -3400 };
        const huntingPlan = { status: 'active', strategy: 'craft', target: { selfId: 300, slot: 14 },
            recipeId: root.recipeId, materials: root.materials, componentRecipes: { 1890: component.recipeId },
            craftProviders: { [root.recipeId]: { publicStation: true }, [component.recipeId]: { publicStation: true } } };
        const restingFixture = await Life.upsertState({ ...state, activity: 'resting', loc: fieldLoc,
            currentRegion: 'Giran Territory',
            inventory: { 4113: state.inventory[4113], 1864: { ...state.inventory[1864], amount: 2 },
                1869: { ...state.inventory[1869], amount: 2 } },
            stats: { classId: 0, equipmentPlan: huntingPlan } }, 'warehouse_resting_return_fixture');
        projected = [[1864, 4, 0], [1869, 7, 0]];
        Index.useRowSource(owner => Number(owner) === id ? Index.prepareRow([id, 2, projected]) : undefined, () => true);
        const restingStep = await Population.applyColdResolve(
            restingFixture, restingFixture, { buildTaken: true }, { events: [], debug: {} }, huntingPlan, [], []);
        assert.equal(restingStep.state.stats.travel, undefined, 'resting build step does not start craft_warehouse return');
        const baseHunting = await Life.upsertState({ ...restingFixture, activity: 'hunting' }, 'warehouse_hunting_return_fixture');
        const ordinaryHunting = await Population.applyColdResolve(
            baseHunting, baseHunting, { buildTaken: false }, { events: [], debug: {} }, huntingPlan, [], []);
        assert.equal(ordinaryHunting.state.stats.travel?.reason, 'craft_warehouse',
            'subsequent ordinary hunting step starts craft_warehouse return even when buildTaken is false');
        const recordedVisit = ordinaryHunting.state.stats.craftWarehouseVisit;
        assert(recordedVisit, 'craft_warehouse return records its visit dedup stamp');
        const unchangedRetry = await Life.upsertState({ ...baseHunting,
            stats: { ...baseHunting.stats, craftWarehouseVisit: recordedVisit } }, 'warehouse_hunting_dedup_fixture');
        const deduped = await Population.applyColdResolve(
            unchangedRetry, unchangedRetry, { buildTaken: false }, { events: [], debug: {} }, huntingPlan, [], []);
        assert.equal(deduped.state.stats.travel, undefined,
            'non-decided hunting step deduplicates unchanged failed craftWarehouseVisit');
        const decidedRetry = await Population.applyColdResolve(
            unchangedRetry, unchangedRetry, { buildTaken: true }, { events: [], debug: {} }, huntingPlan, [], []);
        assert.equal(decidedRetry.state.stats.travel?.reason, 'craft_warehouse',
            'a waking build step (buildTaken: true) still retries craft_warehouse on the same stock');

        // Consumables (SoE 736 debited by ColdTrip.toTown, shots 3949, potions 1061) and
        // unrelated mob drops must NOT invalidate craftWarehouseVisit dedup, while acquiring
        // a relevant plan material MUST invalidate dedup and trigger a return.
        const withConsumables = { ...baseHunting,
            inventory: { ...baseHunting.inventory,
                736: { selfId: 736, amount: 10 },
                3949: { selfId: 3949, amount: 1000 },
                1061: { selfId: 1061, amount: 20 } } };
        const soeTrip = Warehouse.beginCraftReturn(withConsumables, Date.now(), { decided: false });
        assert.equal(soeTrip?.stats.travel?.reason, 'craft_warehouse', 'trip starts with SoE and shots in bag');
        const soeVisit = soeTrip.stats.craftWarehouseVisit;
        const afterSoeAndShots = { ...withConsumables,
            inventory: { ...withConsumables.inventory,
                736: { selfId: 736, amount: 9 },
                3949: { selfId: 3949, amount: 995 },
                1061: { selfId: 1061, amount: 19 },
                1870: { selfId: 1870, amount: 5 } },
            stats: { ...withConsumables.stats, craftWarehouseVisit: soeVisit } };
        assert.equal(Warehouse.beginCraftReturn(afterSoeAndShots, Date.now(), { decided: false }), null,
            'SoE debit, shot/potion use, and unrelated mob drops must not break craftWarehouseVisit dedup');
        // Positive control: acquiring an additional relevant craft material (1864) changes identity and re-triggers.
        const withNewMaterial = { ...afterSoeAndShots,
            inventory: { ...afterSoeAndShots.inventory,
                1864: { ...afterSoeAndShots.inventory[1864], amount: 3 } } };
        assert.equal(Warehouse.beginCraftReturn(withNewMaterial, Date.now(), { decided: false })?.stats.travel?.reason,
            'craft_warehouse', 'positive control: acquiring a relevant plan material invalidates dedup and re-triggers return');

        // Concurrency race guard: if the bot joins a party or accepts a trade meeting while
        // applyColdResolve awaits LifeEvents.recordMany, beginCraftReturn must abort without
        // overwriting the newer cached state.
        const LifeEvents = invoke('GameServer/Bot/Population/BotLifeEvents');
        const originalRecordMany = LifeEvents.recordMany;
        try {
            const raceBase = await Life.upsertState({ ...baseHunting, stats: { classId: 0, equipmentPlan: huntingPlan } }, 'warehouse_race_party');
            LifeEvents.recordMany = async (...args) => {
                await originalRecordMany.apply(LifeEvents, args);
                await Life.upsertState({ ...Life.cachedState(id), partyId: 'bgp_race', party: { partyId: 'bgp_race' } }, 'concurrent_party_join');
            };
            const partyRace = await Population.applyColdResolve(
                raceBase, raceBase, { buildTaken: false }, { events: [], debug: {} }, huntingPlan, [], []);
            assert.equal(partyRace.state.stats.travel, undefined, 'concurrent party join aborts craft_warehouse_return');
            assert.equal(Life.cachedState(id).party?.partyId, 'bgp_race', 'concurrent partyId is not overwritten');

            const meetingBase = await Life.upsertState({ ...baseHunting, partyId: null, party: null,
                stats: { classId: 0, equipmentPlan: huntingPlan } }, 'warehouse_race_meeting');
            LifeEvents.recordMany = async (...args) => {
                await originalRecordMany.apply(LifeEvents, args);
                const live = Life.cachedState(id);
                await Life.upsertState({ ...live, stats: { ...live.stats, tradeMeeting: { meetingId: 'tm_race' } } }, 'concurrent_trade_meeting');
            };
            const meetingRace = await Population.applyColdResolve(
                meetingBase, meetingBase, { buildTaken: false }, { events: [], debug: {} }, huntingPlan, [], []);
            assert.equal(meetingRace.state.stats.travel, undefined, 'concurrent tradeMeeting aborts craft_warehouse_return');
            assert.equal(Life.cachedState(id).stats.tradeMeeting?.meetingId, 'tm_race', 'concurrent tradeMeeting is not overwritten');
        } finally {
            LifeEvents.recordMany = originalRecordMany;
        }

        console.log('Active warehouse SQLite: deposit, protected waiting, component craft, intermediate storage and final release passed');
    } finally {
        Index.useRowSource(); Recipes.resolveByRecipeId = original.byId; Recipes.resolveByProductId = original.byProduct;
        Shops.publishedStationRecipes = original.stations; Market.saleDecision = original.sale;
        await Database.close(); fs.rmSync(fixture.directory, { recursive: true, force: true });
    }
}
run().catch(error => { console.error(error); process.exitCode = 1; });
