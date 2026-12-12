'use strict';

const assert = require('node:assert/strict');
require('../src/Global');

const DataCache = invoke('GameServer/DataCache');
const Item = invoke('GameServer/Item/Item');
const ItemSlot = invoke('GameServer/Item/ItemSlot');
const ItemTemplateIndex = invoke('GameServer/Item/ItemTemplateIndex');
const ServerResponse = invoke('GameServer/Network/Response');
const { gear: PET_GEAR } = require('../data/Pets/c4-gear.json');

DataCache.init();

function reloadedItem(objectId, selfId, overrides = {}) {
    const template = ItemTemplateIndex.find(DataCache.items, selfId);
    assert.ok(template, `expected item template ${selfId} in DataCache.items`);
    return new Item(objectId, {
        ...utils.crushOb(template),
        amount: 1,
        equipped: false,
        slot: 0,
        enchant: 0,
        ...overrides
    });
}

function makeStoreActors(items, adena = 50000, storePrice = 1234, storeCount = 1) {
    const byId = new Map(items.map((item) => [item.fetchId(), item]));
    const sellStore = {
        packageSale: false,
        items: items.map((item) => ({
            objectId: item.fetchId(),
            selfId: item.fetchSelfId(),
            count: storeCount,
            price: storePrice,
            enchant: item.fetchEnchantLevel()
        }))
    };
    const buyStore = {
        items: items.map((item) => ({
            selfId: item.fetchSelfId(),
            count: storeCount,
            price: storePrice,
            enchant: item.fetchEnchantLevel()
        }))
    };
    const owner = {
        fetchId: () => 901001,
        fetchPrivateStore: () => sellStore,
        backpack: {
            fetchTotalAdena: () => adena,
            fetchItems: () => items,
            fetchItemRaw: (id) => byId.get(Number(id)) || null
        }
    };
    const customer = {
        fetchId: () => 901002,
        backpack: {
            fetchTotalAdena: () => adena
        }
    };
    return { owner, customer, sellStore, buyStore };
}

function readItemsListBodyParts(buffer) {
    assert.strictEqual(buffer[0], 0x1b);
    const count = buffer.readUInt16LE(3);
    return Array.from({ length: count }, (_, index) => buffer.readUInt32LE(5 + index * 28 + 20));
}

function readPurchaseListBodyParts(buffer) {
    assert.strictEqual(buffer[0], 0x11);
    const count = buffer.readUInt16LE(9);
    return Array.from({ length: count }, (_, index) => buffer.readUInt32LE(11 + index * 32 + 18));
}

function readSellListBodyParts(buffer) {
    assert.strictEqual(buffer[0], 0x10);
    const count = buffer.readUInt16LE(9);
    return Array.from({ length: count }, (_, index) => buffer.readUInt32LE(11 + index * 32 + 18));
}

function readPrivateStoreListBuyBodyParts(buffer) {
    assert.strictEqual(buffer[0], 0xb8);
    const count = buffer.readUInt32LE(9);
    return Array.from({ length: count }, (_, index) => buffer.readUInt32LE(13 + index * 34 + 20));
}

function readPrivateStoreListSellBodyParts(buffer) {
    assert.strictEqual(buffer[0], 0x9b);
    const count = buffer.readUInt32LE(13);
    return Array.from({ length: count }, (_, index) => buffer.readUInt32LE(17 + index * 34 + 22));
}

function readPrivateStoreManageListBuyBodyParts(buffer) {
    assert.strictEqual(buffer[0], 0xb7);
    const candidateCount = buffer.readUInt32LE(9);
    const candidates = Array.from({ length: candidateCount }, (_, index) => (
        buffer.readUInt32LE(13 + index * 22 + 16)
    ));
    const configuredOffset = 13 + candidateCount * 22;
    const configuredCount = buffer.readUInt32LE(configuredOffset);
    const configured = Array.from({ length: configuredCount }, (_, index) => (
        buffer.readUInt32LE(configuredOffset + 4 + index * 30 + 16)
    ));
    return { candidates, configured };
}

