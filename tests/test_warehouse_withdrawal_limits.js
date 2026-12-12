'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');

require('./helpers/databaseIsolation');
const isolated = require('./helpers/isolatedSocialDatabase')('warehouse-withdrawal-limits');
require('../src/Global');
isolated.assertConfigured(options.default);

const Database = invoke('Database');
const DataCache = invoke('GameServer/DataCache');
const Item = invoke('GameServer/Item/Item');
const ClanService = invoke('GameServer/Clan/ClanService');
const PersonalWarehouse = invoke('GameServer/Warehouse/PersonalWarehouse');
const ClanWarehouse = invoke('GameServer/Warehouse/ClanWarehouse');
const Request = invoke('GameServer/Network/Request');
const World = invoke('GameServer/World/World');
const CharacterWriteQueue = invoke('GameServer/Persistence/CharacterWriteQueue');
const WithdrawLimits = require('../src/GameServer/Warehouse/WarehouseWithdrawLimits');

const MAX_INT32 = 0x7fffffff;

// Use production nested DataCache.items shape ({ template, etc }) for most items
// and one flat test shape to prove both template formats resolve mass & stackable.
const TEMPLATES = [
    { selfId: 57, template: { name: 'Adena', kind: 'Other', class1: 4, class2: 5, mass: 0, price: 1 }, etc: { stackable: true, slot: 0 } },
    { selfId: 1864, template: { name: 'Stem', kind: 'Other.Material', class1: 4, class2: 5, mass: 1, price: 10 }, etc: { stackable: true, slot: 0 } },
    { selfId: 1865, name: 'Varnish', kind: 'Other.Material', stackable: true, class1: 4, class2: 5, mass: 5, price: 20 },
    { selfId: 627, template: { name: 'Aspis', kind: 'Armor.Shield', class1: 1, class2: 1, mass: 1350, price: 35000 }, etc: { stackable: false, slot: 8 } },
    { selfId: 2375, template: { name: 'Wolf Collar', kind: 'Other', class1: 4, class2: 5, mass: 1, price: 1000 }, etc: { stackable: false, slot: 0 } }
];

function templateFor(selfId) {
    const found = TEMPLATES.find((entry) => entry.selfId === Number(selfId));
    assert(found, `missing test template ${selfId}`);
    return found;
}

function templateName(selfId) {
    const found = templateFor(selfId);
    return found.template?.name ?? found.name;
}

function templateKind(selfId) {
    const found = templateFor(selfId);
    return found.template?.kind ?? found.kind ?? '';
}

function makeItem(id, selfId, amount = 1, extra = {}) {
    return new Item(id, { ...utils.crushOb(templateFor(selfId)), amount, enchant: 0, equipped: false, slot: 0, ...extra });
}

function withdrawPacket(entries) {
    const buffer = Buffer.alloc(5 + (entries.length * 8));
    buffer[0] = 0x32;
    buffer.writeInt32LE(entries.length, 1);
    entries.forEach((entry, index) => {
        buffer.writeInt32LE(entry.objectId, 5 + (index * 8));
        buffer.writeInt32LE(entry.amount, 9 + (index * 8));
    });
    return buffer;
}

function systemMessageIds(packets) {
    return packets
        .filter((packet) => Buffer.isBuffer(packet) && packet.length >= 9 && packet[0] === 0x64)
        .map((packet) => packet.readInt32LE(1));
}

function hasActionFailed(packets) {
    return packets.some((packet) => Buffer.isBuffer(packet) && packet.length >= 1 && packet[0] === 0x25);
}

function makeSession({ id, accountId, race = 0, expandLevel = 0, maxLoad, clanId = 0, clanPrivileges = 0, mode = 'withdraw', warehouseType = 'personal' }) {
    const sent = [];
    const session = {
        accountId,
        sent,
        activeNpcTalk: { objectId: 9001, selfId: 30001, title: 'Warehouse Keeper' },
        activeWarehouse: warehouseType === 'clan'
            ? { type: 'clan', mode, clanId }
            : { type: 'personal', mode },
        dataSendToMe(packet) {
            sent.push(packet);
        }
    };
    const actor = {
        session,
        race,
        expandLevel,
        maxLoad,
        clanId,
        clanPrivileges,
        fetchId: () => id,
        fetchRace: () => actor.race,
        fetchMaxLoad: () => actor.maxLoad,
        fetchClanId: () => actor.clanId,
        fetchClanPrivileges: () => actor.clanPrivileges,
        fetchLocX: () => 0,
        fetchLocY: () => 0,
        vitalsUpdates: 0,
        statusUpdateVitals(target) {
            if (target === actor) actor.vitalsUpdates += 1;
        },
        skillset: {
            fetchSkill(skillId) {
                if (skillId === 1372 && actor.expandLevel > 0) {
                    return { fetchLevel: () => actor.expandLevel };
                }
                return null;
            }
        },
        backpack: {
            items: [],
            fetchItems() { return this.items; },
            fetchTotalAdena() {
                return this.items
                    .filter((entry) => Number(entry.fetchSelfId()) === 57)
                    .reduce((sum, entry) => sum + Number(entry.fetchAmount()), 0);
            }
        }
    };
    session.actor = actor;
    return session;
}

async function reloadBackpack(session) {
    const rows = await Database.fetchItems(session.actor.fetchId());
    session.actor.backpack.items = rows.map((row) => makeItem(row.id, row.selfId, row.amount, {
        enchant: row.enchant,
        petData: row.petData,
        equipped: !!row.equipped,
        slot: row.slot
    }));
}

async function insertInventoryShields(characterId, count) {
    for (let index = 0; index < count; index += 1) {
        await Database.setItem(characterId, { selfId: 627, name: 'Aspis', amount: 1, enchant: 0, equipped: false, slot: 0 });
    }
}

async function insertAccountStock(accountName, selfId, amount, enchant = 0, petData = null) {
    const result = await Database.execute([
        `INSERT INTO account_warehouse_items (accountName, selfId, name, amount, enchant, petData)
         VALUES (?, ?, ?, ?, ?, ?)`,
        [accountName, selfId, templateName(selfId), amount, enchant, petData]
    ]);
    return Number(result.insertId);
}

async function insertClanStock(clanId, selfId, amount, { enchant = 0, reservedAmount = 0, petData = null } = {}) {
    const result = await Database.execute([
        `INSERT INTO clan_warehouse_items (clanId, selfId, name, kind, amount, enchant, petData, reservedAmount, createdAt, updatedAt)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, 1, 1)`,
        [clanId, selfId, templateName(selfId), templateKind(selfId), amount, enchant, petData, reservedAmount]
    ]);
    return Number(result.insertId);
}

