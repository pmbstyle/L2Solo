'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
require('./helpers/databaseIsolation');
const fixture = require('./helpers/isolatedSocialDatabase')('drop-item-preserve-enchant');
require('../src/Global');
fixture.assertConfigured(options.default);
process.on('exit', () => fs.rmSync(fixture.directory, { recursive: true, force: true }));

const Actor = invoke('GameServer/Actor/Actor');
const DataCache = invoke('GameServer/DataCache');
const Database = invoke('Database');
const EnchantLimits = invoke('GameServer/EnchantLimits');
const Generics = invoke(path.actor);
const Item = invoke('GameServer/Item/Item');
const PkDeathDrop = invoke('GameServer/Actor/Generics/PkDeathDrop');
const PickupItem = invoke('GameServer/World/Generics/PickupItem');
const PurchaseItem = invoke('GameServer/World/Generics/PurchaseItem');
const Request = invoke('GameServer/Network/Request');
const SpawnItem = invoke('GameServer/World/Generics/SpawnItem');
const World = invoke('GameServer/World/World');
const Native = require('./helpers/nativeMarketFixture');

DataCache.init();

const SWORD_OF_DAMASCUS = 79;
const SHORT_SWORD = 1;
const WOODEN_ARROW = 17;

function dropPacket(objectId, count, locX = 83010, locY = 148020, locZ = -3400) {
    const packet = Buffer.alloc(21);
    packet[0] = 0x12;
    packet.writeInt32LE(objectId, 1);
    packet.writeInt32LE(count, 5);
    packet.writeInt32LE(locX, 9);
    packet.writeInt32LE(locY, 13);
    packet.writeInt32LE(locZ, 17);
    return packet;
}

function parseItemsList(packet) {
    assert(Buffer.isBuffer(packet), 'ItemsList packet must be a Buffer');
    assert.equal(packet[0], 0x1b, 'ItemsList opcode must be 0x1b');
    const popup = packet.readUInt16LE(1);
    const count = packet.readUInt16LE(3);
    const entries = [];
    let offset = 5;
    for (let index = 0; index < count; index++) {
        entries.push({
            class1: packet.readUInt16LE(offset),
            objectId: packet.readInt32LE(offset + 2),
            selfId: packet.readInt32LE(offset + 6),
            amount: packet.readInt32LE(offset + 10),
            class2: packet.readUInt16LE(offset + 14),
            equipped: packet.readUInt16LE(offset + 18),
            bodyPart: packet.readInt32LE(offset + 20),
            enchant: packet.readInt16LE(offset + 24)
        });
        offset += 28;
    }
    assert(packet.length >= offset, 'ItemsList packet must contain all decoded entries');
    return { popup, entries };
}

function lastItemsList(session) {
    const packet = session.packets.findLast((entry) => entry[0] === 0x1b);
    assert(packet, 'session must receive an ItemsList (0x1b) packet');
    return parseItemsList(packet);
}

async function createSession(id, name, accountId, extras = {}) {
    const items = await Database.fetchItems(id);
    const paperdoll = Array.from({ length: 16 }, () => ({}));
    for (const row of items) {
        if (row.equipped) {
            paperdoll[row.slot] = { id: row.id, selfId: row.selfId };
            if (row.slot === 15) paperdoll[10] = { id: row.id, selfId: row.selfId };
        }
    }
    const session = {
        accountId,
        packets: [],
        observers: [],
        fetchAccountId() { return this.accountId; },
        dataSendToMe(packet) { this.packets.push(packet); },
        dataSendToOthers(packet) { this.observers.push(packet); },
        dataSendToMeAndOthers(packet) {
            this.dataSendToMe(packet);
            this.dataSendToOthers(packet);
        }
    };
    session.actor = new Actor(session, {
        ...utils.crushOb(DataCache.classTemplates.find((row) => row.classId === 1)),
        id,
        name,
        username: accountId,
        classId: 1,
        level: 40,
        exp: DataCache.experience[39],
        sp: 0,
        hp: 1000,
        mp: 500,
        sex: 0,
        locX: 83000,
        locY: 148000,
        locZ: -3400,
        head: 0,
        face: 0,
        hair: 0,
        hairColor: 0,
        title: '',
        karma: extras.karma ?? 0,
        pk: extras.pk ?? 0,
        pvp: 0,
        isGM: 0,
        isOnline: true,
        items,
        paperdoll
    });
    Generics.calculateStats(session, session.actor);
    return session;
}