function readPrivateStoreManageListSellBodyParts(buffer) {
    assert.strictEqual(buffer[0], 0x9a);
    const availableCount = buffer.readUInt32LE(13);
    const available = Array.from({ length: availableCount }, (_, index) => (
        buffer.readUInt32LE(17 + index * 30 + 22)
    ));
    const currentOffset = 17 + availableCount * 30;
    const currentCount = buffer.readUInt32LE(currentOffset);
    const current = Array.from({ length: currentCount }, (_, index) => (
        buffer.readUInt32LE(currentOffset + 4 + index * 34 + 22)
    ));
    return { available, current };
}

// 1. Single-item matrix covering DB-reloaded unequipped wearables (slot: 0),
//    pet gear (wolf / hatchling / strider weapons and armors), underwear, and non-wearables.
const matrix = [
    { label: 'underwear (slot 0)', selfId: 55, expected: 0x00001 },
    { label: 'earring', selfId: 112, expected: 0x00002 },
    { label: 'necklace', selfId: 118, expected: 0x00008 },
    { label: 'ring', selfId: 116, expected: 0x00010 },
    { label: 'helmet', selfId: 41, expected: 0x00040 },
    { label: '1H weapon (Sword of Damascus)', selfId: 79, expected: 0x00080 },
    { label: 'shield (Aspis)', selfId: 627, expected: 0x00100 },
    { label: 'gloves', selfId: 48, expected: 0x00200 },
    { label: 'chest armor', selfId: 23, expected: 0x00400 },
    { label: 'legs', selfId: 28, expected: 0x00800 },
    { label: 'boots', selfId: 35, expected: 0x01000 },
    { label: 'cloak', selfId: 52, expected: 0x02000 },
    { label: '2H weapon (Willow Staff)', selfId: 8, expected: 0x04000 },
    { label: 'full-body armor (Composite Armor)', selfId: 60, expected: 0x08000 },
    { label: 'hair accessory', selfId: 7836, expected: 0x10000 },
    { label: 'wolf pet armor', selfId: 2506, expected: 0x020000 },
    { label: 'wolf pet weapon', selfId: 2505, expected: 0x020000 },
    { label: 'hatchling pet armor', selfId: 3912, expected: 0x040000 },
    { label: 'hatchling pet weapon', selfId: 3919, expected: 0x040000 },
    { label: 'strider pet armor', selfId: 5170, expected: 0x080000 },
    { label: 'strider pet weapon', selfId: 5176, expected: 0x080000 },
    { label: 'non-wearable shot', selfId: 1835, expected: 0 }
];

const matrixItems = matrix.map((entry, index) => reloadedItem(810000 + index, entry.selfId));

