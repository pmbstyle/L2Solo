const assert = require('assert');

require('./helpers/databaseIsolation');
delete process.env.L2NODE_SHARED_CONFIG_FILE;
process.env.L2NODE_CONFIG_FILE = 'config/default.ini';
require('../src/Global');

const DataCache = invoke('GameServer/DataCache');
const Database = invoke('Database');
const World = invoke('GameServer/World/World');
const ItemDisposition = invoke('GameServer/Bot/Economy/ItemDisposition');
const BotWarehouse = invoke('GameServer/Bot/Economy/BotWarehouseService');
const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const MarketOpportunity = invoke('GameServer/Bot/Economy/MarketOpportunity');
const BotMarket = invoke('GameServer/Bot/Economy/BotAfkMarketService');
const TradeService = invoke('GameServer/Bot/TradeService');
const SellJunk = invoke('GameServer/World/Generics/NpcBypasses/SellJunk');
const ServerResponse = invoke('GameServer/Network/Response');

DataCache.init();

const originals = {
    npc: World.npc,
    fetchItems: Database.fetchItems,
    fetchWarehouseItems: Database.fetchWarehouseItems,
    transferInventoryToWarehouse: Database.transferInventoryToWarehouse,
    transferWarehouseToInventory: Database.transferWarehouseToInventory,
    patchWarehouseWithdrawal: Database.patchWarehouseWithdrawal,
    execute: Database.execute,
    refreshInventory: LifeState.refreshInventory,
    upsertState: LifeState.upsertState,
    acceptInventoryProjection: LifeState.acceptInventoryProjection,
    applyNpcLiquidation: LifeState.applyNpcLiquidation,
    findByCharacterId: LifeState.findByCharacterId,
    statesByIds: LifeState.statesByIds,
    bestBuyOffer: MarketOpportunity.bestBuyOffer,
    activeBuyDemandSelfIds: MarketOpportunity.activeBuyDemandSelfIds,
    saleDecision: BotMarket.saleDecision,
    deleteItem: Database.deleteItem,
    updateItemAmount: Database.updateItemAmount,
    itemsList: ServerResponse.itemsList,
    userInfo: ServerResponse.userInfo,
    speak: ServerResponse.speak
};

