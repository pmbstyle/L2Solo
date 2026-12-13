const assert = require('node:assert/strict');
require('../src/Global');

const InventoryMutationQueue = require('../src/GameServer/Inventory/InventoryMutationQueue');
const Actor = invoke('GameServer/Actor/Actor');
const Database = invoke('Database');
const DataCache = invoke('GameServer/DataCache');
const Item = invoke('GameServer/Item/Item');
const Request = invoke('GameServer/Network/Request');
const WriteQueue = invoke('GameServer/Persistence/CharacterWriteQueue');
const World = invoke('GameServer/World/World');

DataCache.init();
let nextItemId = 4100000;

function createSession({ dead = false } = {}) {
    const session = {
        packets: [],
        observers: [],
        dataSendToMe(packet) { this.packets.push(packet); },
        dataSendToOthers(packet) { this.observers.push(packet); },
        dataSendToMeAndOthers(packet) {
            this.dataSendToMe(packet);
            this.dataSendToOthers(packet);
        }
    };
    session.actor = new Actor(session, {
        ...utils.crushOb(DataCache.classTemplates.find((row) => row.classId === 1)),
        id: 9201,
        name: 'headless-char-count',
        username: 'headless-account-count',
        classId: 1,
        level: 20,
        exp: DataCache.experience[19],
        sp: 0,
        hp: dead ? 0 : 80,
        mp: 30,
        sex: 0,
        locX: 100,
        locY: 200,
        locZ: -300,
        head: 0,
        face: 0,
        hair: 0,
        hairColor: 0,
        title: '',
        karma: 0,
        pk: 0,
        pvp: 0,
        isGM: 0,
        items: [],
        paperdoll: Array.from({ length: 16 }, () => ({}))
    });
    if (dead) session.actor.state.setDead(true);
    return session;
}

function addItem(session, selfId, amount = 1, extras = {}) {
    const backpack = session.actor.backpack;
    const template = DataCache.items.find((row) => row.selfId === selfId);
    assert(template, `item ${selfId} exists in the datapack`);
    const item = new Item(nextItemId++, {
        ...utils.crushOb(template),
        amount,
        equipped: false,
        ...extras
    });
    backpack.items.push(item);
    Item.bindInventory(backpack);
    return item;
}

function request(opcode, ...values) {
    const packet = Buffer.alloc(1 + values.length * 4);
    packet[0] = opcode;
    values.forEach((value, index) => packet.writeInt32LE(value, 1 + index * 4));
    return packet;
}

function lastOpcode(session) {
    return session.packets.at(-1)?.[0];
}

const originals = [WriteQueue.itemAmount, World.spawnItem];
const writes = [];
const spawns = [];
WriteQueue.itemAmount = (...args) => writes.push(args);
World.spawnItem = (...args) => spawns.push(args);