for (let i = 0; i < matrix.length; i += 1) {
    const { label, expected } = matrix[i];
    const item = matrixItems[i];
    const canonical = ItemSlot.bodyPart(item);
    assert.strictEqual(canonical, expected, `ItemSlot.bodyPart mismatch for ${label}`);

    const [itemsListBp] = readItemsListBodyParts(ServerResponse.itemsList([item]));
    assert.strictEqual(itemsListBp, expected, `ItemsList bodyPart mismatch for ${label}`);

    const [purchaseBp] = readPurchaseListBodyParts(ServerResponse.purchaseList([item], 50000, 1));
    assert.strictEqual(purchaseBp, itemsListBp, `PurchaseList bodyPart mismatch for ${label}`);

    const [sellBp] = readSellListBodyParts(ServerResponse.sellList([{ item, amount: 1, price: 500 }], 50000));
    assert.strictEqual(sellBp, itemsListBp, `SellList bodyPart mismatch for ${label}`);

    const { owner, customer, sellStore, buyStore } = makeStoreActors([item]);

    const [listBuyBp] = readPrivateStoreListBuyBodyParts(
        ServerResponse.privateStoreListBuy(owner, [{ item, amount: 1, price: 500 }], 50000)
    );
    assert.strictEqual(listBuyBp, itemsListBp, `PrivateStoreListBuy bodyPart mismatch for ${label}`);

    const [listSellBp] = readPrivateStoreListSellBodyParts(
        ServerResponse.privateStoreListSell(owner, customer)
    );
    assert.strictEqual(listSellBp, itemsListBp, `PrivateStoreListSell bodyPart mismatch for ${label}`);

    const manageBuy = readPrivateStoreManageListBuyBodyParts(
        ServerResponse.privateStoreManageListBuy(owner, buyStore)
    );
    assert.strictEqual(manageBuy.candidates[0], itemsListBp, `PrivateStoreManageListBuy candidate bodyPart mismatch for ${label}`);
    assert.strictEqual(manageBuy.configured[0], itemsListBp, `PrivateStoreManageListBuy configured bodyPart mismatch for ${label}`);

    const manageSell = readPrivateStoreManageListSellBodyParts(
        ServerResponse.privateStoreManageListSell(owner, sellStore)
    );
    assert.strictEqual(manageSell.available[0], itemsListBp, `PrivateStoreManageListSell available bodyPart mismatch for ${label}`);
    assert.strictEqual(manageSell.current[0], itemsListBp, `PrivateStoreManageListSell current bodyPart mismatch for ${label}`);
}

// 2. Multi-row batch across the full matrix to verify row offsets and framing.
const expectedBatch = matrix.map((entry) => entry.expected);
const batchActors = makeStoreActors(matrixItems);
assert.deepStrictEqual(readItemsListBodyParts(ServerResponse.itemsList(matrixItems)), expectedBatch);
assert.deepStrictEqual(readPurchaseListBodyParts(ServerResponse.purchaseList(matrixItems, 50000, 2)), expectedBatch);
assert.deepStrictEqual(
    readSellListBodyParts(ServerResponse.sellList(matrixItems.map((item) => ({ item, amount: 1, price: 500 })), 50000)),
    expectedBatch
);
assert.deepStrictEqual(
    readPrivateStoreListBuyBodyParts(
        ServerResponse.privateStoreListBuy(batchActors.owner, matrixItems.map((item) => ({ item, amount: 1, price: 500 })), 50000)
    ),
    expectedBatch
);
assert.deepStrictEqual(
    readPrivateStoreListSellBodyParts(ServerResponse.privateStoreListSell(batchActors.owner, batchActors.customer)),
    expectedBatch
);
assert.deepStrictEqual(
    readPrivateStoreManageListBuyBodyParts(ServerResponse.privateStoreManageListBuy(batchActors.owner, batchActors.buyStore)),
    { candidates: expectedBatch, configured: expectedBatch }
);
assert.deepStrictEqual(
    readPrivateStoreManageListSellBodyParts(ServerResponse.privateStoreManageListSell(batchActors.owner, batchActors.sellStore)),
    { available: expectedBatch, current: expectedBatch }
);

