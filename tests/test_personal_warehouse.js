const assert = require('assert');

require('../src/Global');

const Database = invoke('Database');
const DataCache = invoke('GameServer/DataCache');
const Item = invoke('GameServer/Item/Item');
const Warehouse = invoke('GameServer/Warehouse/PersonalWarehouse');
const World = invoke('GameServer/World/World');
const ServerResponse = invoke('GameServer/Network/Response');
const GameOpcodes = invoke('GameServer/Network/Opcodes');
const GameRequest = invoke('GameServer/Network/Request');

DataCache.items = [{
    selfId: 1000, name: 'Warehouse Test Item', kind: 'Other', stackable: true,
    class1: 4, class2: 5, mass: 1, price: 100
}, {
    selfId: 627,
    template: { kind: 'Armor.Shield', name: 'Aspis', class1: 1, class2: 1, mass: 1350, price: 35000 },
    stats: { pDef: 114 },
    etc: { slot: 8, rank: 'd' }
}];

function item(id, amount) {
    return new Item(id, { ...DataCache.items[0], amount, equipped: false, slot: 0 });
}

const questItem = new Item(88, { selfId: 1252, kind: 'Other.Quest', name: 'Iron Heart',
    class1: 4, class2: 3, amount: 1, stackable: true });
const packetItem = item(77, 12);
for (const type of [1, 2]) {
    const filtered = ServerResponse.wareHouseDepositList([questItem, packetItem], 345, type);
    assert.equal(filtered.readInt16LE(7), 1, 'quest items are absent from deposit offers');
    assert.equal(filtered.readInt32LE(11), 77);
}
const depositList = ServerResponse.wareHouseDepositList([packetItem], 345);
const withdrawList = ServerResponse.wareHouseWithdrawalList([packetItem], 345);
assert.strictEqual(depositList[0], 0x41, 'C4 warehouse deposit list must use opcode 0x41');
assert.strictEqual(withdrawList[0], 0x42, 'C4 warehouse withdrawal list must use opcode 0x42');
assert.strictEqual(depositList.readInt16LE(1), 1, 'warehouse list must identify the private warehouse type');
assert.strictEqual(depositList.readInt32LE(3), 345, 'warehouse list must include current Adena');
assert.strictEqual(depositList.readInt32LE(11), 77, 'warehouse deposit rows must retain the inventory object id');
assert.strictEqual(GameOpcodes.table[0x31], GameRequest.warehouseDeposit, 'C4 warehouse deposit request must be wired');
assert.strictEqual(GameOpcodes.table[0x32], GameRequest.warehouseWithdraw, 'C4 warehouse withdrawal request must be wired');

const enchantedShield = new Item(78, {
    selfId: 627, name: 'Aspis', kind: 'Armor.Shield', class1: 1, class2: 1,
    amount: 1, enchant: 7, equipped: false, slot: 8
});
for (const type of [1, 2]) {
    for (const name of ['wareHouseDepositList', 'wareHouseWithdrawalList']) {
        const packet = ServerResponse[name]([enchantedShield, packetItem], 345, type);
        assert.strictEqual(packet.readUInt16LE(1), type, `${name} must preserve warehouse type`);
        assert.strictEqual(packet.readUInt16LE(7), 2, `${name} must preserve item count`);
        // C4 rows start at byte 9, span 32 bytes, and carry enchant at row offset 22.
        assert.strictEqual(packet.readUInt16LE(31), 7, `${name} type ${type} must display +7 gear`);
        assert.strictEqual(packet.readInt32LE(37), 78, `${name} must preserve the trailing object id`);
        assert.strictEqual(packet.readUInt16LE(63), 0, `${name} must keep ordinary items unenchanted`);
    }
}

const original = {
    fetchWarehouseItems: Database.fetchWarehouseItems,
    transferInventoryToWarehouse: Database.transferInventoryToWarehouse,
    transferWarehouseToInventory: Database.transferWarehouseToInventory
};

const persistedWarehouse = [];
const calls = [];
Database.fetchWarehouseItems = () => Promise.resolve(persistedWarehouse.map((row) => ({ ...row })));
Database.transferInventoryToWarehouse = (_characterId, row) => {
    calls.push('warehouse-insert');
    const saved = { ...row, id: 500 + persistedWarehouse.length };
    persistedWarehouse.push(saved);
    calls.push('inventory-delete');
    return Promise.resolve({ warehouseId: saved.id, warehouseAmount: row.amount, inventoryAmount: 0 });
};
Database.transferWarehouseToInventory = (_characterId, row) => {
    calls.push('inventory-insert');
    const source = persistedWarehouse.find((entry) => entry.id === row.id);
    persistedWarehouse.splice(persistedWarehouse.indexOf(source), 1);
    calls.push('warehouse-delete');
    return Promise.resolve({ inventoryId: 42, inventoryAmount: row.amount, warehouseAmount: 0, petData: source.petData });
};