try {
    // --- TrashItem (0x59) wire packet validation ---
    {
        const session = createSession();
        const adena = addItem(session, 57, 10);
        const sword = addItem(session, 1, 1);
        const scroll = addItem(session, 947, 1);
        assert.equal(adena.fetchStackable(), true);
        assert.equal(sword.fetchStackable(), false);
        assert.equal(scroll.fetchStackable(), false);

        const initialRevision = session.actor.backpack.inventoryRevision;
        for (const badCount of [-2147483648, -1000000000, -1, 0, 11, 2000000000, 2147483647]) {
            session.packets.length = 0;
            Request.trashItem(session, request(0x59, adena.fetchId(), badCount));
            assert.equal(adena.fetchAmount(), 10, `TrashItem(${badCount}) must not mutate or inflate stack amount`);
            assert.equal(session.actor.backpack.fetchItemRaw(adena.fetchId()), adena);
            assert.equal(session.actor.backpack.inventoryRevision, initialRevision);
            assert.equal(writes.length, 0, `TrashItem(${badCount}) must not queue SQLite writes`);
            assert.equal(lastOpcode(session), 0x25, `TrashItem(${badCount}) must reply with ActionFailed`);
            assert(!session.packets.some((p) => p[0] === 0x1b), 'rejected TrashItem must not send ItemList');
        }

        for (const item of [sword, scroll]) {
            for (const badCount of [-10, -1, 0, 2, 5, 2000000000]) {
                session.packets.length = 0;
                Request.trashItem(session, request(0x59, item.fetchId(), badCount));
                assert.equal(session.actor.backpack.fetchItemRaw(item.fetchId()), item,
                    `TrashItem(${badCount}) must keep non-stackable item ${item.fetchSelfId()}`);
                assert.equal(item.fetchAmount(), 1);
                assert.equal(writes.length, 0);
                assert.equal(lastOpcode(session), 0x25);
            }
        }

        // Corrupted non-stackable rows with amount > 1 still reject count !== 1.
        const corruptedSword = addItem(session, 1, 5);
        const corruptedScroll = addItem(session, 947, 5);
        for (const item of [corruptedSword, corruptedScroll]) {
            for (const badCount of [2, 5]) {
                session.packets.length = 0;
                Request.trashItem(session, request(0x59, item.fetchId(), badCount));
                assert.equal(item.fetchAmount(), 5, `non-stackable ${item.fetchSelfId()} must reject count=${badCount}`);
                assert.equal(writes.length, 0);
                assert.equal(lastOpcode(session), 0x25);
            }
        }

        // Truncated packet, null buffer, unknown item, missing actor, and dead actor.
        session.packets.length = 0;
        Request.trashItem(session, Buffer.from([0x59, 1, 2, 3]));
        assert.equal(lastOpcode(session), 0x25, 'truncated TrashItem packet must send ActionFailed');

        session.packets.length = 0;
        Request.trashItem(session, null);
        assert.equal(lastOpcode(session), 0x25, 'null TrashItem buffer must send ActionFailed');

        session.packets.length = 0;
        Request.trashItem(session, request(0x59, 9999999, 1));
        assert.equal(lastOpcode(session), 0x25, 'unknown item id must send ActionFailed');

        const actorless = { packets: [], dataSendToMe(packet) { this.packets.push(packet); } };
        Request.trashItem(actorless, request(0x59, adena.fetchId(), 1));
        assert.equal(lastOpcode(actorless), 0x25, 'actorless TrashItem must send ActionFailed');

        const deadSession = createSession({ dead: true });
        const deadAdena = addItem(deadSession, 57, 10);
        Request.trashItem(deadSession, request(0x59, deadAdena.fetchId(), 1));
        assert.equal(deadAdena.fetchAmount(), 10, 'dead actor cannot trash items');
        assert.equal(lastOpcode(deadSession), 0x25);

        // Valid partial stack, full stack, and non-stackable count=1 trash.
        session.packets.length = 0;
        Request.trashItem(session, request(0x59, adena.fetchId(), 4));
        assert.equal(adena.fetchAmount(), 6, 'valid partial TrashItem decrements stack');
        assert(!session.packets.some((p) => p[0] === 0x25), 'valid partial TrashItem must not send ActionFailed');
        assert.deepEqual(writes.at(-1), [9201, adena.fetchId(), 6]);

        session.packets.length = 0;
        Request.trashItem(session, request(0x59, adena.fetchId(), 6));
        assert.equal(session.actor.backpack.fetchItemRaw(adena.fetchId()), undefined, 'valid full stack TrashItem removes stack');
        assert(!session.packets.some((p) => p[0] === 0x25));
        assert.deepEqual(writes.at(-1), [9201, adena.fetchId(), 0]);

        for (const item of [sword, scroll]) {
            session.packets.length = 0;
            Request.trashItem(session, request(0x59, item.fetchId(), 1));
            assert.equal(session.actor.backpack.fetchItemRaw(item.fetchId()), undefined,
                `valid count=1 TrashItem removes non-stackable item ${item.fetchSelfId()}`);
            assert(!session.packets.some((p) => p[0] === 0x25));
            assert.deepEqual(writes.at(-1), [9201, item.fetchId(), 0]);
        }
    }

    // --- DropItem (0x12) wire packet validation ---
    {
        writes.length = 0;
        spawns.length = 0;
        const session = createSession();
        const singleAdena = addItem(session, 57, 1);
        const arrows = addItem(session, 17, 10);
        const sword = addItem(session, 1, 1);
        const scroll = addItem(session, 947, 1);
        const corruptedSword = addItem(session, 1, 5);
        const beginnerShots = addItem(session, 5789, 100);
        const petCollar = addItem(session, 2375, 1, { petData: { dead: true } });

        // Oversized drop on 1 Adena must NEVER delete or spawn 2,000,000,000 on ground.
        for (const badCount of [-2147483648, -1000000000, -1, 0, 2, 2000000000, 2147483647]) {
            session.packets.length = 0;
            Request.dropItem(session, request(0x12, singleAdena.fetchId(), badCount, 100, 200, -300));
            assert.equal(singleAdena.fetchAmount(), 1, `DropItem(${badCount}) must leave single adena untouched`);
            assert.equal(session.actor.backpack.fetchItemRaw(singleAdena.fetchId()), singleAdena);
            assert.equal(spawns.length, 0, `DropItem(${badCount}) must never call World.spawnItem`);
            assert.equal(writes.length, 0);
            assert.equal(lastOpcode(session), 0x25);
        }

        // Oversized / negative / zero drop on stackable arrows (amount 10).
        for (const badCount of [-100, -1, 0, 11, 2000000000]) {
            session.packets.length = 0;
            Request.dropItem(session, request(0x12, arrows.fetchId(), badCount, 100, 200, -300));
            assert.equal(arrows.fetchAmount(), 10);
            assert.equal(spawns.length, 0);
            assert.equal(writes.length, 0);
            assert.equal(lastOpcode(session), 0x25);
        }

        // Non-stackable sword & scroll with count != 1 must never spawn multiple copies.
        for (const item of [sword, scroll]) {
            for (const badCount of [-5, 0, 2, 5, 2000000000]) {
                session.packets.length = 0;
                Request.dropItem(session, request(0x12, item.fetchId(), badCount, 100, 200, -300));
                assert.equal(session.actor.backpack.fetchItemRaw(item.fetchId()), item);
                assert.equal(spawns.length, 0, `DropItem(${badCount}) on non-stackable must never spawn`);
                assert.equal(writes.length, 0);
                assert.equal(lastOpcode(session), 0x25);
            }
        }

        // Corrupted non-stackable sword with amount=5 still refuses count=5 or count=2.
        for (const badCount of [2, 5]) {
            session.packets.length = 0;
            Request.dropItem(session, request(0x12, corruptedSword.fetchId(), badCount, 100, 200, -300));
            assert.equal(corruptedSword.fetchAmount(), 5);
            assert.equal(spawns.length, 0);
            assert.equal(writes.length, 0);
            assert.equal(lastOpcode(session), 0x25);
        }

        // Restricted item, pet-locked item, truncated packet, unknown item, dead actor.
        session.packets.length = 0;
        Request.dropItem(session, request(0x12, beginnerShots.fetchId(), 1, 100, 200, -300));
        assert.equal(beginnerShots.fetchAmount(), 100);
        assert.equal(spawns.length, 0);
        assert.equal(lastOpcode(session), 0x25);

        session.packets.length = 0;
        Request.dropItem(session, request(0x12, petCollar.fetchId(), 1, 100, 200, -300));
        assert.equal(session.actor.backpack.fetchItemRaw(petCollar.fetchId()), petCollar);
        assert.equal(spawns.length, 0);
        assert.equal(lastOpcode(session), 0x25);

        session.packets.length = 0;
        Request.dropItem(session, Buffer.alloc(12));
        assert.equal(spawns.length, 0);
        assert.equal(lastOpcode(session), 0x25, 'truncated DropItem packet must send ActionFailed');

        session.packets.length = 0;
        Request.dropItem(session, request(0x12, 8888888, 1, 100, 200, -300));
        assert.equal(spawns.length, 0);
        assert.equal(lastOpcode(session), 0x25);

        const deadSession = createSession({ dead: true });
        const deadArrows = addItem(deadSession, 17, 5);
        Request.dropItem(deadSession, request(0x12, deadArrows.fetchId(), 1, 100, 200, -300));
        assert.equal(deadArrows.fetchAmount(), 5);
        assert.equal(spawns.length, 0);
        assert.equal(lastOpcode(deadSession), 0x25);

        // Valid partial stack drop.
        session.packets.length = 0;
        Request.dropItem(session, request(0x12, arrows.fetchId(), 3, 111, 222, -333));
        assert.equal(arrows.fetchAmount(), 7, 'valid partial DropItem decrements stack');
        assert.equal(spawns.length, 1);
        assert.equal(spawns[0][1], 17);
        assert.equal(spawns[0][2], 3);
        assert.deepEqual(spawns[0][3], { locX: 111, locY: 222, locZ: -333 });
        assert.deepEqual(writes.at(-1), [9201, arrows.fetchId(), 7]);
        assert(!session.packets.some((p) => p[0] === 0x25));

        // Valid full stack drop.
        session.packets.length = 0;
        Request.dropItem(session, request(0x12, arrows.fetchId(), 7, 112, 223, -334));
        assert.equal(session.actor.backpack.fetchItemRaw(arrows.fetchId()), undefined);
        assert.equal(spawns.length, 2);
        assert.equal(spawns[1][1], 17);
        assert.equal(spawns[1][2], 7);
        assert.deepEqual(writes.at(-1), [9201, arrows.fetchId(), 0]);
        assert(!session.packets.some((p) => p[0] === 0x25));

        // Valid non-stackable count=1 drop.
        session.packets.length = 0;
        Request.dropItem(session, request(0x12, sword.fetchId(), 1, 113, 224, -335));
        assert.equal(session.actor.backpack.fetchItemRaw(sword.fetchId()), undefined);
        assert.equal(spawns.length, 3);
        assert.equal(spawns[2][1], 1);
        assert.equal(spawns[2][2], 1);
        assert.deepEqual(spawns[2][3], { locX: 113, locY: 224, locZ: -335 });
        assert.deepEqual(writes.at(-1), [9201, sword.fetchId(), 0]);
        assert(!session.packets.some((p) => p[0] === 0x25));
    }

    // --- Direct Backpack.deleteItem / Backpack.dropItem boundary validation ---
    {
        writes.length = 0;
        spawns.length = 0;
        const session = createSession();
        const adena = addItem(session, 57, 10);
        let callbacks = 0;
        const onDelete = () => { callbacks += 1; };

        const invalidAmounts = [
            NaN, Infinity, -Infinity, -0, 0, -1, -1000000000,
            0.5, 1.5, 9.9999, 11, Number.MAX_SAFE_INTEGER + 1,
            null, undefined, '1', true, {}
        ];
        for (const bad of invalidAmounts) {
            assert.equal(session.actor.backpack.deleteItem(session, adena.fetchId(), bad, onDelete), false,
                `deleteItem must reject ${String(bad)}`);
            assert.equal(session.actor.backpack.dropItem(session, adena.fetchId(), bad, 100, 200, -300), false,
                `dropItem must reject ${String(bad)}`);
        }
        assert.equal(adena.fetchAmount(), 10);
        assert.equal(callbacks, 0);
        assert.equal(spawns.length, 0);
        assert.equal(writes.length, 0);

        // dropItem must also reject amounts above signed int32 max (SpawnItem wire bound).
        const oversizedStack = addItem(session, 57, 3000000000);
        assert.equal(session.actor.backpack.dropItem(session, oversizedStack.fetchId(), 2147483648, 100, 200, -300), false,
            'dropItem must reject amounts exceeding signed Int32 max');
        assert.equal(oversizedStack.fetchAmount(), 3000000000);
        assert.equal(spawns.length, 0);
        assert.equal(writes.length, 0);

        // dropItem must reject non-finite, non-integer, or out-of-range coordinates before touching inventory.
        const badCoords = [
            [NaN, 200, -300],
            [100, Infinity, -300],
            [100, 200, -Infinity],
            [100.5, 200, -300],
            [undefined, 200, -300],
            [null, 200, -300],
            ['100', 200, -300],
            [2147483648, 200, -300],
            [100, -2147483649, -300]
        ];
        for (const [locX, locY, locZ] of badCoords) {
            assert.equal(session.actor.backpack.dropItem(session, adena.fetchId(), 1, locX, locY, locZ), false,
                `dropItem must reject invalid coords (${String(locX)}, ${String(locY)}, ${String(locZ)})`);
        }
        assert.equal(adena.fetchAmount(), 10, 'invalid drop coords must not consume inventory');
        assert.equal(spawns.length, 0);
        assert.equal(writes.length, 0);

        // Corrupted owned item amounts (0, negative, NaN) must be refused safely.
        for (const badOwned of [0, -5, NaN]) {
            const corrupted = addItem(session, 57, badOwned);
            assert.equal(session.actor.backpack.deleteItem(session, corrupted.fetchId(), 1, onDelete), false);
            assert.equal(session.actor.backpack.dropItem(session, corrupted.fetchId(), 1, 100, 200, -300), false);
        }
        assert.equal(callbacks, 0);
        assert.equal(spawns.length, 0);
        assert.equal(writes.length, 0);

        // Missing session / actor must return false without throwing.
        assert.equal(session.actor.backpack.deleteItem(null, adena.fetchId(), 1, onDelete), false);
        assert.equal(session.actor.backpack.deleteItem({}, adena.fetchId(), 1, onDelete), false);
        assert.equal(session.actor.backpack.dropItem(null, adena.fetchId(), 1, 100, 200, -300), false);
        assert.equal(session.actor.backpack.dropItem({}, adena.fetchId(), 1, 100, 200, -300), false);
        assert.equal(adena.fetchAmount(), 10);
        assert.equal(callbacks, 0);
        assert.equal(spawns.length, 0);
    }

    // --- Packet-boundary guards for DropItem (0x12), TrashItem (0x59), UseItem (0x14) ---
    (async () => {
        const session = createSession();
        const arrows = addItem(session, 17, 10);
        const sword = addItem(session, 1, 1);
        const origEquip = Database.updateItemEquipState;
        Database.updateItemEquipState = () => Promise.resolve();
        try {
            // Truncated or non-buffer UseItem (0x14) must reply ActionFailed without throwing RangeError.
            for (const badPacket of [null, undefined, Buffer.alloc(0), Buffer.from([0x14]), Buffer.from([0x14, 1, 2, 3])]) {
                session.packets.length = 0;
                Request.useItem(session, badPacket);
                assert.equal(lastOpcode(session), 0x25, 'malformed UseItem must send ActionFailed');
                assert.equal(sword.fetchEquipped(), false);
            }
            const actorless = { packets: [], dataSendToMe(p) { this.packets.push(p); }, actor: null };
            Request.useItem(actorless, request(0x14, sword.fetchId()));
            assert.equal(lastOpcode(actorless), 0x25, 'actorless UseItem must send ActionFailed');

            // Active InventoryMutationQueue turn blocks DropItem, TrashItem, and UseItem.
            let releaseQueue;
            const queueHold = InventoryMutationQueue.run(session.actor.backpack, () => new Promise((resolve) => {
                releaseQueue = resolve;
            }));
            assert.equal(InventoryMutationQueue.hasPending(session.actor.fetchId()), true);
            writes.length = 0;
            spawns.length = 0;
            session.packets.length = 0;
            Request.dropItem(session, request(0x12, arrows.fetchId(), 2, 100, 200, -300));
            assert.equal(lastOpcode(session), 0x25, 'DropItem blocked during pending InventoryMutationQueue');
            session.packets.length = 0;
            Request.trashItem(session, request(0x59, arrows.fetchId(), 2));
            assert.equal(lastOpcode(session), 0x25, 'TrashItem blocked during pending InventoryMutationQueue');
            session.packets.length = 0;
            Request.useItem(session, request(0x14, sword.fetchId()));
            assert.equal(lastOpcode(session), 0x25, 'UseItem blocked during pending InventoryMutationQueue');
            assert.equal(arrows.fetchAmount(), 10);
            assert.equal(sword.fetchEquipped(), false);
            assert.equal(writes.length, 0);
            assert.equal(spawns.length, 0);
            releaseQueue();
            await queueHold;

            // Unowned backpack pending turn also blocks DropItem, TrashItem, and UseItem.
            const origOwnerId = session.actor.backpack.ownerId;
            const origFetchId = session.actor.fetchId;
            session.actor.backpack.ownerId = 0;
            session.actor.fetchId = () => 0;
            let releaseUnowned;
            const unownedHold = InventoryMutationQueue.run(session.actor.backpack, () => new Promise((resolve) => {
                releaseUnowned = resolve;
            }));
            try {
                assert.equal(InventoryMutationQueue.hasPending(session.actor), true);
                session.packets.length = 0;
                Request.dropItem(session, request(0x12, arrows.fetchId(), 2, 100, 200, -300));
                assert.equal(lastOpcode(session), 0x25, 'DropItem blocked during pending unowned queue');
                session.packets.length = 0;
                Request.trashItem(session, request(0x59, arrows.fetchId(), 2));
                assert.equal(lastOpcode(session), 0x25, 'TrashItem blocked during pending unowned queue');
                session.packets.length = 0;
                Request.useItem(session, request(0x14, sword.fetchId()));
                assert.equal(lastOpcode(session), 0x25, 'UseItem blocked during pending unowned queue');
                assert.equal(arrows.fetchAmount(), 10);
                assert.equal(sword.fetchEquipped(), false);
            } finally {
                releaseUnowned();
                await unownedHold;
                session.actor.backpack.ownerId = origOwnerId;
                session.actor.fetchId = origFetchId;
            }

            // Active trade (activeTrade / trade / botTrade) and Private Store block DropItem, TrashItem, UseItem.
            const blockStates = [
                { label: 'activeTrade', apply: () => { session.activeTrade = { id: 't1' }; }, clear: () => { session.activeTrade = null; } },
                { label: 'trade', apply: () => { session.trade = { id: 'p2p' }; }, clear: () => { session.trade = null; } },
                { label: 'botTrade', apply: () => { session.botTrade = { id: 'bt' }; }, clear: () => { session.botTrade = null; } },
                { label: 'privateStore', apply: () => { session.actor.setPrivateStoreType(1); }, clear: () => { session.actor.setPrivateStoreType(0); } }
            ];
            for (const state of blockStates) {
                state.apply();
                try {
                    session.packets.length = 0;
                    Request.dropItem(session, request(0x12, arrows.fetchId(), 2, 100, 200, -300));
                    assert.equal(lastOpcode(session), 0x25, `DropItem blocked during ${state.label}`);
                    session.packets.length = 0;
                    Request.trashItem(session, request(0x59, arrows.fetchId(), 2));
                    assert.equal(lastOpcode(session), 0x25, `TrashItem blocked during ${state.label}`);
                    session.packets.length = 0;
                    Request.useItem(session, request(0x14, sword.fetchId()));
                    assert.equal(lastOpcode(session), 0x25, `UseItem blocked during ${state.label}`);
                    assert.equal(arrows.fetchAmount(), 10, `${state.label} must preserve arrows`);
                    assert.equal(sword.fetchEquipped(), false, `${state.label} must preserve sword equip state`);
                } finally {
                    state.clear();
                }
            }

            // Active enchant blocks DropItem and TrashItem, while UseItem remains allowed (e.g. potions/gear).
            session.activeEnchantItem = { itemId: 999, selfId: 955 };
            try {
                session.packets.length = 0;
                Request.dropItem(session, request(0x12, arrows.fetchId(), 2, 100, 200, -300));
                assert.equal(lastOpcode(session), 0x25, 'DropItem blocked during activeEnchantItem');
                session.packets.length = 0;
                Request.trashItem(session, request(0x59, arrows.fetchId(), 2));
                assert.equal(lastOpcode(session), 0x25, 'TrashItem blocked during activeEnchantItem');
                assert.equal(arrows.fetchAmount(), 10);

                session.packets.length = 0;
                Request.useItem(session, request(0x14, sword.fetchId()));
                assert.equal(sword.fetchEquipped(), true, 'UseItem remains allowed while activeEnchantItem is set');
                // Unequip sword again before leaving check
                Request.useItem(session, request(0x14, sword.fetchId()));
                assert.equal(sword.fetchEquipped(), false);
            } finally {
                session.activeEnchantItem = null;
            }

            // characterLeaving suppresses mutation and emits zero packets for DropItem, TrashItem, UseItem.
            session.characterLeaving = true;
            try {
                session.packets.length = 0;
                Request.dropItem(session, request(0x12, arrows.fetchId(), 2, 100, 200, -300));
                Request.trashItem(session, request(0x59, arrows.fetchId(), 2));
                Request.useItem(session, request(0x14, sword.fetchId()));
                Request.useItem(session, Buffer.from([0x14]));
                assert.deepEqual(session.packets, [], 'characterLeaving emits zero packets');
                assert.equal(arrows.fetchAmount(), 10);
                assert.equal(sword.fetchEquipped(), false);
            } finally {
                session.characterLeaving = false;
            }

            // Idle session still allows UseItem, DropItem, TrashItem normally.
            session.packets.length = 0;
            Request.useItem(session, request(0x14, sword.fetchId()));
            assert.equal(sword.fetchEquipped(), true, 'idle UseItem equips sword');
            Request.dropItem(session, request(0x12, arrows.fetchId(), 3, 100, 200, -300));
            assert.equal(arrows.fetchAmount(), 7, 'idle DropItem decrements arrows');
            Request.trashItem(session, request(0x59, arrows.fetchId(), 2));
            assert.equal(arrows.fetchAmount(), 5, 'idle TrashItem decrements arrows');
        } finally {
            Database.updateItemEquipState = origEquip;
            [WriteQueue.itemAmount, World.spawnItem] = originals;
        }

        console.log('TrashItem, DropItem & UseItem validation and packet-boundary guard checks passed');
    })().catch((error) => {
        [WriteQueue.itemAmount, World.spawnItem] = originals;
        console.error(error);
        process.exitCode = 1;
    });
} catch (error) {
    [WriteQueue.itemAmount, World.spawnItem] = originals;
    throw error;
}
