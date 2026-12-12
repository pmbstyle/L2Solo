const assert = require('assert');

require('../src/Global');

const DataCache = invoke('GameServer/DataCache');
const Item = invoke('GameServer/Item/Item');
const ItemSlot = invoke('GameServer/Item/ItemSlot');
const ItemTemplateIndex = invoke('GameServer/Item/ItemTemplateIndex');
const ServerResponse = invoke('GameServer/Network/Response');

DataCache.init();

const TRADE_LINE_BYTES = 28;

function makeTemplateItem(id, selfId, overrides = {}) {
    const template = ItemTemplateIndex.find(DataCache.items, selfId);
    assert.ok(template, `Expected C4 item template ${selfId} in DataCache.items`);
    return new Item(id, {
        ...utils.crushOb(template),
        equipped: false,
        amount: 1,
        enchant: 0,
        ...overrides
    });
}

function expectedFramedLength(rawBytes) {
    const aligned = Math.ceil(rawBytes / 4) * 4;
    return aligned + 4 + ((aligned + 4) % 8);
}

function parseTradeLine(buffer, offset) {
    return {
        class1: buffer.readInt16LE(offset),
        objectId: buffer.readUInt32LE(offset + 2),
        selfId: buffer.readUInt32LE(offset + 6),
        amount: buffer.readUInt32LE(offset + 10),
        class2: buffer.readInt16LE(offset + 14),
        customType1: buffer.readInt16LE(offset + 16),
        bodyPart: buffer.readUInt32LE(offset + 18),
        enchantLevel: buffer.readInt16LE(offset + 22),
        customType2: buffer.readInt16LE(offset + 24),
        trailing: buffer.readInt16LE(offset + 26)
    };
}

function itemsListBodyPart(item) {
    const packet = ServerResponse.itemsList([item]);
    assert.strictEqual(packet[0], 0x1b);
    assert.strictEqual(packet.readInt16LE(3), 1);
    return packet.readUInt32LE(25);
}

const partnerActor = { fetchId: () => 2000501 };

const cases = [
    { label: 'one-handed weapon (Short Sword)', item: makeTemplateItem(800001, 1, { enchant: 4 }), expectedBodyPart: 0x000080 },
    { label: 'chest armor (Piece Bone Breastplate)', item: makeTemplateItem(800002, 25, { enchant: 3 }), expectedBodyPart: 0x000400 },
    { label: 'full-body armor (Composite Armor)', item: makeTemplateItem(800003, 60), expectedBodyPart: 0x008000 },
    { label: 'ring (Magic Ring)', item: makeTemplateItem(800004, 116), expectedBodyPart: 0x000010 },
    { label: 'earring (Apprentice\'s Earring)', item: makeTemplateItem(800005, 112), expectedBodyPart: 0x000002 },
    { label: 'necklace (Necklace of Magic)', item: makeTemplateItem(800006, 118), expectedBodyPart: 0x000008 },
    { label: 'shield (Leather Shield)', item: makeTemplateItem(800007, 18), expectedBodyPart: 0x000100 },
    { label: 'unequipped DB-reloaded shield with slot=0 (Aspis)', item: makeTemplateItem(800008, 627, { slot: 0 }), expectedBodyPart: 0x000100 },
    { label: 'two-handed bow (Short Bow)', item: makeTemplateItem(800009, 13, { enchant: 7 }), expectedBodyPart: 0x004000 },
    { label: 'two-handed sword (Claymore)', item: makeTemplateItem(800010, 70), expectedBodyPart: 0x004000 },
    { label: 'wolf pet weapon (Iron Canine)', item: makeTemplateItem(800011, 2505), expectedBodyPart: 0x020000 },
    { label: 'hatchling pet armor (Hatchling\'s Soft Leather)', item: makeTemplateItem(800012, 3912), expectedBodyPart: 0x040000 },
    { label: 'strider pet armor (Mithril Panzer Coat)', item: makeTemplateItem(800013, 5170), expectedBodyPart: 0x080000 },
    { label: 'non-wearable currency (Adena)', item: makeTemplateItem(800014, 57, { amount: 25000 }), expectedBodyPart: 0 },
    { label: 'non-wearable consumable (Red Potion)', item: makeTemplateItem(800015, 65, { amount: 15 }), expectedBodyPart: 0 },
    { label: 'non-wearable shot (Soulshot: D-grade)', item: makeTemplateItem(800016, 1463, { amount: 500 }), expectedBodyPart: 0 }
];