async function run() {
    // The native warehouse boundary now owns the returned physical projection.
    const projection = (state, item) => {
        const held = state.inventory[item.selfId];
        const inventory = { ...state.inventory, [item.selfId]: { ...held,
            amount: held.amount - item.amount,
            ...(held.instances ? { instances: held.instances.map(instance => Number(instance.id) === Number(item.id)
                ? { ...instance, amount: instance.amount - item.amount } : instance).filter(instance => instance.amount > 0) } : {})
        } };
        return { state: { ...state, inventory, simulation: { ...state.simulation,
            revision: Number(state.simulation?.revision || 0) + 1 } } };
    };
    LifeState.acceptInventoryProjection = row => row.state;
    const material = { selfId: 1870, name: 'Animal Bone', amount: 20, kind: 'Other.Material', rank: 'none' };
    const trash = { selfId: 1, name: 'Short Sword', amount: 1, kind: 'Weapon.Sword', rank: 'none' };
    const usefulGear = { selfId: 2, name: 'Long Sword', amount: 1, kind: 'Weapon.Sword', rank: 'none' };
    assert.strictEqual(ItemDisposition.isWarehouseCandidate(material), true, 'materials must be kept even when cheap');
    assert.strictEqual(ItemDisposition.isWarehouseCandidate(trash), false, 'cheap no-grade gear remains liquidation trash');
    assert.strictEqual(ItemDisposition.isWarehouseCandidate(usefulGear), true, 'valuable no-grade gear must survive an unsuccessful sale');

    const calls = [];
    Database.fetchItems = () => Promise.resolve([
        { id: 31, selfId: 1870, amount: 20, equipped: false },
        { id: 32, selfId: 2, amount: 1, equipped: false },
        { id: 33, selfId: 94, amount: 1, equipped: false },
        { id: 34, selfId: 94, amount: 1, equipped: false }
    ]);
    Database.transferInventoryToWarehouse = (characterId, item, { coldState } = {}) => {
        calls.push({ characterId, ...item });
        return Promise.resolve({ inventoryAmount: 0, warehouseAmount: item.amount,
            ...(coldState ? { coldLifeRow: projection(coldState, item) } : {}) });
    };
    Database.fetchWarehouseItems = () => Promise.resolve([]);
    LifeState.applyNpcLiquidation = (coldState, candidates, options) => Promise.resolve({
        ...coldState,
        inventory: candidates.reduce((inventory, item) => ({
            ...inventory,
            [item.selfId]: {
                ...inventory[item.selfId],
                amount: Math.max(0, Number(inventory[item.selfId]?.amount || 0) - Number(item.count || 0))
            }
        }), { ...(coldState.inventory || {}) }),
        stats: { ...(coldState.stats || {}), lastNpcLiquidation: { source: options.source, sold: candidates } }
    });
    const state = {
        characterId: 55,
        inventory: {
            1870: material,
            1: trash,
            2: usefulGear,
            94: { selfId: 94, name: 'Bec de Corbin', amount: 2, kind: 'Weapon.Pole', rank: 'c' }
        },
        stats: { craftStationId: 1 }
    };
    const result = await BotWarehouse.depositCold(state);
    assert.strictEqual(result.count, 23);
    assert.deepStrictEqual(calls.map((item) => item.selfId).sort((a, b) => a - b), [2, 94, 94, 1870]);
    assert.strictEqual(result.state.inventory['1870'].amount, 0);
    assert.strictEqual(result.state.inventory['2'].amount, 0);
    assert.strictEqual(result.state.inventory['94'].amount, 0, 'duplicate non-stackable gear must be deposited from separate item rows');

    const previousFetch = Database.fetchItems;
    const mixed = {
        ...state, inventory: { 94: {
            selfId: 94, name: 'Bec de Corbin', kind: 'Weapon.Pole', rank: 'c', amount: 3,
            equipped: true, equippedCount: 1, equippedSlots: [7], slot: 7,
            instances: [
                { id: 81, amount: 1, equipped: true, enchant: 0, slot: 7 },
                { id: 82, amount: 1, equipped: false, enchant: 3, slot: 0 },
                { id: 83, amount: 1, equipped: false, enchant: 0, slot: 0 }
            ]
        } }, stats: { craftStationId: 1, equipmentPlan: { status: 'active', strategy: 'craft', materials: [{ selfId: 94, amount: 2 }] } }
    };
    Database.fetchItems = () => Promise.resolve(mixed.inventory[94].instances.map((item) => ({ ...item, selfId: 94 })));
    const mixedCandidates = ItemDisposition.warehouseCandidates(mixed);
    assert.strictEqual(mixedCandidates[0].amount, 1, 'equipped and craft-reserved copies must remain in inventory');
    const mixedStored = await BotWarehouse.depositCold(mixed);
    assert.strictEqual(mixedStored.count, 1);
    assert.strictEqual(calls.at(-1).id, 82, 'only an unequipped physical instance may move');
    assert.strictEqual(mixedStored.state.inventory[94].amount, 2, 'summary must retain both equipped and reserved copies');
    assert.strictEqual(mixedStored.state.inventory[94].equipped, true);
    assert.deepStrictEqual(mixedStored.state.inventory[94].instances.map((item) => item.id), [81, 83]);
    assert.strictEqual(ItemDisposition.warehouseCandidates(mixedStored.state).length, 0, 'remaining reserved gear must not be deposited twice');
    Database.fetchItems = previousFetch;
    assert.strictEqual(result.state.inventory['1'].amount, 1, 'low-level trash must remain available for NPC liquidation');
    assert.strictEqual(result.state.stats.lastWarehouseDeposit.items.length, 3);
    assert.strictEqual(BotWarehouse.retentionAmount({ ...usefulGear, amount: 4 }, 0), 2,
        'warehouse gear retention must preserve at most the two copies needed by dual-sword plans');
    assert.strictEqual(BotWarehouse.retentionAmount({ ...usefulGear, amount: 1 }, 2), 0,
        'warehouse gear retention must reject a third stored copy');
    assert.strictEqual(BotWarehouse.retentionAmount(material, 500), 20,
        'stackable crafting materials must remain outside the gear-copy cap');

    Database.fetchItems = () => Promise.resolve([
        { id: 35, selfId: 94, amount: 1, equipped: false },
        { id: 36, selfId: 94, amount: 1, equipped: false },
        { id: 37, selfId: 94, amount: 1, equipped: false }
    ]);
    Database.fetchWarehouseItems = () => Promise.resolve([
        { id: 70, selfId: 94, amount: 1 }
    ]);
    calls.length = 0;
    const capped = await BotWarehouse.depositCold({
        characterId: 55,
        inventory: {
            94: { selfId: 94, name: 'Bec de Corbin', amount: 3, kind: 'Weapon.Pole', rank: 'c' }
        },
        stats: { craftStationId: 1 }
    });
    assert.strictEqual(capped.count, 1, 'only the remaining warehouse gear allowance may be deposited');
    assert.strictEqual(capped.overflow[0].count, 2, 'surplus gear must be reported for the common market choice');
    assert.strictEqual(capped.state.inventory['94'].amount, 2, 'surplus cold gear stays in the bag until its sale decision');
    assert.strictEqual(capped.state.stats.lastNpcLiquidation, undefined, 'the warehouse cap cannot independently create NPC income');

    const beforeConcurrentFetchItems = Database.fetchItems;
    const beforeConcurrentFetchWarehouseItems = Database.fetchWarehouseItems;
    const beforeConcurrentTransfer = Database.transferInventoryToWarehouse;
    let physicalMaterial = 20;
    let activeDeposits = 0;
    let maxActiveDeposits = 0;
    let transferAttempts = 0;
    Database.fetchItems = () => Promise.resolve(physicalMaterial > 0
        ? [{ id: 38, selfId: 1870, amount: physicalMaterial, equipped: false }]
        : []);
    Database.fetchWarehouseItems = () => Promise.resolve([]);
    Database.transferInventoryToWarehouse = async (_characterId, item, { coldState } = {}) => {
        transferAttempts += 1;
        activeDeposits += 1;
        maxActiveDeposits = Math.max(maxActiveDeposits, activeDeposits);
        await new Promise((resolve) => setImmediate(resolve));
        try {
            if (physicalMaterial < item.amount) throw new Error('inventory item changed');
            physicalMaterial -= item.amount;
            return { inventoryAmount: physicalMaterial, warehouseAmount: item.amount,
                ...(coldState ? { coldLifeRow: projection(coldState, item) } : {}) };
        } finally {
            activeDeposits -= 1;
        }
    };
    const concurrentState = {
        characterId: 57,
        inventory: { 1870: { ...material } },
        stats: { craftStationId: 1 }
    };
    const concurrentDeposits = await Promise.all([
        BotWarehouse.depositCold(concurrentState),
        BotWarehouse.depositCold(concurrentState)
    ]);
    assert.deepStrictEqual(concurrentDeposits.map((entry) => entry.count).sort((a, b) => a - b), [0, 20]);
    assert.strictEqual(transferAttempts, 1,
        'the queued retry must refresh physical inventory instead of transferring the stale row again');
    assert.strictEqual(maxActiveDeposits, 1, 'warehouse deposits for one character must be serialized');
    Database.fetchItems = beforeConcurrentFetchItems;
    Database.fetchWarehouseItems = beforeConcurrentFetchWarehouseItems;
    Database.transferInventoryToWarehouse = beforeConcurrentTransfer;

    const liveItem = (id, item, equipped = false) => ({
        id,
        ...item,
        equipped,
        fetchId() { return this.id; },
        fetchSelfId() { return this.selfId; },
        fetchName() { return this.name; },
        fetchAmount() { return this.amount; },
        fetchKind() { return this.kind; },
        fetchRank() { return this.rank; },
        fetchEquipped() { return this.equipped; },
        fetchStackable() { return this.stackable; }
    });
    const saber = { selfId: 123, name: 'Saber', amount: 1, kind: 'Weapon.Sword', rank: 'd', stackable: false };
    const liveItems = [
        liveItem(41, { ...material, stackable: true }),
        liveItem(42, { ...trash, stackable: false }),
        liveItem(43, saber, true),
        liveItem(44, saber),
        liveItem(45, saber)
    ];
    const liveBackpack = { items: liveItems, fetchItems() { return this.items; } };
    const liveState = {
        stats: { craftStationId: 1,
            equipmentPlan: {
                status: 'ready_to_craft',
                strategy: 'craft',
                combine: { requirements: [{ selfId: 123, amount: 2 }] }
            }
        }
    };
    const liveActor = {
        fetchId: () => 56,
        fetchLocX: () => 100,
        fetchLocY: () => 100,
        backpack: liveBackpack
    };

    const warehouseNpc = {
        fetchId: () => 9001,
        fetchSelfId: () => 7083,
        fetchTitle: () => 'Warehouse Keeper',
        fetchLocX: () => 120,
        fetchLocY: () => 120
    };
    const sellerNpc = {
        fetchId: () => 9002,
        fetchSelfId: () => 7084,
        fetchTitle: () => 'Weapons Trader',
        fetchLocX: () => 120,
        fetchLocY: () => 120
    };
    World.npc = { spawns: [warehouseNpc, sellerNpc] };
    const warehouseTarget = {
        actorId: 9001,
        npcSelfId: 7083,
        serviceRole: 'warehouse'
    };
    assert.strictEqual(BotWarehouse.isAtWarehouseService(liveActor, warehouseTarget), true,
        'a hot actor beside the exact live warehouse keeper may deposit');
    assert.strictEqual(BotWarehouse.isAtWarehouseService(liveActor, {
        actorId: 9002,
        npcSelfId: 7084,
        serviceRole: 'seller'
    }), false, 'an ordinary seller must never authorize a warehouse deposit');
    await assert.rejects(
        BotWarehouse.depositActorAtWarehouse(liveActor, liveState, null, {
            actorId: 9002,
            npcSelfId: 7084,
            serviceRole: 'warehouse'
        }),
        /warehouse NPC is no longer active/,
        'changing only the target role must not turn a seller into a warehouse keeper'
    );
    Database.fetchWarehouseItems = () => Promise.resolve([
        { id: 68, selfId: 123, amount: 1 },
        { id: 69, selfId: 123, amount: 1 }
    ]);
    const preview = TradeService.previewSaleToStore(liveActor, {
        storeType: 3,
        items: [{ selfId: 123, count: 3, price: 1000 }]
    }, { state: liveState });
    assert.strictEqual(preview.itemCount, 1, 'hot private-store sales must expose only swords beyond the active combination reserve');

    const live = await BotWarehouse.depositActor(liveActor, liveState);
    assert.strictEqual(live.count, 20, 'active bots must store materials without adding a third warehouse gear copy');
    assert.deepStrictEqual(liveBackpack.items.map((item) => item.selfId), [1, 123, 123, 123],
        'equipped, reserved, and warehouse-overflow swords must survive until the existing NPC sell step');

    let warehouseRows = [{ id: 71, selfId: 5220, name: 'Metal Hardener', amount: 60 }];
    const withdrawals = [];
    Database.patchWarehouseWithdrawal = async () => null;
    Database.fetchWarehouseItems = () => Promise.resolve(warehouseRows.map((row) => ({ ...row })));
    Database.transferWarehouseToInventory = (characterId, item) => {
        withdrawals.push({ characterId, ...item });
        warehouseRows = warehouseRows.map((row) => Number(row.id) === Number(item.id)
            ? { ...row, amount: row.amount - item.amount }
            : row).filter((row) => row.amount > 0);
        return Promise.resolve({ inventoryAmount: item.amount, warehouseAmount: warehouseRows[0]?.amount || 0 });
    };
    LifeState.refreshInventory = (coldState) => Promise.resolve({
        ...coldState,
        inventory: withdrawals.reduce((inventory, item) => ({
            ...inventory,
            [item.selfId]: { selfId: item.selfId, name: item.name, amount: item.amount, kind: 'Other.Material', stackable: true }
        }), { ...(coldState.inventory || {}) })
    });
    LifeState.upsertState = (coldState) => Promise.resolve(coldState);
    let saleDecisions = 0;
    BotMarket.saleDecision = () => {
        saleDecisions += 1;
        return { listings: [], npc: [], answers: [{ item: { selfId: 5220 }, count: 50, line: { town: 'Giran' } }] };
    };
    MarketOpportunity.activeBuyDemandSelfIds = () => [5220];
    const sparseDemandRows = Array.from({ length: 150 }, (_, index) => ({
        selfId: 6000 + index,
        amount: 1
    })).concat([{ selfId: 5220, amount: 25 }, { selfId: 5220, amount: 25 }]);
    const sparseDemand = BotWarehouse.marketRequests(
        { characterId: 59 },
        sparseDemandRows,
        new Map(),
        { marketDemandSelfIds: [5220] }
    );
    assert.strictEqual(saleDecisions, 1,
        'warehouse planning must make one common E choice per owner, not one per stored row');
    assert(sparseDemand.every((request) => request.selfId === 5220));
    saleDecisions = 0;
    const itemStages = [];
    const craftRelease = await BotWarehouse.releaseCold({
        characterId: 58,
        name: 'CraftOwner',
        phase: 'cold',
        activity: 'hunting',
        currentRegion: 'Giran',
        loc: { locX: 83396, locY: 147904, locZ: -3400 },
        inventory: {},
        timing: { nextResolveAt: 999999 },
        stats: {
            equipmentPlan: {
                status: 'active',
                strategy: 'craft',
                materials: [{ selfId: 5220, amount: 60, owned: 0, missing: 60 }]
            }
        }
    }, { inTown: true, onStage: (stage) => itemStages.push(stage) });
    assert.strictEqual(craftRelease.released, true);
    assert.deepStrictEqual(craftRelease.items.map((item) => [item.reason, item.amount]), [['craft', 60]],
        'an owner recipe must reserve its full stored requirement before market demand is considered');
    assert.strictEqual(craftRelease.state.inventory[5220].amount, 60);
    assert(craftRelease.state.timing.nextResolveAt <= Date.now(), 'released craft materials must make a hunting bot due for replanning');
    assert.deepStrictEqual(itemStages, [
        'item_fetch', 'item_plan', 'item_transfer', 'item_refresh', 'item_enchant'
    ], 'transfer now includes atomic projection/metadata persistence without a later lifecycle overwrite');

    warehouseRows = [{ id: 73, selfId: 5220, name: 'Metal Hardener', amount: 60 }];
    withdrawals.length = 0;
    const pausedOwner = { characterId: 60, phase: 'cold', activity: 'shopping', level: 40,
        currentRegion: 'Giran', loc: { locX: 83396, locY: 147904, locZ: -3400 }, inventory: {}, timing: {},
        stats: { classId: 0, equipmentPlan: { status: 'active', strategy: 'direct_drop', target: { selfId: 129, slot: 7 },
            inputPreparation: { status: 'deferred', strategy: 'none', reason: 'wish_focus', recipeId: 1,
                target: { selfId: 76, slot: 7 }, materials: [{ selfId: 5220, amount: 60 }], heldInputs: { 5220: 60 } } } } };
    const protectedStored = await BotWarehouse.releaseCold(pausedOwner, { inTown: true });
    assert.equal(protectedStored.released, false, 'market demand cannot sell the paused kit from its warehouse');
    assert.equal(warehouseRows[0].amount, 60);

    warehouseRows = [{ id: 72, selfId: 5220, name: 'Metal Hardener', amount: 100 }];
    withdrawals.length = 0;
    const seller = {
        characterId: 59,
        name: 'WarehouseSeller',
        phase: 'cold',
        activity: 'hunting',
        currentRegion: 'Giran',
        loc: { locX: 83396, locY: 147904, locZ: -3400 },
        inventory: {},
        timing: {},
        stats: { marketSellSeen: { items: [1864], buyers: [[0, 0]] } }
    };
    const shopping = { ...seller, activity: 'shopping' };
    const pastLook = await BotWarehouse.releaseCold(shopping, { inTown: true, before: shopping });
    assert.equal(pastLook.released, false, 'what a visit fetches to sell is read once, as it arrives');
    const marketRelease = await BotWarehouse.releaseCold(seller, { inTown: true });
    assert.deepStrictEqual(marketRelease.items.map((item) => [item.reason, item.amount]), [['market', 50]],
        'warehouse release must expose only the currently funded WTB quantity');
    assert.strictEqual(warehouseRows[0].amount, 50, 'unfunded warehouse surplus must remain stored');
    assert.strictEqual(marketRelease.state.stats.marketSellSeen, null,
        'new funded WTB demand must clear a stale no-demand sale cooldown');
    const adena = liveItem(50, { selfId: 57, name: 'Adena', amount: 100, stackable: true });
    adena.setAmount = (amount) => { adena.amount = amount; };
    const junkBackpack = {
        items: [
            liveItem(51, { ...trash, stackable: false, fetchPrice: () => 10 }),
            liveItem(52, saber, true),
            liveItem(53, saber),
            liveItem(54, { selfId: 2509, name: 'Spiritshot: No Grade', amount: 1000, stackable: true, fetchPrice: () => 15 }),
            liveItem(55, { ...material, stackable: true, fetchPrice: () => 20 }),
            adena
        ],
        fetchItems() { return this.items; },
        stackableExists: () => Promise.resolve(adena)
    };
    const originalSellItemsToNpc = Database.sellItemsToNpc;
    Database.deleteItem = () => Promise.resolve();
    Database.updateItemAmount = () => Promise.resolve();
    Database.sellItemsToNpc = async (_charId, lines, validate) => {
        validate();
        const payout = lines.reduce((sum, line) => sum + (line.price * line.amount), 0);
        return {
            sold: lines.map((line) => ({ objectId: line.objectId, amount: line.expectedAmount - line.amount })),
            adena: { id: 50, amount: adena.fetchAmount() + payout }
        };
    };
    ServerResponse.itemsList = ServerResponse.userInfo = ServerResponse.speak = () => Buffer.alloc(0);
    await SellJunk({
        actor: { fetchId: () => 57, backpack: junkBackpack },
        coldLifeState: liveState,
        plan: 'shopping',
        shoppingWarehouseDone: 'unreachable',
        dataSendToMe() {}
    });
    Database.sellItemsToNpc = originalSellItemsToNpc;
    assert.deepStrictEqual(junkBackpack.items.map((item) => item.id), [52, 53, 54, 55, 50],
        'sell-junk must retain reserved gear, combat shots, and protected items after a failed warehouse stop');
    console.log('Bot warehouse checks passed');
}