// 3. Every datapack pet-gear item in c4-gear.json must serialize its pet bodyPart bitmask
//    in both inventory-backed and template-backed serializers.
const petCategoryMask = { wolf: 0x020000, hatchling: 0x040000, strider: 0x080000 };
let checkedPetGear = 0;
for (const [rawId, meta] of Object.entries(PET_GEAR)) {
    const selfId = Number(rawId);
    if (!ItemTemplateIndex.find(DataCache.items, selfId)) continue;
    checkedPetGear += 1;
    const item = reloadedItem(820000 + selfId, selfId);
    const expected = petCategoryMask[meta.category];
    const [itemsListBp] = readItemsListBodyParts(ServerResponse.itemsList([item]));
    assert.strictEqual(itemsListBp, expected, `ItemsList pet gear #${selfId}`);
    const [purchaseBp] = readPurchaseListBodyParts(ServerResponse.purchaseList([item], 0, 1));
    assert.strictEqual(purchaseBp, expected, `PurchaseList pet gear #${selfId}`);
    const [sellBp] = readSellListBodyParts(ServerResponse.sellList([{ item, amount: 1, price: 500 }], 0));
    assert.strictEqual(sellBp, expected, `SellList pet gear #${selfId}`);
    const { owner, customer, sellStore, buyStore } = makeStoreActors([item]);
    const [listBuyBp] = readPrivateStoreListBuyBodyParts(
        ServerResponse.privateStoreListBuy(owner, [{ item, amount: 1, price: 500 }], 0)
    );
    assert.strictEqual(listBuyBp, expected, `PrivateStoreListBuy pet gear #${selfId}`);
    const [listSellBp] = readPrivateStoreListSellBodyParts(
        ServerResponse.privateStoreListSell(owner, customer)
    );
    assert.strictEqual(listSellBp, expected, `PrivateStoreListSell pet gear #${selfId}`);
    const manageBuy = readPrivateStoreManageListBuyBodyParts(ServerResponse.privateStoreManageListBuy(owner, buyStore));
    assert.strictEqual(manageBuy.candidates[0], expected, `PrivateStoreManageListBuy candidate pet gear #${selfId}`);
    assert.strictEqual(manageBuy.configured[0], expected, `PrivateStoreManageListBuy configured pet gear #${selfId}`);
    const manageSell = readPrivateStoreManageListSellBodyParts(ServerResponse.privateStoreManageListSell(owner, sellStore));
    assert.strictEqual(manageSell.available[0], expected, `PrivateStoreManageListSell available pet gear #${selfId}`);
    assert.strictEqual(manageSell.current[0], expected, `PrivateStoreManageListSell current pet gear #${selfId}`);
}
assert.ok(checkedPetGear >= 60, `expected at least 60 datapack pet gear items, checked ${checkedPetGear}`);

// 4. Oversized adena / amount / price values saturate cleanly via WireD.bounded
//    in PrivateStoreListSell, PrivateStoreManageListBuy, and PrivateStoreManageListSell.
const oversized = 111614128261;
const damascus = reloadedItem(830001, 79, { amount: oversized, price: oversized });
const oversizedActors = makeStoreActors([damascus], oversized, oversized, oversized);

const oversizedListSell = ServerResponse.privateStoreListSell(oversizedActors.owner, oversizedActors.customer);
assert.strictEqual(oversizedListSell.readUInt32LE(9), 0xffffffff, 'PrivateStoreListSell saturates oversized customer adena');
assert.strictEqual(oversizedListSell.readUInt32LE(29), 0xffffffff, 'PrivateStoreListSell saturates oversized count');
assert.strictEqual(oversizedListSell.readUInt32LE(39), 0x00080, 'PrivateStoreListSell keeps canonical bodyPart');
assert.strictEqual(oversizedListSell.readUInt32LE(43), 0xffffffff, 'PrivateStoreListSell saturates oversized row price');
assert.strictEqual(oversizedListSell.readUInt32LE(47), 0xffffffff, 'PrivateStoreListSell saturates oversized reference price');

const oversizedManageBuy = ServerResponse.privateStoreManageListBuy(oversizedActors.owner, oversizedActors.buyStore);
assert.strictEqual(oversizedManageBuy.readUInt32LE(5), 0xffffffff, 'PrivateStoreManageListBuy saturates oversized adena');
assert.strictEqual(oversizedManageBuy.readUInt32LE(19), 0xffffffff, 'PrivateStoreManageListBuy saturates candidate amount');
assert.strictEqual(oversizedManageBuy.readUInt32LE(23), 0xffffffff, 'PrivateStoreManageListBuy saturates candidate price');
assert.strictEqual(oversizedManageBuy.readUInt32LE(29), 0x00080, 'PrivateStoreManageListBuy keeps candidate bodyPart');
assert.strictEqual(oversizedManageBuy.readUInt32LE(45), 0xffffffff, 'PrivateStoreManageListBuy saturates configured count');
assert.strictEqual(oversizedManageBuy.readUInt32LE(55), 0x00080, 'PrivateStoreManageListBuy keeps configured bodyPart');
assert.strictEqual(oversizedManageBuy.readUInt32LE(61), 0xffffffff, 'PrivateStoreManageListBuy saturates configured price');