const equippedWeapon = makeTemplateItem(800099, 1, { equipped: true });
const questItem = makeTemplateItem(800098, 3870);
const beginnerShot = makeTemplateItem(800097, 5789, { amount: 100 });
const castleRegalia = makeTemplateItem(800096, 6841);
const lockedPetCollar = makeTemplateItem(800095, 2375);
lockedPetCollar.fetchPetLocked = () => true;
const outOfRangeObjectIdItem = {
    ...makeTemplateItem(800094, 1),
    fetchId: () => 0x100000000,
    fetchSelfId: () => 1,
    fetchAmount: () => 1,
    fetchEquipped: () => false,
    fetchKind: () => 'Weapon.Sword'
};
const outOfRangeSelfIdItem = {
    ...makeTemplateItem(800093, 1),
    fetchId: () => 800093,
    fetchSelfId: () => -1,
    fetchAmount: () => 1,
    fetchEquipped: () => false,
    fetchKind: () => 'Weapon.Sword'
};

// 1. TradeStart (0x1e) filters equipped/non-tradable/non-representable items and serializes exact C4 bodyPart bitmasks.
const startPacket = ServerResponse.tradeStart(partnerActor, [
    equippedWeapon,
    questItem,
    beginnerShot,
    castleRegalia,
    lockedPetCollar,
    outOfRangeObjectIdItem,
    outOfRangeSelfIdItem,
    ...cases.map((entry) => entry.item)
]);
assert.strictEqual(startPacket[0], 0x1e, 'TradeStart opcode must be 0x1e');
assert.strictEqual(startPacket.readUInt32LE(1), partnerActor.fetchId(), 'TradeStart must carry partner objectId');
assert.strictEqual(startPacket.readInt16LE(5), cases.length, 'TradeStart must exclude equipped items from item count');
assert.strictEqual(
    startPacket.length,
    expectedFramedLength(7 + (cases.length * TRADE_LINE_BYTES)),
    'TradeStart must produce a valid 8-byte aligned C4 wire frame'
);