run().catch((err) => {
    console.error(err);
    process.exitCode = 1;
}).finally(() => {
    World.npc = originals.npc;
    Database.fetchItems = originals.fetchItems;
    Database.fetchWarehouseItems = originals.fetchWarehouseItems;
    Database.transferInventoryToWarehouse = originals.transferInventoryToWarehouse;
    Database.transferWarehouseToInventory = originals.transferWarehouseToInventory;
    Database.patchWarehouseWithdrawal = originals.patchWarehouseWithdrawal;
    Database.execute = originals.execute;
    LifeState.refreshInventory = originals.refreshInventory;
    LifeState.upsertState = originals.upsertState;
    LifeState.acceptInventoryProjection = originals.acceptInventoryProjection;
    LifeState.applyNpcLiquidation = originals.applyNpcLiquidation;
    LifeState.findByCharacterId = originals.findByCharacterId;
    LifeState.statesByIds = originals.statesByIds;
    MarketOpportunity.bestBuyOffer = originals.bestBuyOffer;
    MarketOpportunity.activeBuyDemandSelfIds = originals.activeBuyDemandSelfIds;
    BotMarket.saleDecision = originals.saleDecision;
    Database.deleteItem = originals.deleteItem;
    Database.updateItemAmount = originals.updateItemAmount;
    ServerResponse.itemsList = originals.itemsList;
    ServerResponse.userInfo = originals.userInfo;
    ServerResponse.speak = originals.speak;
});