function testPureWithdrawLimits() {
    const existingAdena = makeItem(1, 57, 1000);
    const existingShields = Array.from({ length: 79 }, (_, index) => makeItem(100 + index, 627, 1));
    const fullBag = [existingAdena, ...existingShields];

    // At 80/80 slots, withdrawing existing stackable uses 0 new slots.
    const adenaOk = WithdrawLimits.evaluate({
        items: fullBag,
        slotLimit: 80,
        maxLoad: 1000,
        incoming: [{ item: makeItem(500, 57, 50000), amount: 50000 }]
    });
    assert.equal(adenaOk.ok, true);
    assert.equal(adenaOk.addedSlots, 0);
    assert.equal(adenaOk.addedLoad, 0);

    // At 80/80 slots, withdrawing a new stackable rejects with 129.
    const newStackFull = WithdrawLimits.evaluate({
        items: fullBag,
        slotLimit: 80,
        maxLoad: 200000,
        incoming: [{ item: makeItem(501, 1864, 5), amount: 5 }]
    });
    assert.equal(newStackFull.ok, false);
    assert.equal(newStackFull.reason, 'slots');
    assert.equal(newStackFull.code, 'warehouse_inventory_full');
    assert.equal(WithdrawLimits.systemMessageFor(new Error(newStackFull.code)), 129);

    // At 79/80 slots, two separate warehouse rows of the SAME new stackable selfId use only 1 slot.
    const twoSameStackRows = WithdrawLimits.evaluate({
        items: existingShields,
        slotLimit: 80,
        maxLoad: 200000,
        incoming: [
            { item: makeItem(501, 1864, 5), amount: 5 },
            { item: makeItem(502, 1864, 3), amount: 3 }
        ]
    });
    assert.equal(twoSameStackRows.ok, true);
    assert.equal(twoSameStackRows.addedSlots, 1);

    // At 79/80 slots, two non-stackables use 2 slots -> rejected.
    const twoNonStack = WithdrawLimits.evaluate({
        items: existingShields,
        slotLimit: 80,
        maxLoad: 200000,
        incoming: [
            { item: makeItem(601, 627, 1), amount: 1 },
            { item: makeItem(602, 627, 1), amount: 1 }
        ]
    });
    assert.equal(twoNonStack.ok, false);
    assert.equal(twoNonStack.reason, 'slots');

    // Different enchant on a stackable does not merge into an existing enchant=0 stack.
    const diffEnchant = WithdrawLimits.evaluate({
        items: [makeItem(1, 1864, 10, { enchant: 0 }), ...existingShields],
        slotLimit: 80,
        maxLoad: 200000,
        incoming: [{ item: makeItem(503, 1864, 1, { enchant: 1 }), amount: 1 }]
    });
    assert.equal(diffEnchant.ok, false);
    assert.equal(diffEnchant.reason, 'slots');

    // Pet collar never merges and always requires a slot.
    const petCollar = WithdrawLimits.evaluate({
        items: [makeItem(1, 2375, 1, { petData: { name: 'WolfA' } }), ...existingShields],
        slotLimit: 80,
        maxLoad: 200000,
        incoming: [{ item: makeItem(504, 2375, 1, { petData: { name: 'WolfB' } }), amount: 1 }]
    });
    assert.equal(petCollar.ok, false);
    assert.equal(petCollar.reason, 'slots');

    // Exact weight boundary passes; +1 weight fails with 422.
    const exactWeight = WithdrawLimits.evaluate({
        items: [makeItem(1, 627, 1)],
        slotLimit: 80,
        maxLoad: 1400,
        incoming: [{ item: makeItem(505, 1864, 50), amount: 50 }]
    });
    assert.equal(exactWeight.ok, true);
    const overWeight = WithdrawLimits.evaluate({
        items: [makeItem(1, 627, 1)],
        slotLimit: 80,
        maxLoad: 1400,
        incoming: [{ item: makeItem(505, 1864, 51), amount: 51 }]
    });
    assert.equal(overWeight.ok, false);
    assert.equal(overWeight.reason, 'weight');
    assert.equal(overWeight.code, 'warehouse_weight_limit');
    assert.equal(WithdrawLimits.systemMessageFor(new Error(overWeight.code)), 422);

    // Weightless Adena allowed even when already over maxLoad or when maxLoad === 0.
    const overloadedAdena = WithdrawLimits.evaluate({
        items: [makeItem(1, 627, 1), makeItem(2, 57, 10)],
        slotLimit: 80,
        maxLoad: 100,
        incoming: [{ item: makeItem(506, 57, 999), amount: 999 }]
    });
    assert.equal(overloadedAdena.ok, true);
    const zeroMaxLoadHeavy = WithdrawLimits.evaluate({
        items: [],
        slotLimit: 80,
        maxLoad: 0,
        incoming: [{ item: makeItem(507, 1864, 1), amount: 1 }]
    });
    assert.equal(zeroMaxLoadHeavy.ok, false);
    assert.equal(zeroMaxLoadHeavy.reason, 'weight');

    // Int32 stack boundary and cumulative multi-line overflow.
    const maxExact = WithdrawLimits.evaluate({
        items: [makeItem(1, 57, 2000000000)],
        slotLimit: 80,
        maxLoad: 100,
        incoming: [{ item: makeItem(508, 57, MAX_INT32 - 2000000000), amount: MAX_INT32 - 2000000000 }]
    });
    assert.equal(maxExact.ok, true);

    const cumulativeOverflow = WithdrawLimits.evaluate({
        items: [makeItem(1, 57, 1000000000)],
        slotLimit: 80,
        maxLoad: 100,
        incoming: [
            { item: makeItem(508, 57, 700000000), amount: 700000000 },
            { item: makeItem(509, 57, 500000000), amount: 500000000 }
        ]
    });
    assert.equal(cumulativeOverflow.ok, false);
    assert.equal(cumulativeOverflow.reason, 'overflow');
    assert.equal(WithdrawLimits.systemMessageFor(new Error(cumulativeOverflow.code)), null);

    // When both slot and weight limits are exceeded, slot limit (129) takes precedence.
    const bothViolated = WithdrawLimits.evaluate({
        items: fullBag,
        slotLimit: 80,
        maxLoad: 100,
        incoming: [{ item: makeItem(510, 627, 1), amount: 1 }]
    });
    assert.equal(bothViolated.ok, false);
    assert.equal(bothViolated.reason, 'slots');

    // Non-finite maxLoad (undefined/NaN/Infinity) skips weight check; slotLimit: null does not coerce to 0.
    for (const nonFinite of [undefined, NaN, Infinity, null]) {
        const res = WithdrawLimits.evaluate({
            items: [makeItem(1, 627, 1)],
            slotLimit: null,
            maxLoad: nonFinite,
            incoming: [{ item: makeItem(511, 627, 1), amount: 1 }]
        });
        assert.equal(res.ok, true, `non-finite maxLoad (${String(nonFinite)}) and null slotLimit must not spuriously reject`);
    }

    // Already over-capacity bag (82/80): existing stackable still allowed, new item rejected.
    const overCapBag = [existingAdena, ...Array.from({ length: 81 }, (_, index) => makeItem(200 + index, 627, 1))];
    assert.equal(WithdrawLimits.evaluate({
        items: overCapBag,
        slotLimit: 80,
        maxLoad: 500000,
        incoming: [{ item: makeItem(512, 57, 100), amount: 100 }]
    }).ok, true);
    assert.equal(WithdrawLimits.evaluate({
        items: overCapBag,
        slotLimit: 80,
        maxLoad: 500000,
        incoming: [{ item: makeItem(513, 1864, 1), amount: 1 }]
    }).reason, 'slots');

    // Prototype property names on error.message must never produce a SystemMessage ID.
    for (const protoKey of ['toString', 'constructor', '__proto__', 'valueOf']) {
        assert.equal(WithdrawLimits.systemMessageFor(new Error(protoKey)), null);
    }
}

