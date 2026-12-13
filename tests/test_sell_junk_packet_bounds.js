const assert = require('assert');

require('../src/Global');

const SellJunk = invoke('GameServer/World/Generics/NpcBypasses/SellJunk');
const Database = invoke('Database');
const ServerResponse = invoke('GameServer/Network/Response');
const World = invoke('GameServer/World/World');
const NpcObjectIndex = require('../src/GameServer/World/NpcObjectIndex');
const InventoryLimits = require('../src/GameServer/Inventory/InventoryLimits');

function item(id, selfId, amount, price, name) {
    return {
        fetchId: () => id,
        fetchSelfId: () => selfId,
        fetchAmount: () => amount,
        fetchPrice: () => price,
        fetchName: () => name,
        fetchEquipped: () => false,
        fetchClass1: () => 4,
        fetchClass2: () => 5,
        fetchSlot: () => 0
    };
}

const oversizedJunk = item(1001, 1539, 1, 223228256522, 'Corrupt-value Junk');
const normalJunk = item(1005, 1539, 1, 200, 'Normal Junk');
const questItem = { ...item(1003, 1160, 13, 0, 'Dark Bezoar'), fetchKind: () => 'Other.Quest', fetchClass2: () => 3 };
const questClassItem = { ...item(1004, 7573, 1, 0, 'Roselyn\'s Note'), fetchClass2: () => 3 };
const adenaAmount = { value: 100 };
const adena = {
    ...item(1002, 57, 100, 1, 'Adena'),
    fetchAmount: () => adenaAmount.value,
    setAmount: (value) => { adenaAmount.value = value; }
};
const merchant = {
    fetchId: () => 7001001,
    fetchSelfId: () => 7001,
    fetchLocX: () => 1000,
    fetchLocY: () => 2000,
    fetchLocZ: () => -3000,
    isDead: () => false
};
const packets = [];
const backpack = {
    items: [oversizedJunk, adena, questItem, questClassItem],
    fetchItems() { return this.items; }
};
const session = {
    accountId: 'headless-account-bounds',
    activeNpcTalk: { objectId: 7001001, selfId: 7001 },
    actor: {
        fetchId: () => 42,
        fetchName: () => 'headless-char-bounds',
        fetchLocX: () => 1050,
        fetchLocY: () => 2000,
        fetchLocZ: () => -3000,
        isDead: () => false,
        fetchPrivateStoreType: () => 0,
        backpack
    },
    dataSendToMe(packet) { packets.push(packet); }
};

const originalSellItems = Database.sellItemsToNpc;
const originalUserInfo = ServerResponse.userInfo;
const originalSpeak = ServerResponse.speak;
const originalWorldNpc = World.npc;
const soldCalls = [];

Database.sellItemsToNpc = async (_characterId, lines, validate) => {
    validate();
    soldCalls.push(lines);
    const payout = lines.reduce((sum, line) => sum + (line.price * line.amount), 0);
    return {
        sold: lines.map((line) => ({ objectId: line.objectId, amount: line.expectedAmount - line.amount })),
        adena: { id: 1002, amount: adenaAmount.value + payout }
    };
};
ServerResponse.userInfo = () => Buffer.from([0x04]);
ServerResponse.speak = () => Buffer.from([0x0a]);
World.npc = { spawns: [merchant], grid: {} };
NpcObjectIndex.reset(World);
NpcObjectIndex.add(World, merchant);

(async () => {
    try {
        // Negative guard: oversized payout exceeding C4 signed Int32 (0x7fffffff) is rejected cleanly.
        await SellJunk(session, ['sell-junk']);
        assert.strictEqual(soldCalls.length, 0, 'sell-junk must reject payouts that overflow signed Int32');
        assert.strictEqual(adenaAmount.value, 100, 'rejected oversized sell-junk must preserve existing Adena');
        assert(backpack.items.includes(oversizedJunk), 'rejected oversized sell-junk must retain the item');
        assert(packets.some((packet) => packet[0] === 0x25), 'rejected oversized sell-junk must send ActionFailed');

        // Display packet safety: ServerResponse.itemsList still clamps oversized display stacks safely.
        const oversizedDisplay = ServerResponse.itemsList([{ ...adena, fetchAmount: () => 111614128261 }]);
        assert.strictEqual(oversizedDisplay[0], 0x1b);
        assert.strictEqual(oversizedDisplay.readUInt32LE(15), 0xffffffff,
            'ItemsList must not crash while displaying an oversized Adena stack');

        // Positive control on the same fixture: valid within-Int32 junk sells while quest items stay untouched.
        packets.length = 0;
        backpack.items = [normalJunk, adena, questItem, questClassItem];
        await SellJunk(session, ['sell-junk']);
        assert.strictEqual(soldCalls.length, 1, 'positive control: valid junk sale must commit transactionally');
        assert.deepStrictEqual(soldCalls[0].map((line) => line.objectId), [1005],
            'bulk sale must not sell quest items');
        assert.strictEqual(adenaAmount.value, 200, 'positive control: valid junk sale credits Adena');
        assert(backpack.items.includes(questItem) && backpack.items.includes(questClassItem),
            'bulk sale must retain all quest items');
        assert.strictEqual(packets[0][0], 0x1b, 'sell-junk should refresh ItemsList after the sale');

        // Over-capped bag (> InventoryLimits.MAX_CAPACITY) slices cleanly to MAX_CAPACITY per transaction.
        packets.length = 0;
        soldCalls.length = 0;
        const overCapItems = Array.from({ length: InventoryLimits.MAX_CAPACITY + 2 }, (_, idx) =>
            item(2000 + idx, 1539, 1, 20, `Junk ${idx}`)
        );
        backpack.items = [...overCapItems, adena];
        await SellJunk(session, ['sell-junk']);
        assert.strictEqual(soldCalls.length, 1, 'over-capped bag should still commit a capped batch');
        assert.strictEqual(soldCalls[0].length, InventoryLimits.MAX_CAPACITY,
            'sell-junk batch must be capped at InventoryLimits.MAX_CAPACITY');
        assert.strictEqual(backpack.items.filter((entry) => entry.fetchSelfId() === 1539).length, 2,
            'items beyond MAX_CAPACITY must remain intact for a follow-up sale');
        console.log('sell-junk packet bound checks passed');
    } catch (error) {
        console.error(error);
        process.exitCode = 1;
    } finally {
        Database.sellItemsToNpc = originalSellItems;
        ServerResponse.userInfo = originalUserInfo;
        ServerResponse.speak = originalSpeak;
        World.npc = originalWorldNpc;
    }
})();