const source = item(10, 7);
assert.strictEqual(source.fetchPetData(), null, 'ordinary items must not synthesize an empty pet payload');
const session = {
    activeNpcTalk: { title: 'Warehouse Keeper', objectId: 7005001, selfId: 7005 },
    actor: {
        fetchId: () => 123,
        fetchLocX: () => 0,
        fetchLocY: () => 0,
        backpack: {
            items: [source],
            fetchItems() { return this.items; }
        }
    }
};

World.npc = { spawns: [] };
World.npc.spawns.push({
    fetchId: () => 7005001,
    fetchSelfId: () => 7005,
    fetchTitle: () => 'Warehouse Keeper',
    fetchLocX: () => 0,
    fetchLocY: () => 0
});

(async () => {
    session.actor.backpack.items.push(questItem);
    await assert.rejects(Warehouse.deposit(session, [
        { objectId: 10, amount: 1 }, { objectId: 88, amount: 1 }
    ]), /invalid warehouse deposit/);
    assert.deepStrictEqual(calls, [], 'mixed quest-item batches must not partially transfer');
    assert.equal(source.fetchAmount(), 7);
    session.actor.backpack.items.pop();
    await Warehouse.deposit(session, [{ objectId: 10, amount: 7 }]);
})().then(async () => {
    assert.deepStrictEqual(calls, ['warehouse-insert', 'inventory-delete'], 'deposit must persist warehouse before removing the inventory item');
    assert.strictEqual(session.actor.backpack.items.length, 0, 'deposit should remove transferred inventory items only after persistence');
    assert.strictEqual(persistedWarehouse[0].amount, 7, 'deposit must persist the warehouse amount immediately');
    assert.strictEqual(persistedWarehouse[0].petData, null, 'ordinary warehouse deposits must not persist empty pet metadata');

    calls.length = 0;
    await Warehouse.withdraw(session, [{ objectId: 500, amount: 7 }]);
    assert.deepStrictEqual(calls, ['inventory-insert', 'warehouse-delete'], 'withdraw must persist destination inventory before deleting warehouse state');
    assert.strictEqual(persistedWarehouse.length, 0, 'withdraw must persist warehouse removal immediately');
    assert.strictEqual(session.actor.backpack.items[0].fetchAmount(), 7, 'withdraw should materialize the stored item in inventory');

    persistedWarehouse.push({ id: 501, selfId: 627, name: 'Aspis', amount: 1, enchant: 0, petData: null });
    const listedAspis = (await Warehouse.list(123)).find((entry) => entry.fetchSelfId() === 627);
    assert.strictEqual(listedAspis.fetchSlot(), 8, 'warehouse gear should use its canonical equipment slot in memory');
    await Warehouse.withdraw(session, [{ objectId: 501, amount: 1 }]);
    const restoredAspis = session.actor.backpack.items.find((entry) => entry.fetchSelfId() === 627);
    assert.strictEqual(restoredAspis.fetchSlot(), 8, 'warehouse withdrawal should materialize a shield in the shield slot');

    DataCache.items.push({ selfId: 1252, kind: 'Other.Quest', name: 'Iron Heart',
        class1: 4, class2: 3, mass: 0, stackable: true });
    persistedWarehouse.push({ id: 502, selfId: 1252, amount: 1 });
    await Warehouse.withdraw(session, [{ objectId: 502, amount: 1 }]);
    assert(session.actor.backpack.items.some(item => item.fetchSelfId() === 1252),
        'quest items already stored by older versions remain withdrawable');

    // TON14/L2Solo#99: block dead, trade, private store, and enchant states in PersonalWarehouse + positive control.
    const stateChecks = [
        () => { session.actor.isDead = () => true; return () => { session.actor.isDead = () => false; }; },
        () => { session.activeTrade = {}; return () => { session.activeTrade = null; }; },
        () => { session.trade = {}; return () => { session.trade = null; }; },
        () => { session.botTrade = {}; return () => { session.botTrade = null; }; },
        () => { session.actor.fetchPrivateStoreType = () => 1; return () => { session.actor.fetchPrivateStoreType = () => 0; }; },
        () => { session.activeEnchantItem = { itemId: 1 }; return () => { session.activeEnchantItem = null; }; }
    ];
    for (const enter of stateChecks) {
        const restore = enter();
        assert.strictEqual(Warehouse.isWarehouseNpc(session), false, 'blocked state must fail isWarehouseNpc');
        await assert.rejects(
            Warehouse.deposit(session, [{ objectId: 42, amount: 1 }]),
            /warehouse NPC/,
            'blocked state must reject personal warehouse deposit'
        );
        restore();
    }
    assert.strictEqual(Warehouse.isWarehouseNpc(session), true,
        'positive control: valid unblocked session near Warehouse Keeper passes isWarehouseNpc');

    session.activeNpcTalk.objectId = 999999;
    await assert.rejects(
        Warehouse.deposit(session, [{ objectId: 42, amount: 1 }]),
        /warehouse NPC/,
        'warehouse requests must remain bound to a warehouse NPC'
    );
}).finally(() => {
    Object.assign(Database, original);
}).catch((error) => {
    Object.assign(Database, original);
    throw error;
});