async function testPersonalWarehouseLimits() {
    const account = 'headless_acct1';
    await Database.createAccount(account, 'test-only');
    const charId = Number((await Database.createCharacter(account, {
        name: 'headless_char1', race: 0, classId: 0, maxHp: 100, maxMp: 100,
        sex: 0, face: 0, hair: 0, hairColor: 0, locX: 0, locY: 0, locZ: 0
    })).insertId);

    await Database.setItem(charId, { selfId: 57, name: 'Adena', amount: 1000, enchant: 0, equipped: false, slot: 0 });
    await insertInventoryShields(charId, 78); // total 79/80 slots

    const whShieldA = await insertAccountStock(account, 627, 1);
    const whShieldB = await insertAccountStock(account, 627, 1);
    const whStemA = await insertAccountStock(account, 1864, 5);
    const whStemB = await insertAccountStock(account, 1864, 7);
    const whAdena = await insertAccountStock(account, 57, 5000);

    const session = makeSession({ id: charId, accountId: account, race: 0, maxLoad: 500000 });
    await reloadBackpack(session);
    assert.equal(session.actor.backpack.fetchItems().length, 79);

    // 1. At 79/80, withdrawing 2 non-stackable shields rejects atomically with SystemMessage 129 + ActionFailed.
    session.sent.length = 0;
    await Request.warehouseWithdraw(session, withdrawPacket([
        { objectId: whShieldA, amount: 1 },
        { objectId: whShieldB, amount: 1 }
    ]));
    assert.deepEqual(systemMessageIds(session.sent), [129], 'slot overflow must send C4 SystemMessage 129');
    assert.equal(hasActionFailed(session.sent), true, 'slot overflow must send ActionFailed');
    assert.equal((await Database.fetchItems(charId)).length, 79, 'rejected batch must not withdraw any shield');
    assert.equal((await Database.fetchPlayerWarehouseItems(charId, account)).length, 5, 'warehouse rows must remain untouched');
    assert.equal(session.actor.backpack.fetchItems().length, 79, 'live backpack must remain untouched');

    // 2. At 79/80 with no Stems in bag, withdrawing TWO separate Stem warehouse rows uses only 1 new slot -> succeeds (80/80)!
    session.sent.length = 0;
    await Request.warehouseWithdraw(session, withdrawPacket([
        { objectId: whStemA, amount: 5 },
        { objectId: whStemB, amount: 7 }
    ]));
    assert.deepEqual(systemMessageIds(session.sent), []);
    assert.equal(hasActionFailed(session.sent), false);
    assert.equal((await Database.fetchItems(charId)).length, 80);
    assert.equal((await Database.fetchItems(charId)).find((row) => row.selfId === 1864).amount, 12);
    assert.equal(session.actor.backpack.fetchItems().find((entry) => entry.fetchSelfId() === 1864).fetchAmount(), 12);

    // 3. At 80/80, withdrawing a new stackable (Varnish) fails with 129.
    const whVarnish = await insertAccountStock(account, 1865, 10);
    session.sent.length = 0;
    await Request.warehouseWithdraw(session, withdrawPacket([{ objectId: whVarnish, amount: 3 }]));
    assert.deepEqual(systemMessageIds(session.sent), [129]);
    assert.equal(hasActionFailed(session.sent), true);
    assert.equal((await Database.fetchItems(charId)).length, 80);

    // 4. At 80/80, mixed batch [existing Adena + new Varnish] rejects with 129 and withdraws ZERO Adena.
    session.sent.length = 0;
    await Request.warehouseWithdraw(session, withdrawPacket([
        { objectId: whAdena, amount: 1000 },
        { objectId: whVarnish, amount: 1 }
    ]));
    assert.deepEqual(systemMessageIds(session.sent), [129]);
    assert.equal((await Database.fetchItems(charId)).find((row) => row.selfId === 57).amount, 1000,
        'mixed slot-overflow batch must not partially withdraw Adena');

    // 5. At 80/80, withdrawing into an EXISTING Adena stack uses 0 slots -> succeeds!
    session.sent.length = 0;
    await Request.warehouseWithdraw(session, withdrawPacket([{ objectId: whAdena, amount: 1000 }]));
    assert.deepEqual(systemMessageIds(session.sent), []);
    assert.equal((await Database.fetchItems(charId)).find((row) => row.selfId === 57).amount, 2000);
    assert.equal(session.actor.backpack.fetchTotalAdena(), 2000);

    // 6. Direct DB-layer slot limit check (no validate callback) rejects when bag is at 80/80.
    await assert.rejects(
        Database.transferPlayerWarehouseBatch(charId, account, [
            { id: whShieldA, selfId: 627, amount: 1, stackable: false }
        ], 'withdraw'),
        /warehouse_inventory_full/,
        'SQLite transaction must independently enforce inventory slot capacity'
    );
    await assert.rejects(
        Database.transferPlayerWarehouseBatch(charId, account, [
            { id: whVarnish, selfId: 1865, amount: 2, stackable: true }
        ], 'withdraw'),
        /warehouse_inventory_full/
    );

    // 7. Dwarf (race=4) + Expand Inventory (skill 1372 lv 2 -> 112 slots).
    const dwarfAccount = 'headless_acct2';
    await Database.createAccount(dwarfAccount, 'test-only');
    const dwarfId = Number((await Database.createCharacter(dwarfAccount, {
        name: 'headless_char2', race: 4, classId: 53, maxHp: 100, maxMp: 100,
        sex: 0, face: 0, hair: 0, hairColor: 0, locX: 0, locY: 0, locZ: 0
    })).insertId);
    await insertInventoryShields(dwarfId, 100);
    const dwarfShield1 = await insertAccountStock(dwarfAccount, 627, 1);
    const dwarfShield2 = await insertAccountStock(dwarfAccount, 627, 1);
    const dwarfSession = makeSession({ id: dwarfId, accountId: dwarfAccount, race: 4, expandLevel: 0, maxLoad: 500000 });
    await reloadBackpack(dwarfSession);

    dwarfSession.sent.length = 0;
    await Request.warehouseWithdraw(dwarfSession, withdrawPacket([{ objectId: dwarfShield1, amount: 1 }]));
    assert.deepEqual(systemMessageIds(dwarfSession.sent), [129], 'base dwarf inventory caps at 100 slots');

    await Database.execute([
        'INSERT INTO skills (selfId, name, passive, level, characterId) VALUES (1372, ?, 1, 2, ?)',
        ['Expand Inventory', dwarfId]
    ]);
    dwarfSession.actor.expandLevel = 2; // 100 + 12 = 112
    await insertInventoryShields(dwarfId, 11); // now 111/112
    await reloadBackpack(dwarfSession);

    dwarfSession.sent.length = 0;
    await Request.warehouseWithdraw(dwarfSession, withdrawPacket([{ objectId: dwarfShield1, amount: 1 }]));
    assert.deepEqual(systemMessageIds(dwarfSession.sent), [], 'Expand Inventory lv2 allows slot 112 for dwarf');
    assert.equal((await Database.fetchItems(dwarfId)).length, 112);

    dwarfSession.sent.length = 0;
    await Request.warehouseWithdraw(dwarfSession, withdrawPacket([{ objectId: dwarfShield2, amount: 1 }]));
    assert.deepEqual(systemMessageIds(dwarfSession.sent), [129], 'slot 113 rejected for dwarf with Expand Inventory lv2');
    assert.equal((await Database.fetchItems(dwarfId)).length, 112);

    // 8. Weight limits, weightless Adena while overloaded, and batch weight atomicity.
    const weightAccount = 'headless_acct3';
    await Database.createAccount(weightAccount, 'test-only');
    const weightId = Number((await Database.createCharacter(weightAccount, {
        name: 'headless_char3', race: 0, classId: 0, maxHp: 100, maxMp: 100,
        sex: 0, face: 0, hair: 0, hairColor: 0, locX: 0, locY: 0, locZ: 0
    })).insertId);
    await Database.setItem(weightId, { selfId: 57, name: 'Adena', amount: 2000000000, enchant: 0, equipped: false, slot: 0 });
    const wShield1 = await insertAccountStock(weightAccount, 627, 1);
    const wShield2 = await insertAccountStock(weightAccount, 627, 1);
    const wStems = await insertAccountStock(weightAccount, 1864, 1000);
    const wAdena = await insertAccountStock(weightAccount, 57, 500000000);
    const weightSession = makeSession({ id: weightId, accountId: weightAccount, race: 0, maxLoad: 2000 });
    await reloadBackpack(weightSession);

    // Two shields = 2700 > 2000 -> rejected with 422, zero partial withdrawal!
    weightSession.sent.length = 0;
    await Request.warehouseWithdraw(weightSession, withdrawPacket([
        { objectId: wShield1, amount: 1 },
        { objectId: wShield2, amount: 1 }
    ]));
    assert.deepEqual(systemMessageIds(weightSession.sent), [422], 'weight overflow must send C4 SystemMessage 422');
    assert.equal(hasActionFailed(weightSession.sent), true);
    assert.equal((await Database.fetchItems(weightId)).length, 1, 'weight-rejected batch must withdraw zero items');

    // One shield (1350) + 650 Stems (650) = 2000 === maxLoad -> exact boundary passes!
    weightSession.sent.length = 0;
    await Request.warehouseWithdraw(weightSession, withdrawPacket([
        { objectId: wShield1, amount: 1 },
        { objectId: wStems, amount: 650 }
    ]));
    assert.deepEqual(systemMessageIds(weightSession.sent), []);
    assert.equal((await Database.fetchItems(weightId)).length, 3);

    // Even 1 more Stem (2001 > 2000) fails with 422.
    weightSession.sent.length = 0;
    await Request.warehouseWithdraw(weightSession, withdrawPacket([{ objectId: wStems, amount: 1 }]));
    assert.deepEqual(systemMessageIds(weightSession.sent), [422]);

    // Lower maxLoad below current load (already overloaded: 2000 > 1000): weightless Adena STILL succeeds!
    weightSession.actor.maxLoad = 1000;
    weightSession.sent.length = 0;
    await Request.warehouseWithdraw(weightSession, withdrawPacket([{ objectId: wAdena, amount: 1000 }]));
    assert.deepEqual(systemMessageIds(weightSession.sent), [], 'weightless Adena must remain withdrawable while overloaded');
    assert.equal((await Database.fetchItems(weightId)).find((row) => row.selfId === 57).amount, 2000001000);

    // Int32 stack overflow on personal warehouse withdrawal: 2,000,001,000 + 200,000,000 > 0x7fffffff.
    weightSession.sent.length = 0;
    await Request.warehouseWithdraw(weightSession, withdrawPacket([{ objectId: wAdena, amount: 200000000 }]));
    assert.deepEqual(systemMessageIds(weightSession.sent), []);
    assert.equal(hasActionFailed(weightSession.sent), true);
    assert.equal((await Database.fetchItems(weightId)).find((row) => row.selfId === 57).amount, 2000001000);

    // Exact Int32 boundary succeeds.
    const toMax = MAX_INT32 - 2000001000;
    weightSession.sent.length = 0;
    await Request.warehouseWithdraw(weightSession, withdrawPacket([{ objectId: wAdena, amount: toMax }]));
    assert.equal(hasActionFailed(weightSession.sent), false);
    assert.equal((await Database.fetchItems(weightId)).find((row) => row.selfId === 57).amount, MAX_INT32);

    // 9. Concurrent slot & weight race: two simultaneous 0x32 requests for DIFFERENT items cannot both pass!
    const raceAccount = 'headless_acct4';
    await Database.createAccount(raceAccount, 'test-only');
    const raceId = Number((await Database.createCharacter(raceAccount, {
        name: 'headless_char4', race: 0, classId: 0, maxHp: 100, maxMp: 100,
        sex: 0, face: 0, hair: 0, hairColor: 0, locX: 0, locY: 0, locZ: 0
    })).insertId);
    await insertInventoryShields(raceId, 79);
    const raceShield1 = await insertAccountStock(raceAccount, 627, 1);
    const raceShield2 = await insertAccountStock(raceAccount, 627, 1);
    const raceSession = makeSession({ id: raceId, accountId: raceAccount, race: 0, maxLoad: 500000 });
    await reloadBackpack(raceSession);

    await Promise.all([
        Request.warehouseWithdraw(raceSession, withdrawPacket([{ objectId: raceShield1, amount: 1 }])),
        Request.warehouseWithdraw(raceSession, withdrawPacket([{ objectId: raceShield2, amount: 1 }]))
    ]);
    assert.equal((await Database.fetchItems(raceId)).length, 80, 'concurrent withdrawals cannot exceed slot cap');
    assert.equal((await Database.fetchPlayerWarehouseItems(raceId, raceAccount)).length, 1);
    assert.deepEqual(systemMessageIds(raceSession.sent), [129]);

    // Concurrent weight race: 0 current load, maxLoad=2000, two 1350-weight shields simultaneously.
    const wRaceAccount = 'headless_acct5';
    await Database.createAccount(wRaceAccount, 'test-only');
    const wRaceId = Number((await Database.createCharacter(wRaceAccount, {
        name: 'headless_char5', race: 0, classId: 0, maxHp: 100, maxMp: 100,
        sex: 0, face: 0, hair: 0, hairColor: 0, locX: 0, locY: 0, locZ: 0
    })).insertId);
    const wrShield1 = await insertAccountStock(wRaceAccount, 627, 1);
    const wrShield2 = await insertAccountStock(wRaceAccount, 627, 1);
    const wRaceSession = makeSession({ id: wRaceId, accountId: wRaceAccount, race: 0, maxLoad: 2000 });
    await reloadBackpack(wRaceSession);

    await Promise.all([
        Request.warehouseWithdraw(wRaceSession, withdrawPacket([{ objectId: wrShield1, amount: 1 }])),
        Request.warehouseWithdraw(wRaceSession, withdrawPacket([{ objectId: wrShield2, amount: 1 }]))
    ]);
    assert.equal((await Database.fetchItems(wRaceId)).length, 1, 'concurrent withdrawals cannot exceed weight cap');
    assert.equal((await Database.fetchPlayerWarehouseItems(wRaceId, wRaceAccount)).length, 1);
    assert.deepEqual(systemMessageIds(wRaceSession.sent), [422]);

    // 10. Malformed / adversarial 0x32 packets and bad inputs.
    const badPackets = [
        null,
        Buffer.from([0x32, 0x00]),
        (() => { const b = Buffer.alloc(5); b[0] = 0x32; b.writeInt32LE(-1, 1); return b; })(),
        (() => { const b = Buffer.alloc(5); b[0] = 0x32; b.writeInt32LE(101, 1); return b; })(),
        withdrawPacket([{ objectId: 0, amount: 1 }]),
        withdrawPacket([{ objectId: -5, amount: 1 }]),
        withdrawPacket([{ objectId: wrShield1, amount: 0 }]),
        withdrawPacket([{ objectId: wrShield1, amount: -10 }]),
        withdrawPacket([{ objectId: wrShield1, amount: 1 }, { objectId: wrShield1, amount: 1 }])
    ];
    for (const bad of badPackets) {
        wRaceSession.sent.length = 0;
        await Request.warehouseWithdraw(wRaceSession, bad);
        assert.equal(hasActionFailed(wRaceSession.sent), true, 'malformed withdrawal packet must send ActionFailed');
        assert.deepEqual(systemMessageIds(wRaceSession.sent), []);
    }
    assert.equal((await Database.fetchItems(wRaceId)).length, 1);

    // Non-stackable amount > 1 rejected at DB level too.
    const legacyId = await insertAccountStock(wRaceAccount, 627, 2);
    await assert.rejects(
        Database.transferPlayerWarehouseBatch(wRaceId, wRaceAccount, [
            { id: legacyId, selfId: 627, amount: 2, stackable: false }
        ], 'withdraw'),
        /invalid player warehouse transfer/
    );
    await assert.rejects(
        async () => Database.transferPlayerWarehouseBatch(wRaceId, wRaceAccount, [
            { id: legacyId, selfId: 627, amount: MAX_INT32 + 1, stackable: true }
        ], 'withdraw'),
        /invalid player warehouse transfer/
    );

    // 11. Authoritative template mass overrides spoofed caller mass=0 in direct DB calls.
    const heavyWhId = await insertAccountStock(wRaceAccount, 627, 1);
    await assert.rejects(
        Database.transferPlayerWarehouseBatch(wRaceId, wRaceAccount, [
            { id: heavyWhId, selfId: 627, amount: 1, stackable: false, mass: 0 }
        ], 'withdraw', null, { maxLoad: 1000 }),
        /warehouse_weight_limit/,
        'SQLite capacity check must use authoritative template mass, not spoofed caller mass=0'
    );

    // 12. Enchanted stackables, petData stackability guard, and amount=0 DB rows in personal warehouse!
    const edgeAccount = 'headless_acct6';
    await Database.createAccount(edgeAccount, 'test-only');
    const edgeId = Number((await Database.createCharacter(edgeAccount, {
        name: 'headless_char6', race: 0, classId: 0, maxHp: 100, maxMp: 100,
        sex: 0, face: 0, hair: 0, hairColor: 0, locX: 0, locY: 0, locZ: 0
    })).insertId);
    await Database.setItem(edgeId, { selfId: 1864, name: 'Stem', amount: 10, enchant: 1, equipped: false, slot: 0 });
    await insertInventoryShields(edgeId, 79); // 80/80 slots
    // Insert a zero-amount row for Varnish (1865) to prove it neither consumes a slot nor acts as a merge target.
    await Database.execute([
        'INSERT INTO items (selfId, name, amount, enchant, equipped, slot, characterId) VALUES (1865, ?, 0, 0, 0, 0, ?)',
        ['Varnish', edgeId]
    ]);
    const whStemEnch1 = await insertAccountStock(edgeAccount, 1864, 5, 1);
    const whStemEnch0 = await insertAccountStock(edgeAccount, 1864, 5, 0);
    const whPetCollar = await insertAccountStock(edgeAccount, 2375, 1, 0, JSON.stringify({ name: 'HeadlessWolf', level: 15 }));
    const whZeroTargetVarnish = await insertAccountStock(edgeAccount, 1865, 3, 0);

    const edgeSession = makeSession({ id: edgeId, accountId: edgeAccount, race: 0, maxLoad: 500000 });
    await reloadBackpack(edgeSession);

    // Matching enchanted stack (1864, enchant=1) at 80/80 succeeds and invokes statusUpdateVitals!
    edgeSession.sent.length = 0;
    edgeSession.actor.vitalsUpdates = 0;
    await Request.warehouseWithdraw(edgeSession, withdrawPacket([{ objectId: whStemEnch1, amount: 5 }]));
    assert.deepEqual(systemMessageIds(edgeSession.sent), [], 'matching enchanted stackable at 80/80 must succeed');
    assert.equal(edgeSession.actor.vitalsUpdates, 1, 'successful withdrawal refreshes actor vitals/load');
    assert.equal((await Database.fetchItems(edgeId)).find((row) => row.selfId === 1864 && row.enchant === 1).amount, 15);

    // Mismatched enchant (1864, enchant=0) at 80/80 rejects with 129 (both packet AND direct DB call)!
    edgeSession.sent.length = 0;
    edgeSession.actor.vitalsUpdates = 0;
    await Request.warehouseWithdraw(edgeSession, withdrawPacket([{ objectId: whStemEnch0, amount: 2 }]));
    assert.deepEqual(systemMessageIds(edgeSession.sent), [129], 'mismatched enchant at 80/80 must reject with 129');
    assert.equal(edgeSession.actor.vitalsUpdates, 0, 'rejected withdrawal must not refresh vitals');
    await assert.rejects(
        Database.transferPlayerWarehouseBatch(edgeId, edgeAccount, [
            { id: whStemEnch0, selfId: 1864, amount: 2, stackable: true }
        ], 'withdraw'),
        /warehouse_inventory_full/,
        'direct DB withdrawal must respect source.enchant and not match enchant=1 stack'
    );

    // Zero-amount row in SQLite must NOT allow merging Varnish at 80/80.
    await assert.rejects(
        Database.transferPlayerWarehouseBatch(edgeId, edgeAccount, [
            { id: whZeroTargetVarnish, selfId: 1865, amount: 2, stackable: true }
        ], 'withdraw'),
        /warehouse_inventory_full/
    );

    // Pet collar with spoofed stackable:true at 80/80 must STILL fail slot check in DB!
    await Database.execute(['DELETE FROM items WHERE id = (SELECT id FROM items WHERE characterId = ? AND selfId = 627 LIMIT 1)', [edgeId]]);
    await Database.setItem(edgeId, { selfId: 2375, name: 'Wolf Collar', amount: 1, enchant: 0, equipped: false, slot: 0 }); // 80/80 with non-pet 2375
    await assert.rejects(
        Database.transferPlayerWarehouseBatch(edgeId, edgeAccount, [
            { id: whPetCollar, selfId: 2375, amount: 1, stackable: true }
        ], 'withdraw'),
        /warehouse_inventory_full/,
        'petData row must never merge even if caller passes stackable:true'
    );

    // 13. Mid-async window switch & weight buff expiry during withCharacterFlush!
    await Database.execute(['DELETE FROM items WHERE id = (SELECT id FROM items WHERE characterId = ? AND selfId = 627 LIMIT 1)', [edgeId]]);
    await reloadBackpack(edgeSession); // now 79 active items (+ 1 zero-amount row ignored by SQLite)
    const whAsyncShield = await insertAccountStock(edgeAccount, 627, 1);

    // Window switches from personal withdraw to deposit during withCharacterFlush -> rejected, zero DB change.
    Database.registerCharacterWriteFlush(async () => {
        edgeSession.activeWarehouse = { type: 'personal', mode: 'deposit' };
    });
    try {
        edgeSession.sent.length = 0;
        await Request.warehouseWithdraw(edgeSession, withdrawPacket([{ objectId: whAsyncShield, amount: 1 }]));
        assert.equal(hasActionFailed(edgeSession.sent), true, 'mid-async window switch must reject withdrawal');
        assert.equal(edgeSession.sent.some((packet) => packet[0] === 0x42), false, 'switched window must not receive withdrawal list');
        assert.equal((await Database.fetchItems(edgeId)).filter((row) => row.amount > 0).length, 79);
    } finally {
        Database.registerCharacterWriteFlush(CharacterWriteQueue.flushCharacter);
        edgeSession.activeWarehouse = { type: 'personal', mode: 'withdraw' };
    }

    // Weight buff expires during withCharacterFlush (maxLoad drops from 500000 to 1000) -> rejected with 422!
    Database.registerCharacterWriteFlush(async () => {
        edgeSession.actor.maxLoad = 1000;
    });
    try {
        edgeSession.sent.length = 0;
        await Request.warehouseWithdraw(edgeSession, withdrawPacket([{ objectId: whAsyncShield, amount: 1 }]));
        assert.deepEqual(systemMessageIds(edgeSession.sent), [422], 'weight buff expiry mid-async must reject with 422');
        assert.equal((await Database.fetchItems(edgeId)).filter((row) => row.amount > 0).length, 79);
    } finally {
        Database.registerCharacterWriteFlush(CharacterWriteQueue.flushCharacter);
        edgeSession.actor.maxLoad = 500000;
    }
}