cases.forEach(({ label, item, expectedBodyPart }, index) => {
    const inventoryBodyPart = itemsListBodyPart(item);
    assert.strictEqual(inventoryBodyPart, expectedBodyPart, `ItemsList baseline for ${label}`);
    assert.strictEqual(ItemSlot.bodyPart(item), expectedBodyPart, `ItemSlot.bodyPart baseline for ${label}`);

    const startLine = parseTradeLine(startPacket, 7 + (index * TRADE_LINE_BYTES));
    assert.deepStrictEqual(startLine, {
        class1: item.fetchClass1(),
        objectId: item.fetchId(),
        selfId: item.fetchSelfId(),
        amount: item.fetchAmount(),
        class2: item.fetchClass2(),
        customType1: 0,
        bodyPart: expectedBodyPart,
        enchantLevel: item.fetchEnchantLevel(),
        customType2: 0,
        trailing: 0
    }, `TradeStart line for ${label} must match C4 layout and ItemsList bodyPart`);

    if (expectedBodyPart > 0) {
        assert.notStrictEqual(
            startLine.bodyPart,
            item.fetchSlot(),
            `TradeStart bodyPart for ${label} must be a bitmask, not raw slot index`
        );
    }

    // 2. TradeOwnAdd (0x20) and TradeOtherAdd (0x21) share TradeItemLine serialization.
    const offeredCount = item.fetchAmount() > 1 ? Math.max(1, Math.floor(item.fetchAmount() / 2)) : 1;
    const ownPacket = ServerResponse.tradeOwnAdd({ item, count: offeredCount });
    const otherPacket = ServerResponse.tradeOtherAdd({ item, count: offeredCount });

    assert.strictEqual(ownPacket[0], 0x20, 'TradeOwnAdd opcode must be 0x20');
    assert.strictEqual(otherPacket[0], 0x21, 'TradeOtherAdd opcode must be 0x21');
    assert.strictEqual(ownPacket.readInt16LE(1), 1, 'TradeOwnAdd item count must be 1');
    assert.strictEqual(otherPacket.readInt16LE(1), 1, 'TradeOtherAdd item count must be 1');
    assert.strictEqual(ownPacket.length, expectedFramedLength(3 + TRADE_LINE_BYTES), 'TradeOwnAdd wire frame length');
    assert.strictEqual(otherPacket.length, expectedFramedLength(3 + TRADE_LINE_BYTES), 'TradeOtherAdd wire frame length');
    assert.ok(
        ownPacket.subarray(1).equals(otherPacket.subarray(1)),
        `TradeOwnAdd and TradeOtherAdd payloads must match after opcode for ${label}`
    );

    const ownLine = parseTradeLine(ownPacket, 3);
    assert.deepStrictEqual(ownLine, {
        class1: item.fetchClass1(),
        objectId: item.fetchId(),
        selfId: item.fetchSelfId(),
        amount: offeredCount,
        class2: item.fetchClass2(),
        customType1: 0,
        bodyPart: expectedBodyPart,
        enchantLevel: item.fetchEnchantLevel(),
        customType2: 0,
        trailing: 0
    }, `TradeOwnAdd/TradeOtherAdd line for ${label} must serialize offered count and exact bodyPart`);
});

// 3. WireD / WireH boundary protection for amounts, enchants, and high fallback bodyPart bits.
const syntheticHighBitItem = {
    fetchClass1: () => 0,
    fetchId: () => 800100,
    fetchSelfId: () => 999999,
    fetchAmount: () => 2600993176,
    fetchClass2: () => 0,
    fetchEquipped: () => false,
    fetchSlot: () => 31,
    fetchEnchantLevel: () => 40000,
    isWearable: () => true
};
const highBitStart = ServerResponse.tradeStart(partnerActor, [syntheticHighBitItem]);
const highBitLine = parseTradeLine(highBitStart, 7);
assert.strictEqual(highBitLine.amount, 2600993176, 'TradeItemLine should preserve valid unsigned 32-bit amounts');
assert.strictEqual(highBitLine.bodyPart, 0x80000000, 'TradeItemLine should serialize unsigned bit 31 bodyPart cleanly');
assert.strictEqual(highBitLine.enchantLevel, 32767, 'TradeItemLine should clamp enchant level to C4 Int16 max');

const oversizedAdena = makeTemplateItem(800101, 57, { amount: 111614128261 });
assert.strictEqual(
    parseTradeLine(ServerResponse.tradeStart(partnerActor, [oversizedAdena]), 7).amount,
    0xffffffff,
    'TradeStart should saturate oversized amounts to 0xffffffff instead of throwing'
);
assert.strictEqual(
    parseTradeLine(ServerResponse.tradeOwnAdd({ item: oversizedAdena, count: 111614128261 }), 3).amount,
    0xffffffff,
    'TradeOwnAdd should saturate oversized amounts to 0xffffffff'
);
assert.strictEqual(
    parseTradeLine(ServerResponse.tradeOtherAdd({ item: oversizedAdena, count: -5 }), 3).amount,
    0,
    'TradeOtherAdd should clamp negative amounts to 0'
);
assert.strictEqual(
    parseTradeLine(ServerResponse.tradeOtherAdd({ item: oversizedAdena, count: Number.NaN }), 3).amount,
    0,
    'TradeOtherAdd should clamp NaN amounts to 0'
);

console.log('Trade item line checks passed');