async function run() {
    await Database.init();
    const previousSpawn = World.spawnItem;
    const previousUser = World.user;
    const previousItems = World.items;

    const awards = [];
    const ground = {
        items: { nextId: 710000, spawns: [], byLeader: new Map() },
        fetchVisibleUsers: (...args) => World.fetchVisibleUsers(...args),
        purchaseItem(...args) {
            const award = PurchaseItem(...args);
            awards.push(award);
            return award;
        }
    };

    async function drainAwards() {
        await Promise.all(awards.splice(0));
    }

    try {
        World.user = { sessions: [], revision: 0 };
        World.items = ground.items;
        World.spawnItem = (...args) => SpawnItem.call(ground, ...args);

        await Native.character(Database, 9501, 'headless-char-drop1', 'headless-account-drop1');
        await Native.character(Database, 9502, 'headless-char-drop2', 'headless-account-drop2');
        await Native.character(Database, 9503, 'headless-char-pk1', 'headless-account-pk1');

        // --- 1. +7 Sword of Damascus: DropItem (0x12) -> PickupItem (same actor + separate existing +0 instance + cross-actor) ---
        {
            await Database.setItem(9501, { selfId: SWORD_OF_DAMASCUS, name: 'Sword of Damascus', amount: 1, enchant: 0, equipped: false, slot: 7 });
            await Database.setItem(9501, { selfId: SWORD_OF_DAMASCUS, name: 'Sword of Damascus', amount: 1, enchant: 7, equipped: false, slot: 7 });
            await Database.setItem(9501, { selfId: SWORD_OF_DAMASCUS, name: 'Sword of Damascus', amount: 1, enchant: 7, equipped: false, slot: 7 });

            const dropper = await createSession(9501, 'headless-char-drop1', 'headless-account-drop1');
            const picker = await createSession(9502, 'headless-char-drop2', 'headless-account-drop2');

            const enchantedSwords = dropper.actor.backpack.fetchItems()
                .filter((entry) => entry.fetchSelfId() === SWORD_OF_DAMASCUS && entry.fetchEnchantLevel() === 7);
            assert.equal(enchantedSwords.length, 2);

            // Drop first +7 Sword of Damascus and pick it back up onto the same character who also holds a +0 copy.
            const firstEnchanted = enchantedSwords[0];
            dropper.packets.length = 0;
            Request.dropItem(dropper, dropPacket(firstEnchanted.fetchId(), 1));
            assert.equal(dropper.actor.backpack.fetchItemRaw(firstEnchanted.fetchId()), undefined,
                'dropped +7 weapon must leave dropper backpack');
            assert.equal(ground.items.spawns.length, 1, 'dropped +7 weapon must spawn on the ground');
            const spawnedFirst = ground.items.spawns[0];
            assert.equal(spawnedFirst.fetchSelfId(), SWORD_OF_DAMASCUS);
            assert.equal(spawnedFirst.fetchEnchantLevel(), 7, 'ground item must preserve +7 enchant');

            dropper.packets.length = 0;
            assert.equal(PickupItem.call(ground, dropper, dropper.actor, spawnedFirst), true);
            await drainAwards();
            assert.equal(ground.items.spawns.length, 0);

            const damascusEnchants = dropper.actor.backpack.fetchItems()
                .filter((entry) => entry.fetchSelfId() === SWORD_OF_DAMASCUS)
                .map((entry) => entry.fetchEnchantLevel())
                .sort((a, b) => a - b);
            assert.deepEqual(damascusEnchants, [0, 7, 7],
                'picking up dropped +7 weapon must preserve +7 and never merge with existing +0 copy');

            const wireEntries = lastItemsList(dropper).entries.filter((entry) => entry.selfId === SWORD_OF_DAMASCUS);
            assert.deepEqual(wireEntries.map((entry) => entry.enchant).sort((a, b) => a - b), [0, 7, 7],
                'ItemsList (0x1b) wire packet must encode preserved +7 enchant');

            // Drop second +7 Sword of Damascus and let another character pick it up.
            const secondEnchanted = enchantedSwords[1];
            Request.dropItem(dropper, dropPacket(secondEnchanted.fetchId(), 1));
            assert.equal(ground.items.spawns.length, 1);
            assert.equal(ground.items.spawns[0].fetchEnchantLevel(), 7);

            picker.packets.length = 0;
            assert.equal(PickupItem.call(ground, picker, picker.actor, ground.items.spawns[0]), true);
            await drainAwards();

            const transferred = picker.actor.backpack.fetchItems().find((entry) => entry.fetchSelfId() === SWORD_OF_DAMASCUS);
            assert(transferred, 'second character must receive dropped weapon');
            assert.equal(transferred.fetchEnchantLevel(), 7, 'transferred weapon must keep +7 in memory');
            assert.equal(transferred.fetchEquipped(), false, 'picked-up weapon must be unequipped');

            const pickerWire = lastItemsList(picker).entries.find((entry) => entry.objectId === transferred.fetchId());
            assert(pickerWire, 'ItemsList (0x1b) must contain the picked-up item objectId');
            assert.equal(pickerWire.enchant, 7, 'picker ItemsList (0x1b) must encode +7 enchant');
            assert.equal(pickerWire.equipped, 0);
            assert.equal(pickerWire.amount, 1);

            const persistedDropper = (await Database.fetchItems(9501))
                .filter((row) => row.selfId === SWORD_OF_DAMASCUS)
                .map((row) => row.enchant)
                .sort((a, b) => a - b);
            assert.deepEqual(persistedDropper, [0, 7], 'SQLite must persist dropper +0 and picked-up +7');
            const persistedPicker = (await Database.fetchItems(9502))
                .filter((row) => row.selfId === SWORD_OF_DAMASCUS);
            assert.equal(persistedPicker.length, 1);
            assert.equal(persistedPicker[0].enchant, 7, 'SQLite must persist picker +7 row');

            // Reopen SQLite from disk to prove durability across restart.
            await Database.close();
            Database.init();
            const reloadedDropper = (await Database.fetchItems(9501))
                .filter((row) => row.selfId === SWORD_OF_DAMASCUS)
                .map((row) => row.enchant)
                .sort((a, b) => a - b);
            assert.deepEqual(reloadedDropper, [0, 7], 'reopened SQLite must keep dropper +7');
            const reloadedPicker = (await Database.fetchItems(9502))
                .filter((row) => row.selfId === SWORD_OF_DAMASCUS);
            assert.equal(reloadedPicker.length, 1);
            assert.equal(reloadedPicker[0].enchant, 7, 'reopened SQLite must keep picker +7');
        }

        // --- 2. Dropping an EQUIPPED +5 weapon unequips it on drop AND preserves +5 on pickup ---
        {
            await Database.deleteItems(9501);
            const inserted = await Database.setItem(9501, {
                selfId: SWORD_OF_DAMASCUS,
                name: 'Sword of Damascus',
                amount: 1,
                enchant: 5,
                equipped: true,
                slot: 7
            });
            const equippedId = Number(inserted.insertId);
            const session = await createSession(9501, 'headless-char-drop1', 'headless-account-drop1');
            const wornWeapon = session.actor.backpack.fetchItemRaw(equippedId);
            assert.equal(Boolean(wornWeapon.fetchEquipped()), true);
            assert.equal(wornWeapon.fetchEnchantLevel(), 5);
            assert.equal(session.actor.backpack.fetchPaperdollId(7), equippedId);

            session.packets.length = 0;
            session.observers.length = 0;
            Request.dropItem(session, dropPacket(equippedId, 1));
            assert.equal(session.actor.backpack.fetchItemRaw(equippedId), undefined);
            assert.equal(wornWeapon.fetchEquipped(), false, 'dropped equipped weapon must be unequipped');
            assert.equal(session.actor.backpack.fetchPaperdollId(7), undefined, 'paperdoll weapon slot must be cleared on drop');
            assert(session.packets.some((packet) => packet[0] === 0x04), 'owner must receive refreshed UserInfo on equipped drop');
            assert(session.observers.some((packet) => packet[0] === 0x03), 'observers must receive CharInfo on equipped drop');
            assert.equal(ground.items.spawns.length, 1);
            assert.equal(ground.items.spawns[0].fetchEnchantLevel(), 5, 'dropped equipped weapon must keep +5 on ground');

            session.packets.length = 0;
            assert.equal(PickupItem.call(ground, session, session.actor, ground.items.spawns[0]), true);
            await drainAwards();

            const recovered = session.actor.backpack.fetchItems().find((entry) => entry.fetchSelfId() === SWORD_OF_DAMASCUS);
            assert(recovered, 'actor must recover dropped +5 weapon');
            assert.equal(recovered.fetchEnchantLevel(), 5, 'recovered weapon must keep +5 in memory');
            assert.equal(recovered.fetchEquipped(), false, 'recovered weapon must remain unequipped until re-equipped');
            const wireEntry = lastItemsList(session).entries.find((entry) => entry.objectId === recovered.fetchId());
            assert.equal(wireEntry.enchant, 5, 'ItemsList (0x1b) must encode +5 on recovered weapon');
            assert.equal(wireEntry.equipped, 0);

            await Database.close();
            Database.init();
            const persisted = await Database.fetchItems(9501);
            assert.equal(persisted.length, 1);
            assert.equal(persisted[0].selfId, SWORD_OF_DAMASCUS);
            assert.equal(persisted[0].enchant, 5, 'SQLite must persist +5 after equipped drop and pickup');
            assert.equal(persisted[0].equipped, 0);
        }

        // --- 3. +0 non-stackable item and stackable item (including corrupted stackable enchant) stay +0 ---
        {
            await Database.deleteItems(9501);
            await Database.setItem(9501, { selfId: SHORT_SWORD, name: 'Short Sword', amount: 1, enchant: 0, equipped: false, slot: 7 });
            await Database.setItem(9501, { selfId: WOODEN_ARROW, name: 'Wooden Arrow', amount: 10, enchant: 0, equipped: false, slot: 0 });
            const session = await createSession(9501, 'headless-char-drop1', 'headless-account-drop1');

            const plainSword = session.actor.backpack.fetchItemFromSelfId(SHORT_SWORD);
            Request.dropItem(session, dropPacket(plainSword.fetchId(), 1));
            assert.equal(ground.items.spawns.length, 1);
            assert.equal(ground.items.spawns[0].fetchEnchantLevel(), 0);
            assert.equal(PickupItem.call(ground, session, session.actor, ground.items.spawns[0]), true);
            await drainAwards();
            const recoveredSword = session.actor.backpack.fetchItemFromSelfId(SHORT_SWORD);
            assert.equal(recoveredSword.fetchEnchantLevel(), 0);

            // Stackable item with a corrupted in-memory enchant must always drop and pick up as +0.
            const arrows = session.actor.backpack.fetchItemFromSelfId(WOODEN_ARROW);
            arrows.model.enchant = 9;
            Request.dropItem(session, dropPacket(arrows.fetchId(), 4));
            assert.equal(arrows.fetchAmount(), 6);
            assert.equal(ground.items.spawns.length, 1);
            assert.equal(ground.items.spawns[0].fetchEnchantLevel(), 0, 'stackable ground drop must force enchant 0');
            assert.equal(PickupItem.call(ground, session, session.actor, ground.items.spawns[0]), true);
            await drainAwards();
            assert.equal(session.actor.backpack.fetchItemFromSelfId(WOODEN_ARROW).fetchAmount(), 10,
                'stackable drop must merge cleanly on pickup');

            // Dropping the full stackable pile and picking up a fresh stack still persists enchant = 0.
            Request.dropItem(session, dropPacket(arrows.fetchId(), 10));
            assert.equal(ground.items.spawns.length, 1);
            assert.equal(ground.items.spawns[0].fetchEnchantLevel(), 0);
            assert.equal(PickupItem.call(ground, session, session.actor, ground.items.spawns[0]), true);
            await drainAwards();
            const freshArrows = session.actor.backpack.fetchItemFromSelfId(WOODEN_ARROW);
            assert.equal(freshArrows.fetchAmount(), 10);
            assert.equal(freshArrows.fetchEnchantLevel(), 0);

            const rows = await Database.fetchItems(9501);
            assert.equal(rows.find((row) => row.selfId === SHORT_SWORD).enchant, 0);
            assert.equal(rows.find((row) => row.selfId === WOODEN_ARROW).enchant, 0);
        }

        // --- 4. Clamping & sanitizing invalid enchant values across DropItem, SpawnItem, PickupItem, and Database ---
        {
            await Database.deleteItems(9501);
            const session = await createSession(9501, 'headless-char-drop1', 'headless-account-drop1');
            const cases = [
                { raw: 50000, expected: EnchantLimits.MAX_ENCHANT_LEVEL },
                { raw: -5, expected: 0 },
                { raw: Number.NaN, expected: 0 },
                { raw: Infinity, expected: 0 },
                { raw: 6.9, expected: 6 }
            ];

            for (const testCase of cases) {
                const inserted = await Database.setItem(9501, {
                    selfId: SWORD_OF_DAMASCUS,
                    name: 'Sword of Damascus',
                    amount: 1,
                    enchant: 0,
                    equipped: false,
                    slot: 7
                });
                const template = DataCache.items.find((row) => row.selfId === SWORD_OF_DAMASCUS);
                const item = new Item(Number(inserted.insertId), {
                    ...utils.crushOb(template),
                    amount: 1,
                    equipped: false,
                    enchant: testCase.raw
                });
                session.actor.backpack.items.push(item);
                Item.bindInventory(session.actor.backpack);

                session.packets.length = 0;
                Request.dropItem(session, dropPacket(item.fetchId(), 1));
                assert.equal(ground.items.spawns.length, 1, `drop with raw enchant=${String(testCase.raw)} must spawn`);
                assert.equal(ground.items.spawns[0].fetchEnchantLevel(), testCase.expected,
                    `ground enchant for raw=${String(testCase.raw)} must clamp to ${testCase.expected}`);

                session.packets.length = 0;
                assert.equal(PickupItem.call(ground, session, session.actor, ground.items.spawns[0]), true);
                await drainAwards();

                const picked = session.actor.backpack.fetchItems().at(-1);
                assert.equal(picked.fetchEnchantLevel(), testCase.expected,
                    `picked enchant for raw=${String(testCase.raw)} must clamp to ${testCase.expected}`);
                const wire = lastItemsList(session).entries.find((entry) => entry.objectId === picked.fetchId());
                assert.equal(wire.enchant, testCase.expected,
                    `ItemsList wire enchant for raw=${String(testCase.raw)} must clamp to ${testCase.expected}`);
            }

            const persistedEnchants = (await Database.fetchItems(9501))
                .map((row) => row.enchant)
                .sort((a, b) => a - b);
            assert.deepEqual(persistedEnchants, [0, 0, 0, 6, EnchantLimits.MAX_ENCHANT_LEVEL],
                'SQLite must persist clamped/sanitized enchant levels');

            // Direct SpawnItem boundary checks (oversized, negative, non-finite, stackable with bogus enchant).
            let spawnedItem = null;
            World.spawnItem(session, SWORD_OF_DAMASCUS, 1, { locX: 83000, locY: 148000, locZ: -3400, enchant: 99999 }, (item) => {
                spawnedItem = item;
            });
            assert.equal(spawnedItem.fetchEnchantLevel(), EnchantLimits.MAX_ENCHANT_LEVEL);
            ground.items.spawns.pop();

            World.spawnItem(session, WOODEN_ARROW, 5, { locX: 83000, locY: 148000, locZ: -3400, enchant: 12 }, (item) => {
                spawnedItem = item;
            });
            assert.equal(spawnedItem.fetchEnchantLevel(), 0, 'SpawnItem must zero enchant on stackable templates');
            ground.items.spawns.pop();

            // Bypassed ground item with unclamped enchant picked up directly via PickupItem.
            const damascusTemplate = DataCache.items.find((row) => row.selfId === SWORD_OF_DAMASCUS);
            const rawGround = new Item(ground.items.nextId++, {
                ...utils.crushOb(damascusTemplate),
                amount: 1,
                locX: 83000,
                locY: 148000,
                locZ: -3400,
                enchant: 88888
            });
            ground.items.spawns.push(rawGround);
            assert.equal(PickupItem.call(ground, session, session.actor, rawGround), true);
            await drainAwards();
            assert.equal(session.actor.backpack.fetchItems().at(-1).fetchEnchantLevel(), EnchantLimits.MAX_ENCHANT_LEVEL,
                'PickupItem must clamp bypassed ground item enchant to C4 Int16 ceiling');

            // Direct Database.setItemInstances boundary checks.
            await Database.deleteItems(9502);
            await Database.setItemInstances(9502, { selfId: SWORD_OF_DAMASCUS, name: 'Sword of Damascus', amount: 1, enchant: 99999, slot: 7 });
            await Database.setItemInstances(9502, { selfId: SWORD_OF_DAMASCUS, name: 'Sword of Damascus', amount: 1, enchant: Infinity, slot: 7 });
            await Database.setItemInstances(9502, { selfId: SWORD_OF_DAMASCUS, name: 'Sword of Damascus', amount: 1, enchant: 7.9, slot: 7 });
            await Database.setItemInstances(9502, { selfId: WOODEN_ARROW, name: 'Wooden Arrow', amount: 5, enchant: 8, slot: 0 });
            const dbRows = await Database.fetchItems(9502);
            assert.deepEqual(
                dbRows.filter((row) => row.selfId === SWORD_OF_DAMASCUS).map((row) => row.enchant).sort((a, b) => a - b),
                [0, 7, EnchantLimits.MAX_ENCHANT_LEVEL],
                'Database.setItemInstances must clamp/sanitize non-stackable enchant'
            );
            assert.equal(dbRows.find((row) => row.selfId === WOODEN_ARROW).enchant, 0,
                'Database.setItemInstances must store enchant 0 for stackables');
        }

        // --- 5. PK death drop (hot + cold) preserves and clamps enchant across ground spawn and pickup ---
        {
            await Database.deleteItems(9503);
            await Database.deleteItems(9502);
            await Database.setItem(9503, { selfId: SWORD_OF_DAMASCUS, name: 'Sword of Damascus', amount: 1, enchant: 9, equipped: false, slot: 7 });
            await Database.setItem(9503, { selfId: SHORT_SWORD, name: 'Short Sword', amount: 1, enchant: 0, equipped: false, slot: 7 });
            await Database.setItem(9503, { selfId: WOODEN_ARROW, name: 'Wooden Arrow', amount: 5, enchant: 0, equipped: false, slot: 0 });

            const pkVictim = await createSession(9503, 'headless-char-pk1', 'headless-account-pk1', { karma: 200, pk: 6 });
            const collector = await createSession(9502, 'headless-char-drop2', 'headless-account-drop2');

            pkVictim.actor.backpack.fetchItemFromSelfId(SHORT_SWORD).model.enchant = 50000;
            pkVictim.actor.backpack.fetchItemFromSelfId(WOODEN_ARROW).model.enchant = 4;

            const dropped = PkDeathDrop.drop(pkVictim, pkVictim.actor, () => 0);
            assert.equal(dropped.length, 3);
            assert.deepEqual(
                ground.items.spawns.map((entry) => [entry.fetchSelfId(), entry.fetchEnchantLevel()])
                    .sort((left, right) => left[0] - right[0]),
                [
                    [SHORT_SWORD, EnchantLimits.MAX_ENCHANT_LEVEL],
                    [WOODEN_ARROW, 0],
                    [SWORD_OF_DAMASCUS, 9]
                ],
                'hot PK death drop must preserve +9, clamp oversized enchant, and zero stackable enchant'
            );

            for (const spawned of [...ground.items.spawns]) {
                assert.equal(PickupItem.call(ground, collector, collector.actor, spawned), true);
            }
            await drainAwards();
            assert.equal(collector.actor.backpack.fetchItemFromSelfId(SWORD_OF_DAMASCUS).fetchEnchantLevel(), 9);
            assert.equal(collector.actor.backpack.fetchItemFromSelfId(SHORT_SWORD).fetchEnchantLevel(), EnchantLimits.MAX_ENCHANT_LEVEL);
            assert.equal(collector.actor.backpack.fetchItemFromSelfId(WOODEN_ARROW).fetchEnchantLevel(), 0);

            // Cold PK death spawn clamping.
            PkDeathDrop.spawn(9503, { locX: 83000, locY: 148000, locZ: -3400 }, [
                { selfId: SWORD_OF_DAMASCUS, amount: 1, enchant: 7 },
                { selfId: SWORD_OF_DAMASCUS, amount: 1, enchant: 60000 },
                { selfId: WOODEN_ARROW, amount: 5, enchant: 3 }
            ]);
            assert.deepEqual(
                ground.items.spawns.map((entry) => entry.fetchEnchantLevel()).sort((a, b) => a - b),
                [0, 7, EnchantLimits.MAX_ENCHANT_LEVEL],
                'cold PK death spawn must preserve +7, clamp oversized enchant, and zero stackable enchant'
            );
            ground.items.spawns.length = 0;
        }

        // --- 6. C4 drop-distance validation (Backpack.dropItem + Request.dropItem 0x12) ---
        {
            const Backpack = invoke('GameServer/Actor/Backpack');
            const ServerResponse = invoke('GameServer/Network/Response');
            const origSpawn = World.spawnItem;
            const origItemsList = ServerResponse.itemsList;
            const spawned = [];
            World.spawnItem = (_session, selfId, amount, loc) => { spawned.push({ selfId, amount, loc }); };
            ServerResponse.itemsList = () => Buffer.from([0x1b]);
            try {
                const adena = {
                    _amt: 1000,
                    fetchId: () => 9001,
                    fetchSelfId: () => 57,
                    fetchAmount() { return this._amt; },
                    fetchStackable: () => true,
                    fetchEquipped: () => false,
                    fetchPetData: () => null,
                    setAmount(v) { this._amt = v; }
                };
                const bp = Object.create(Backpack.prototype);
                bp.ownerId = 124;
                bp.items = [adena];
                bp.fetchItems = () => bp.items;
                bp.fetchItemRaw = (id) => bp.items.find((i) => i.fetchId() === id);
                bp.fetchItem = (id, cb) => { const it = bp.fetchItemRaw(id); if (it) cb(it); };

                const packets = [];
                const session = {
                    persistenceMode: 'ephemeral',
                    actor: {
                        fetchId: () => 124,
                        fetchLocX: () => 83400,
                        fetchLocY: () => 148600,
                        fetchLocZ: () => -3400,
                        isDead: () => false,
                        backpack: bp
                    },
                    dataSendToMe(packet) { packets.push(packet); }
                };

                // Positive control: nearby drop (10u away) succeeds.
                assert.strictEqual(bp.dropItem(session, 9001, 10, 83410, 148600, -3400), true, 'positive control: nearby drop must succeed');
                assert.strictEqual(spawned.length, 1);

                // Positive control: exact C4 boundary (150u 2D, 50u Z delta) succeeds.
                assert.strictEqual(bp.dropItem(session, 9001, 10, 83400 + 150, 148600, -3400 + 50), true,
                    'positive control: exact 150u radius and 50u Z delta must succeed');
                assert.strictEqual(spawned.length, 2);

                // Bug assertion: 70,710u remote drop must be rejected.
                const farOk = bp.dropItem(session, 9001, 100, 83400 + 50000, 148600 + 50000, -3400);
                assert.strictEqual(farOk, false, 'dropItem must reject coordinates 70,710u away from actor');

                // Edge bounds: 151u 2D, 51u Z delta, and non-finite actor position must all be rejected.
                assert.strictEqual(bp.dropItem(session, 9001, 10, 83400 + 151, 148600, -3400), false,
                    'dropItem must reject coordinates beyond 150u radius');
                assert.strictEqual(bp.dropItem(session, 9001, 10, 83400 + 107, 148600 + 107, -3400), false,
                    'dropItem must reject diagonal coordinates exceeding 150u Euclidean distance');
                assert.strictEqual(bp.dropItem(session, 9001, 10, 83400, 148600, -3400 + 51), false,
                    'dropItem must reject Z delta above 50u');
                assert.strictEqual(bp.dropItem(session, 9001, 10, 83400, 148600, -3400 - 51), false,
                    'dropItem must reject negative Z delta below -50u');

                // Wire Request.dropItem (0x12) with remote coordinates leaves stack untouched and replies ActionFailed (0x25).
                packets.length = 0;
                const amtBefore = adena.fetchAmount();
                Request.dropItem(session, dropPacket(9001, 100, 83400 + 50000, 148600 + 50000, -3400));
                assert.strictEqual(adena.fetchAmount(), amtBefore, 'rejected remote DropItem (0x12) must not deduct inventory');
                assert.strictEqual(spawned.length, 2, 'rejected remote DropItem must not spawn on ground');
                assert.strictEqual(packets.at(-1)?.[0], 0x25, 'rejected remote DropItem must reply with ActionFailed');

                // Non-finite, null, and empty-string actor coordinates must be rejected safely (never coerced to 0).
                for (const [label, badVal] of [['NaN', Number.NaN], ['null', null], ['empty string', '']]) {
                    const badActorSession = {
                        ...session,
                        actor: { ...session.actor, fetchLocX: () => badVal, fetchLocY: () => 0, fetchLocZ: () => 0 }
                    };
                    assert.strictEqual(bp.dropItem(badActorSession, 9001, 10, 0, 0, 0), false,
                        `dropItem must reject when actor coordinate is ${label}`);
                }
                assert.strictEqual(adena.fetchAmount(), amtBefore);
            } finally {
                World.spawnItem = origSpawn;
                ServerResponse.itemsList = origItemsList;
            }
        }

        console.log('DropItem enchant preservation: +7/+5 equipped/plain/stackable/clamped/PK drop->pickup->SQLite tests passed');
    } finally {
        World.spawnItem = previousSpawn;
        World.user = previousUser;
        World.items = previousItems;
        await Database.close();
    }
}

run().catch((error) => {
    console.error(error.stack || error);
    process.exitCode = 1;
});