async function testNonPlayerPersonalWarehouseLimits() {
    const botAccount = 'bot_headless_1';
    await Database.createAccount(botAccount, 'test-only');
    const botId = Number((await Database.createCharacter(botAccount, {
        name: 'headless_bot1', race: 0, classId: 0, maxHp: 100, maxMp: 100,
        sex: 0, face: 0, hair: 0, hairColor: 0, locX: 0, locY: 0, locZ: 0
    })).insertId);
    await Database.setItem(botId, { selfId: 57, name: 'Adena', amount: 2000000000, enchant: 0, equipped: false, slot: 0 });
    await insertInventoryShields(botId, 78); // 79/80 slots
    const stored1 = Number((await Database.setWarehouseItem(botId, { selfId: 627, name: 'Aspis', amount: 1, enchant: 0 })).insertId);
    const stored2 = Number((await Database.setWarehouseItem(botId, { selfId: 627, name: 'Aspis', amount: 1, enchant: 0 })).insertId);
    const storedAdena = Number((await Database.setWarehouseItem(botId, { selfId: 57, name: 'Adena', amount: 500000000, enchant: 0 })).insertId);

    const botSession = makeSession({ id: botId, accountId: botAccount, race: 0, maxLoad: 500000 });
    await reloadBackpack(botSession);

    // 2 shields on 79/80 -> fails atomically with ZERO partial transfer.
    await assert.rejects(
        PersonalWarehouse.withdraw(botSession, [
            { objectId: stored1, amount: 1 },
            { objectId: stored2, amount: 1 }
        ]),
        /warehouse_inventory_full/
    );
    assert.equal((await Database.fetchWarehouseItems(botId)).length, 3, 'non-player batch slot rejection must not partially withdraw');
    assert.equal((await Database.fetchItems(botId)).length, 79);

    // Weight check on non-player path.
    botSession.actor.maxLoad = 1000;
    await assert.rejects(
        PersonalWarehouse.withdraw(botSession, [{ objectId: stored1, amount: 1 }]),
        /warehouse_weight_limit/
    );
    assert.equal((await Database.fetchWarehouseItems(botId)).length, 3);

    // Int32 stack overflow on non-player path (both batch & single transfer).
    await assert.rejects(
        PersonalWarehouse.withdraw(botSession, [{ objectId: storedAdena, amount: 500000000 }]),
        /warehouse amount overflow/
    );
    await assert.rejects(
        Database.transferWarehouseToInventory(botId, { id: storedAdena, selfId: 57, name: 'Adena', amount: 500000000, stackable: true }),
        /warehouse amount overflow/
    );

    // Mid-batch failure atomicity on non-player batch: line 1 valid, line 2 deleted concurrently -> line 1 rolls back!
    botSession.actor.maxLoad = 500000;
    await Database.execute(['DELETE FROM items WHERE id = (SELECT id FROM items WHERE characterId = ? AND selfId = 627 LIMIT 1)', [botId]]);
    await reloadBackpack(botSession); // 78/80 so 2 lines would fit
    Database.registerCharacterWriteFlush(async () => {
        await Database.execute(['DELETE FROM warehouse_items WHERE id = ?', [stored2]]);
    });
    try {
        await assert.rejects(
            PersonalWarehouse.withdraw(botSession, [
                { objectId: stored1, amount: 1 },
                { objectId: stored2, amount: 1 }
            ]),
            /warehouse item changed/,
            'stale second line must roll back first line on non-player batch withdrawal'
        );
        assert.equal((await Database.fetchItems(botId)).length, 78, 'rolled-back non-player batch must withdraw zero items');
        assert.equal(botSession.actor.backpack.fetchItems().length, 78);
        assert((await Database.fetchWarehouseItems(botId)).some((row) => row.id === stored1), 'first warehouse item must remain stored');
    } finally {
        Database.registerCharacterWriteFlush(CharacterWriteQueue.flushCharacter);
    }

    // Concurrent slot race on non-player PersonalWarehouse.withdraw at 79/80 -> strictly 1 wins, 1 rejects!
    const storedRaceA = Number((await Database.setWarehouseItem(botId, { selfId: 627, name: 'Aspis', amount: 1, enchant: 0 })).insertId);
    const storedRaceB = Number((await Database.setWarehouseItem(botId, { selfId: 627, name: 'Aspis', amount: 1, enchant: 0 })).insertId);
    await insertInventoryShields(botId, 1); // now 79/80
    await reloadBackpack(botSession);
    const raceResults = await Promise.allSettled([
        PersonalWarehouse.withdraw(botSession, [{ objectId: storedRaceA, amount: 1 }]),
        PersonalWarehouse.withdraw(botSession, [{ objectId: storedRaceB, amount: 1 }])
    ]);
    assert.equal(raceResults.filter((r) => r.status === 'fulfilled').length, 1, 'exactly one concurrent non-player withdrawal succeeds');
    assert.equal(raceResults.filter((r) => r.status === 'rejected' && /warehouse_inventory_full/.test(r.reason?.message)).length, 1);
    assert.equal((await Database.fetchItems(botId)).length, 80, 'concurrent non-player withdrawals cannot exceed 80 slots');

    // Concurrent weight race on non-player PersonalWarehouse.withdraw!
    const botWeightAccount = 'bot_headless_2';
    await Database.createAccount(botWeightAccount, 'test-only');
    const botWeightId = Number((await Database.createCharacter(botWeightAccount, {
        name: 'headless_bot2', race: 0, classId: 0, maxHp: 100, maxMp: 100,
        sex: 0, face: 0, hair: 0, hairColor: 0, locX: 0, locY: 0, locZ: 0
    })).insertId);
    const bw1 = Number((await Database.setWarehouseItem(botWeightId, { selfId: 627, name: 'Aspis', amount: 1, enchant: 0 })).insertId);
    const bw2 = Number((await Database.setWarehouseItem(botWeightId, { selfId: 627, name: 'Aspis', amount: 1, enchant: 0 })).insertId);
    const bwSession = makeSession({ id: botWeightId, accountId: botWeightAccount, race: 0, maxLoad: 2000 });
    await reloadBackpack(bwSession);
    const wRaceResults = await Promise.allSettled([
        PersonalWarehouse.withdraw(bwSession, [{ objectId: bw1, amount: 1 }]),
        PersonalWarehouse.withdraw(bwSession, [{ objectId: bw2, amount: 1 }])
    ]);
    assert.equal(wRaceResults.filter((r) => r.status === 'fulfilled').length, 1);
    assert.equal(wRaceResults.filter((r) => r.status === 'rejected' && /warehouse_weight_limit/.test(r.reason?.message)).length, 1);
    assert.equal((await Database.fetchItems(botWeightId)).length, 1);
}