const oversizedManageSell = ServerResponse.privateStoreManageListSell(oversizedActors.owner, oversizedActors.sellStore);
assert.strictEqual(oversizedManageSell.readUInt32LE(9), 0xffffffff, 'PrivateStoreManageListSell saturates oversized adena');
assert.strictEqual(oversizedManageSell.readUInt32LE(29), 0xffffffff, 'PrivateStoreManageListSell saturates available amount');
assert.strictEqual(oversizedManageSell.readUInt32LE(39), 0x00080, 'PrivateStoreManageListSell keeps available bodyPart');
assert.strictEqual(oversizedManageSell.readUInt32LE(43), 0xffffffff, 'PrivateStoreManageListSell saturates available price');
assert.strictEqual(oversizedManageSell.readUInt32LE(63), 0xffffffff, 'PrivateStoreManageListSell saturates current count');
assert.strictEqual(oversizedManageSell.readUInt32LE(73), 0x00080, 'PrivateStoreManageListSell keeps current bodyPart');
assert.strictEqual(oversizedManageSell.readUInt32LE(77), 0xffffffff, 'PrivateStoreManageListSell saturates current price');
assert.strictEqual(oversizedManageSell.readUInt32LE(81), 0xffffffff, 'PrivateStoreManageListSell saturates current reference price');

// 5. Minimal mock items (unknown selfId) and minimal mock templates (without kind)
//    still fall back cleanly to their explicit slot.
const syntheticWeapon = {
    fetchId: () => 840001,
    fetchSelfId: () => 999901,
    fetchClass1: () => 0,
    fetchClass2: () => 0,
    fetchAmount: () => 1,
    fetchPrice: () => 500,
    fetchEquipped: () => false,
    fetchEnchantLevel: () => 0,
    fetchSlot: () => 7,
    isWearable: () => true
};
const syntheticActors = makeStoreActors([syntheticWeapon]);
assert.deepStrictEqual(readPurchaseListBodyParts(ServerResponse.purchaseList([syntheticWeapon], 1000)), [128]);
assert.deepStrictEqual(readSellListBodyParts(ServerResponse.sellList([{ item: syntheticWeapon, amount: 1, price: 250 }], 1000)), [128]);
assert.deepStrictEqual(readPrivateStoreListBuyBodyParts(ServerResponse.privateStoreListBuy(syntheticActors.owner, [{ item: syntheticWeapon, amount: 1, price: 250 }], 1000)), [128]);
assert.deepStrictEqual(readPrivateStoreListSellBodyParts(ServerResponse.privateStoreListSell(syntheticActors.owner, syntheticActors.customer)), [128]);
assert.deepStrictEqual(
    readPrivateStoreManageListSellBodyParts(ServerResponse.privateStoreManageListSell(syntheticActors.owner, syntheticActors.sellStore)),
    { available: [128], current: [128] }
);

const originalItems = DataCache.items;
try {
    DataCache.items = [...originalItems, { selfId: 999901, template: { price: 500, class2: 0 }, etc: { slot: 7 } }];
    assert.deepStrictEqual(
        readPrivateStoreManageListBuyBodyParts(ServerResponse.privateStoreManageListBuy(syntheticActors.owner, syntheticActors.buyStore)),
        { candidates: [128], configured: [128] }
    );
} finally {
    DataCache.items = originalItems;
    ItemTemplateIndex.invalidate();
}

console.log('Shop and private-store serializer bodyPart parity checks passed');