async function testClanWarehouseLimits() {
    const leaderAccount = 'headless_clan_1';
    await Database.createAccount(leaderAccount, 'test-only');
    const leaderId = Number((await Database.createCharacter(leaderAccount, {
        name: 'headless_ldr1', race: 0, classId: 4, maxHp: 500, maxMp: 250,
        sex: 0, face: 0, hair: 0, hairColor: 0, locX: 0, locY: 0, locZ: 0
    })).insertId);
    const clanId = Number((await Database.execute([
        'INSERT INTO clans (name, level, leaderId) VALUES (?, 3, ?)',
        ['headless-clan-1', leaderId]
    ])).insertId);
    await Database.execute(['UPDATE characters SET clanId = ?, clanPrivileges = 2047 WHERE id = ?', [clanId, leaderId]]);
    await ClanService.init();

    await Database.setItem(leaderId, { selfId: 57, name: 'Adena', amount: 2000000000, enchant: 0, equipped: false, slot: 0 });
    await insertInventoryShields(leaderId, 78); // 79/80 slots

    const cwShield1 = await insertClanStock(clanId, 627, 1);
    const cwShield2 = await insertClanStock(clanId, 627, 1);
    const cwStem1 = await insertClanStock(clanId, 1864, 4);
    const cwStem2 = await insertClanStock(clanId, 1864, 6);
    const cwVarnish = await insertClanStock(clanId, 1865, 5);
    const cwAdena = await insertClanStock(clanId, 57, 500000000);
    const cwReserved = await insertClanStock(clanId, 1865, 5, { reservedAmount: 5 });

    const session = makeSession({
        id: leaderId,
        accountId: leaderAccount,
        race: 0,
        maxLoad: 500000,
        clanId,
        clanPrivileges: 2047,
        warehouseType: 'clan'
    });
    await reloadBackpack(session);
    assert.equal(session.actor.backpack.fetchItems().length, 79);

    const ledgerCount = async () => Number((await Database.execute([
        'SELECT COUNT(*) AS total FROM clan_warehouse_ledger WHERE clanId = ?', [clanId]
    ]))[0].total);

    // 1. Slot limit exceeded by 2 non-stackables at 79/80 -> 129 + ActionFailed + ZERO partial withdrawal.
    session.sent.length = 0;
    await Request.warehouseWithdraw(session, withdrawPacket([
        { objectId: cwShield1, amount: 1 },
        { objectId: cwShield2, amount: 1 }
    ]));
    assert.deepEqual(systemMessageIds(session.sent), [129], 'clan slot overflow must send C4 SystemMessage 129');
    assert.equal(hasActionFailed(session.sent), true);
    assert.equal((await Database.fetchItems(leaderId)).length, 79);
    assert.equal(await ledgerCount(), 0, 'rejected clan withdrawal must write zero ledger entries');

    // 2. Weight limit exceeded by batch -> 422 + ActionFailed + ZERO partial withdrawal.
    session.actor.maxLoad = 100000; // current load is 78 * 1350 = 105300 (already overloaded!)
    session.sent.length = 0;
    await Request.warehouseWithdraw(session, withdrawPacket([{ objectId: cwShield1, amount: 1 }]));
    assert.deepEqual(systemMessageIds(session.sent), [422], 'clan weight overflow must send C4 SystemMessage 422');
    assert.equal(hasActionFailed(session.sent), true);
    assert.equal((await Database.fetchItems(leaderId)).length, 79);
    assert.equal(await ledgerCount(), 0);

    // 3. While overloaded (105300 > 100000), weightless Adena succeeds if within Int32, but fails on Int32 overflow!
    session.sent.length = 0;
    await Request.warehouseWithdraw(session, withdrawPacket([{ objectId: cwAdena, amount: 500000000 }]));
    assert.equal(hasActionFailed(session.sent), true, 'clan stack Int32 overflow must be rejected');
    assert.deepEqual(systemMessageIds(session.sent), []);
    assert.equal((await Database.fetchItems(leaderId)).find((row) => row.selfId === 57).amount, 2000000000);
    assert.equal(await ledgerCount(), 0);

    // Direct DB call also rejects clan Int32 overflow!
    await assert.rejects(
        Database.transferClanWarehouseToPlayerInventory({
            clanId, characterId: leaderId,
            item: { id: cwAdena, selfId: 57, name: 'Adena', stackable: true },
            amount: 200000000,
            resolveKey: 'test:clan:overflow'
        }),
        /warehouse amount overflow/
    );

    // Exact Int32 boundary succeeds while overloaded!
    const exactAdena = MAX_INT32 - 2000000000;
    session.sent.length = 0;
    await Request.warehouseWithdraw(session, withdrawPacket([{ objectId: cwAdena, amount: exactAdena }]));
    assert.equal(hasActionFailed(session.sent), false);
    assert.equal((await Database.fetchItems(leaderId)).find((row) => row.selfId === 57).amount, MAX_INT32);
    assert.equal(session.actor.backpack.fetchTotalAdena(), MAX_INT32);

    // 4. Two separate Stem rows in clan warehouse withdrawn in ONE batch at 79/80 -> uses 1 slot -> succeeds (80/80)!
    session.actor.maxLoad = 500000;
    session.sent.length = 0;
    await Request.warehouseWithdraw(session, withdrawPacket([
        { objectId: cwStem1, amount: 4 },
        { objectId: cwStem2, amount: 6 }
    ]));
    assert.equal(hasActionFailed(session.sent), false);
    assert.equal((await Database.fetchItems(leaderId)).length, 80);
    assert.equal((await Database.fetchItems(leaderId)).find((row) => row.selfId === 1864).amount, 10);
    assert.equal(session.actor.backpack.fetchItems().find((entry) => entry.fetchSelfId() === 1864).fetchAmount(), 10);

    // 5. At 80/80, withdrawing Varnish (new stackable) fails with 129; direct DB call also rejects.
    session.sent.length = 0;
    await Request.warehouseWithdraw(session, withdrawPacket([{ objectId: cwVarnish, amount: 2 }]));
    assert.deepEqual(systemMessageIds(session.sent), [129]);
    assert.equal(hasActionFailed(session.sent), true);

    await assert.rejects(
        Database.transferClanWarehouseToPlayerInventory({
            clanId, characterId: leaderId,
            item: { id: cwVarnish, selfId: 1865, name: 'Varnish', stackable: true },
            amount: 1,
            resolveKey: 'test:clan:full'
        }),
        /warehouse_inventory_full/
    );

    // 6. Batch atomicity when line 2 is reserved/stale in DB: line 1 must NOT be withdrawn.
    const ledgerBeforeAtomic = await ledgerCount();
    await Database.execute(['DELETE FROM items WHERE id = (SELECT id FROM items WHERE characterId = ? AND selfId = 627 LIMIT 1)', [leaderId]]);
    await reloadBackpack(session);
    assert.equal(session.actor.backpack.fetchItems().length, 79);

    await assert.rejects(
        Database.transferClanWarehouseBatchToPlayerInventory({
            clanId,
            characterId: leaderId,
            transfers: [
                { item: { id: cwShield1, selfId: 627, name: 'Aspis', stackable: false }, amount: 1, resolveKey: 'test:atomic:1' },
                { item: { id: cwReserved, selfId: 1865, name: 'Varnish', stackable: true }, amount: 1, resolveKey: 'test:atomic:2' }
            ]
        }),
        /changed or is reserved/
    );
    assert.equal((await Database.fetchItems(leaderId)).length, 79, 'failed batch line 2 must roll back line 1');
    assert.equal(await ledgerCount(), ledgerBeforeAtomic, 'rolled-back clan batch must leave zero ledger entries');

    // 7. Strict stackable boolean & validation on direct DB call:
    // Omitting item.stackable defaults to non-stackable (does NOT merge into existing shield row!).
    const shieldsBefore = (await Database.fetchItems(leaderId)).filter((row) => row.selfId === 627).length;
    await Database.transferClanWarehouseToPlayerInventory({
        clanId, characterId: leaderId,
        item: { id: cwShield1, selfId: 627, name: 'Aspis' },
        amount: 1,
        resolveKey: 'test:clan:strict-nonstack'
    });
    const shieldsAfter = (await Database.fetchItems(leaderId)).filter((row) => row.selfId === 627);
    assert.equal(shieldsAfter.length, shieldsBefore + 1, 'omitted stackable must insert a separate row, never merge');
    assert(shieldsAfter.every((row) => row.amount === 1));

    // Reject float amount, >MAX_INT32, non-stackable amount > 1, duplicate warehouseItemId.
    const cwLegacyShield = await insertClanStock(clanId, 627, 2);
    for (const bad of [
        { item: { id: cwVarnish, selfId: 1865, stackable: true }, amount: 1.5, resolveKey: 'bad:float' },
        { item: { id: cwVarnish, selfId: 1865, stackable: true }, amount: MAX_INT32 + 1, resolveKey: 'bad:max' },
        { item: { id: cwVarnish, selfId: 1865, stackable: true }, amount: 0, resolveKey: 'bad:zero' },
        { item: { id: cwLegacyShield, selfId: 627, stackable: false }, amount: 2, resolveKey: 'bad:nonstack2' }
    ]) {
        await assert.rejects(
            Database.transferClanWarehouseToPlayerInventory({ clanId, characterId: leaderId, ...bad }),
            /invalid clan warehouse withdrawal/
        );
    }
    await assert.rejects(
        Database.transferClanWarehouseBatchToPlayerInventory({
            clanId,
            characterId: leaderId,
            transfers: [
                { item: { id: cwVarnish, selfId: 1865, stackable: true }, amount: 1, resolveKey: 'dup:1' },
                { item: { id: cwVarnish, selfId: 1865, stackable: true }, amount: 1, resolveKey: 'dup:2' }
            ]
        }),
        /invalid clan warehouse withdrawal/
    );

    // 8. Empty clan withdrawal batch is a safe no-op returning current stock, while direct ClanWarehouse.withdraw enforces limits.
    const listedEmpty = await ClanWarehouse.withdraw(session, []);
    assert(Array.isArray(listedEmpty));
    await assert.rejects(
        ClanWarehouse.withdraw(session, [{ objectId: cwVarnish, amount: 1 }]),
        /warehouse_inventory_full/
    );

    // 9. Concurrent clan withdrawal race at 79/80 slots: exactly one wins, one gets 129.
    await Database.execute(['DELETE FROM items WHERE id = (SELECT id FROM items WHERE characterId = ? AND selfId = 627 LIMIT 1)', [leaderId]]);
    await reloadBackpack(session);
    assert.equal(session.actor.backpack.fetchItems().length, 79);
    const cwRace1 = await insertClanStock(clanId, 627, 1);
    const cwRace2 = await insertClanStock(clanId, 627, 1);
    session.sent.length = 0;

    await Promise.all([
        Request.warehouseWithdraw(session, withdrawPacket([{ objectId: cwRace1, amount: 1 }])),
        Request.warehouseWithdraw(session, withdrawPacket([{ objectId: cwRace2, amount: 1 }]))
    ]);
    assert.equal((await Database.fetchItems(leaderId)).length, 80, 'concurrent clan withdrawals cannot exceed slot cap');
    assert.deepEqual(systemMessageIds(session.sent), [129]);

    // 10. Enchanted stackables, petData, template mass override, and concurrent weight race in clan warehouse!
    const cwStemEnch1 = await insertClanStock(clanId, 1864, 5, { enchant: 1 });
    const cwPetCollar = await insertClanStock(clanId, 2375, 1, { petData: JSON.stringify({ name: 'ClanWolf', level: 25 }) });
    // Leader is at 80/80 with Stem enchant=0 -> withdrawing Stem enchant=1 must reject with 129 (both packet and DB).
    session.sent.length = 0;
    await Request.warehouseWithdraw(session, withdrawPacket([{ objectId: cwStemEnch1, amount: 3 }]));
    assert.deepEqual(systemMessageIds(session.sent), [129]);
    await assert.rejects(
        Database.transferClanWarehouseToPlayerInventory({
            clanId, characterId: leaderId,
            item: { id: cwStemEnch1, selfId: 1864, stackable: true },
            amount: 3,
            resolveKey: 'test:clan:ench-mismatch'
        }),
        /warehouse_inventory_full/
    );
    // Replace Stem enchant=0 with Stem enchant=1 at 80/80 -> withdrawing Stem enchant=1 succeeds!
    await Database.execute(['UPDATE items SET enchant = 1 WHERE characterId = ? AND selfId = 1864', [leaderId]]);
    await reloadBackpack(session);
    session.sent.length = 0;
    await Request.warehouseWithdraw(session, withdrawPacket([{ objectId: cwStemEnch1, amount: 3 }]));
    assert.deepEqual(systemMessageIds(session.sent), [], 'matching enchanted stackable in clan warehouse at 80/80 must succeed');
    assert.equal((await Database.fetchItems(leaderId)).find((row) => row.selfId === 1864 && row.enchant === 1).amount, 13);

    // Pet collar with spoofed stackable:true in clan warehouse rejected at 80/80.
    await assert.rejects(
        Database.transferClanWarehouseToPlayerInventory({
            clanId, characterId: leaderId,
            item: { id: cwPetCollar, selfId: 2375, stackable: true },
            amount: 1,
            resolveKey: 'test:clan:pet-spoof'
        }),
        /warehouse_inventory_full/
    );

    // Template mass overrides spoofed caller mass=0 in clan DB call.
    const cwHeavy1 = await insertClanStock(clanId, 627, 1);
    const cwHeavy2 = await insertClanStock(clanId, 627, 1);
    await Database.execute(['DELETE FROM items WHERE characterId = ?', [leaderId]]);
    await reloadBackpack(session);
    await assert.rejects(
        Database.transferClanWarehouseToPlayerInventory({
            clanId, characterId: leaderId,
            item: { id: cwHeavy1, selfId: 627, stackable: false, mass: 0 },
            amount: 1,
            resolveKey: 'test:clan:mass-spoof',
            maxLoad: 1000
        }),
        /warehouse_weight_limit/
    );

    // Concurrent clan weight race: 0 current load, maxLoad=2000, two 1350-weight shields simultaneously!
    session.actor.maxLoad = 2000;
    session.sent.length = 0;
    await Promise.all([
        Request.warehouseWithdraw(session, withdrawPacket([{ objectId: cwHeavy1, amount: 1 }])),
        Request.warehouseWithdraw(session, withdrawPacket([{ objectId: cwHeavy2, amount: 1 }]))
    ]);
    assert.equal((await Database.fetchItems(leaderId)).length, 1, 'concurrent clan withdrawals cannot exceed weight cap');
    assert.deepEqual(systemMessageIds(session.sent), [422]);
}

async function main() {
    const originalNpc = World.npc;
    const originalItems = DataCache.items;
    DataCache.items = TEMPLATES;
    World.npc = {
        spawns: [{
            fetchId: () => 9001,
            fetchSelfId: () => 30001,
            fetchTitle: () => 'Warehouse Keeper',
            fetchLocX: () => 0,
            fetchLocY: () => 0
        }]
    };
    try {
        testPureWithdrawLimits();
        Database.init();
        await testPersonalWarehouseLimits();
        await testNonPlayerPersonalWarehouseLimits();
        await testClanWarehouseLimits();
        console.log('PASS warehouse withdrawal limits: slots, weight, Int32 stack overflow, atomicity and concurrent races');
    } finally {
        World.npc = originalNpc;
        DataCache.items = originalItems;
        await Database.close();
        fs.rmSync(isolated.directory, { recursive: true, force: true });
    }
}

main().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
