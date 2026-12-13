'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const isolated = require('./helpers/isolatedSocialDatabase')('purchase_sync_session_reset', path.resolve(__dirname, '..'));
require('./helpers/databaseIsolation');
require('../src/Global');
isolated.assertConfigured(options.default);

const Database = invoke('Database');
const DataCache = invoke('GameServer/DataCache');
const Session = invoke('GameServer/Session');
const World = invoke('GameServer/World/World');
const Shared = invoke('GameServer/Network/Shared');
const Purchase = invoke('GameServer/Network/Request/Purchase');
const Restart = invoke('GameServer/Network/Request/Restart');
const Logout = invoke('GameServer/Network/Request/Logout');
const BuyShop = invoke('GameServer/World/Generics/NpcBypasses/BuyShop');
const AdminShop = invoke('GameServer/World/Generics/NpcBypasses/AdminShop');
const NativeUiSession = invoke('GameServer/World/Generics/NativeUiSession');
const PurchaseItems = invoke('GameServer/World/Generics/PurchaseItems');
const InventoryMutationQueue = require('../src/GameServer/Inventory/InventoryMutationQueue');
const Limits = require('../src/GameServer/Inventory/InventoryLimits');

DataCache.init();

const NG_SOULSHOT = 1835;
const NG_SPIRITSHOT = 2509;
const NG_BLESSED_SPIRITSHOT = 3947;
const LESSER_HEAL = 1060;
const SHORT_SWORD = 1;
const MAX_INT32 = 0x7fffffff;

function deferred() {
    let resolve;
    const promise = new Promise((done) => { resolve = done; });
    return { promise, resolve };
}

async function settle(turns = 4) {
    for (let i = 0; i < turns; i++) {
        await new Promise((resolve) => setImmediate(resolve));
    }
}

function buildPurchasePacket(listId, lines) {
    const buffer = Buffer.alloc(9 + lines.length * 8);
    buffer.writeUInt8(0x1f, 0);
    buffer.writeInt32LE(listId, 1);
    buffer.writeInt32LE(lines.length, 5);
    lines.forEach(([selfId, amount], index) => {
        buffer.writeInt32LE(selfId, 9 + index * 8);
        buffer.writeInt32LE(amount, 13 + index * 8);
    });
    return buffer;
}

const createdAccounts = new Set();

async function createCharacterProps(id, name, accountId, { adena = 0, items = [] } = {}) {
    if (!createdAccounts.has(accountId)) {
        await Database.createAccount(accountId, 'fixture-password');
        createdAccounts.add(accountId);
    }
    const created = await Database.createCharacter(accountId, {
        name, race: 0, classId: 0, maxHp: 100, maxMp: 100,
        sex: 0, face: 0, hair: 0, hairColor: 0,
        locX: 83000, locY: 148000, locZ: -3400
    });
    await Database.execute(['UPDATE characters SET id = ? WHERE id = ?', [id, Number(created.insertId)]]);
    if (adena > 0) {
        await Database.setItem(id, { selfId: 57, name: 'Adena', amount: adena });
    }
    for (const entry of items) {
        await Database.setItem(id, entry);
    }
    const [character] = (await Shared.fetchCharacters(accountId)).filter((row) => Number(row.id) === id);
    const classInfo = await Shared.fetchClassInformation(character.classId);
    return { ...character, ...utils.crushOb(classInfo) };
}

function createRealSession(accountId) {
    const session = Object.create(Session.prototype);
    session.accountId = accountId;
    session.socket = { destroyed: false, write() {}, destroy() { this.destroyed = true; } };
    session.sentPackets = [];
    session.dataSendToMe = (packet) => { session.sentPackets.push(packet); };
    session.dataSendToOthers = () => {};
    session.dataSendToMeAndOthers = (packet) => { session.sentPackets.push(packet); };
    return session;
}

function amountInBag(actor, selfId) {
    return actor.backpack.fetchItems()
        .filter((item) => Number(item.fetchSelfId()) === selfId)
        .reduce((sum, item) => sum + Number(item.fetchAmount()), 0);
}

function amountInDb(rows, selfId) {
    return rows
        .filter((row) => Number(row.selfId) === selfId)
        .reduce((sum, row) => sum + Number(row.amount), 0);
}

async function testImmediateDeliveryAndGatedRestartFlush() {
    const accountId = 'headless_1';
    const char1Props = await createCharacterProps(9501, 'headless_char1', accountId, { adena: 100000 });
    const char2Props = await createCharacterProps(9502, 'headless_char2', accountId, { adena: 0 });
    const session = createRealSession(accountId);
    session.setActor(structuredClone(char1Props));
    const char1Actor = session.actor;

    session.activeNpcTalk = { selfId: 7004 };
    BuyShop(session, ['buy-shop', 'npc']);
    const listId = session.activeNpcShop.listId;
    assert(listId > 0, 'BuyShop must assign a positive listId');
    const prices = session.activeNpcShop.prices;
    const expectedCost = prices.get(NG_SOULSHOT) * 2 + prices.get(NG_SPIRITSHOT) * 1 + prices.get(LESSER_HEAL) * 3;

    const firstEntered = deferred();
    const releaseFirst = deferred();
    const originalSetTimeout = global.setTimeout;
    const originalSetItemInstances = Database.setItemInstances;
    const originalFetchCharacters = Shared.fetchCharacters;
    const scheduledDelays = [];
    let gatedOnce = false;
    let fetchCharactersCallsDuringRestart = 0;
    let restartSnapshot = null;

    global.setTimeout = (fn, delay, ...args) => {
        scheduledDelays.push(delay);
        return originalSetTimeout(fn, delay, ...args);
    };
    Database.setItemInstances = async (...args) => {
        if (!gatedOnce) {
            gatedOnce = true;
            firstEntered.resolve();
            await releaseFirst.promise;
        }
        return originalSetItemInstances.apply(Database, args);
    };
    Shared.fetchCharacters = async (...args) => {
        fetchCharactersCallsDuringRestart++;
        const rows = await originalFetchCharacters.apply(Shared, args);
        restartSnapshot = rows;
        return rows;
    };

    try {
        session.sentPackets.length = 0;
        const purchasePromise = Purchase(session, buildPurchasePacket(listId, [
            [NG_SOULSHOT, 2],
            [NG_SPIRITSHOT, 1],
            [LESSER_HEAL, 3]
        ]));
        await firstEntered.promise;

        // Trigger Restart while item 1 is still in flight; Restart must wait for the full purchase flush.
        const restartPromise = Restart(session);
        await settle();
        assert.equal(fetchCharactersCallsDuringRestart, 0, 'Restart must wait for pending inventory mutations before loading character hall');
        assert(!session.sentPackets.some((p) => p[0] === 0x5f || p[0] === 0x13), 'Restart ACK/CharSelectInfo must wait for purchase flush');

        releaseFirst.resolve();
        await Promise.all([purchasePromise, restartPromise]);
    } finally {
        global.setTimeout = originalSetTimeout;
        Database.setItemInstances = originalSetItemInstances;
        Shared.fetchCharacters = originalFetchCharacters;
    }

    assert.equal(
        scheduledDelays.filter((delay) => delay === 100 || delay === 200 || delay === 300).length,
        0,
        'PurchaseItems must not schedule 100ms setTimeout deliveries'
    );
    assert.equal(fetchCharactersCallsDuringRestart, 1, 'Restart loaded character hall once after flush');
    assert.ok(restartSnapshot, 'Restart captured post-flush character hall snapshot');

    const snapshotChar1 = restartSnapshot.find((row) => Number(row.id) === 9501);
    const snapshotChar2 = restartSnapshot.find((row) => Number(row.id) === 9502);
    assert.equal(amountInDb(snapshotChar1.items, 57), 100000 - expectedCost, 'Restart hall snapshot reflects deducted Adena');
    assert.equal(amountInDb(snapshotChar1.items, NG_SOULSHOT), 2, 'Restart hall snapshot contains item 1');
    assert.equal(amountInDb(snapshotChar1.items, NG_SPIRITSHOT), 1, 'Restart hall snapshot contains item 2');
    assert.equal(amountInDb(snapshotChar1.items, LESSER_HEAL), 3, 'Restart hall snapshot contains item 3');
    assert.equal(amountInBag(char1Actor, NG_SOULSHOT), 2);
    assert.equal(amountInBag(char1Actor, NG_SPIRITSHOT), 1);
    assert.equal(amountInBag(char1Actor, LESSER_HEAL), 3);

    assert.equal(amountInDb(snapshotChar2.items, NG_SOULSHOT), 0, 'char2 received 0 soulshots');
    assert.equal(amountInDb(snapshotChar2.items, NG_SPIRITSHOT), 0, 'char2 received 0 spiritshot');
    assert.equal(amountInDb(snapshotChar2.items, LESSER_HEAL), 0, 'char2 received 0 potions');

    session.setActor(structuredClone(char2Props));
    try {
        assert.equal(session.activeNpcShop, null, 'activeNpcShop cleared on character switch');
        session.sentPackets.length = 0;
        await Purchase(session, buildPurchasePacket(listId, [[NG_SOULSHOT, 1]]));
        assert.deepEqual(session.sentPackets.map((p) => p[0]), [0x25], 'char2 cannot reuse char1 shop listId');
        assert.equal(amountInBag(session.actor, NG_SOULSHOT), 0);
    } finally {
        session.actor?.destructor?.();
        session.setActor(null);
    }
}

async function testLogoutFlushesPendingPurchaseAndAbortsQueuedPurchase() {
    const accountId = 'headless_6';
    const charProps = await createCharacterProps(9509, 'headless_char9', accountId, { adena: 100000 });
    const session = createRealSession(accountId);
    session.setActor(structuredClone(charProps));

    session.activeNpcTalk = { selfId: 7004 };
    BuyShop(session, ['buy-shop', 'npc']);
    const listId = session.activeNpcShop.listId;
    const soulshotCost = session.activeNpcShop.prices.get(NG_SOULSHOT) * 2;

    const BotTradeService = invoke('GameServer/Bot/BotTradeService');
    const PartyCompanionService = invoke('GameServer/Bot/AI/PartyCompanionService');
    const firstEntered = deferred();
    const releaseFirst = deferred();
    const originalSetItemInstances = Database.setItemInstances;
    const originalTradeCleanup = BotTradeService.cleanup;
    const originalDetachAll = PartyCompanionService.detachAll;
    const cleanupEvents = [];
    let gatedOnce = false;
    Database.setItemInstances = async (...args) => {
        if (!gatedOnce) {
            gatedOnce = true;
            firstEntered.resolve();
            await releaseFirst.promise;
        }
        return originalSetItemInstances.apply(Database, args);
    };
    BotTradeService.cleanup = (targetSession, reason) => {
        cleanupEvents.push(['trade', targetSession.actor?.fetchId?.(), reason]);
        return originalTradeCleanup.call(BotTradeService, targetSession, reason);
    };
    PartyCompanionService.detachAll = (targetSession, opts) => {
        cleanupEvents.push(['party', targetSession.actor?.fetchId?.(), opts?.event]);
        return originalDetachAll.call(PartyCompanionService, targetSession, opts);
    };

    try {
        const firstPurchase = Purchase(session, buildPurchasePacket(listId, [[NG_SOULSHOT, 2]]));
        await firstEntered.promise;
        // Queue a second purchase behind the active one before Logout begins.
        const queuedPurchase = Purchase(session, buildPurchasePacket(listId, [[NG_SPIRITSHOT, 3]]));

        session.sentPackets.length = 0;
        const logoutPromise = Logout(session);
        const duplicateLogout = Logout(session);
        assert.equal(session.characterLeaving, true, 'Logout immediately marks session as leaving');
        assert.equal(session.activeNpcShop, null, 'Logout immediately clears activeNpcShop');

        await settle();
        assert(!session.sentPackets.some((p) => p[0] === 0x7e), 'LogoutSuccess must wait for in-flight purchase flush');

        releaseFirst.resolve();
        await Promise.all([firstPurchase, queuedPurchase, logoutPromise, duplicateLogout]);
    } finally {
        Database.setItemInstances = originalSetItemInstances;
        BotTradeService.cleanup = originalTradeCleanup;
        PartyCompanionService.detachAll = originalDetachAll;
    }

    assert.equal(session.actor, null, 'Logout detaches actor');
    assert.equal(session.characterId, 9509, 'Logout preserves characterId for async companion persistence');
    assert.equal(session.characterName, 'headless_char9', 'Logout preserves characterName');
    assert.deepEqual(cleanupEvents, [
        ['trade', 9509, 'logout'],
        ['party', 9509, 'party_disconnected']
    ], 'Logout runs trade cleanup and party detach before detaching actor');
    const logoutOpcodes = session.sentPackets.map((p) => p[0]);
    assert(!logoutOpcodes.includes(0x04), 'Logout suppresses stale UserInfo from in-flight purchase');
    assert(!logoutOpcodes.includes(0x1b), 'Logout suppresses stale ItemsList from in-flight purchase');
    assert.equal(logoutOpcodes.filter((op) => op === 0x7e).length, 1, 'Logout sends LogoutSuccess once');
    assert.equal(logoutOpcodes.at(-1), 0x7e, 'LogoutSuccess is the final packet');
    const dbRows = await Database.fetchItems(9509);
    assert.equal(amountInDb(dbRows, NG_SOULSHOT), 2, 'in-flight purchase committed before LogoutSuccess');
    assert.equal(amountInDb(dbRows, NG_SPIRITSHOT), 0, 'queued purchase aborted cleanly once Logout started');
    assert.equal(amountInDb(dbRows, 57), 100000 - soulshotCost, 'queued purchase deducted no Adena');

    // Verify Logout resets characterLeaving if persistCharacterStatus fails so a retry succeeds.
    const retryProps = await createCharacterProps(9510, 'headless_char10', accountId, { adena: 0 });
    session.setActor(structuredClone(retryProps));
    session.persistCharacterStatus = () => Promise.reject(new Error('fixture_logout_persist_fail'));
    await assert.rejects(Logout(session), /fixture_logout_persist_fail/);
    assert.equal(session.characterLeaving, false, 'failed Logout restores characterLeaving for retry');
    session.persistCharacterStatus = () => Promise.resolve();
    session.sentPackets.length = 0;
    await Logout(session);
    assert.equal(session.actor, null);
    assert.equal(session.sentPackets.filter((p) => p[0] === 0x7e).length, 1);
}

async function testMidFlightMultiItemSwitchPinsPayingActor() {
    const accountId = 'headless_2';
    const charAProps = await createCharacterProps(9503, 'headless_char3', accountId, { adena: 100000 });
    const charBProps = await createCharacterProps(9504, 'headless_char4', accountId, { adena: 0 });
    const session = createRealSession(accountId);
    session.setActor(structuredClone(charAProps));
    const charAActor = session.actor;

    session.activeNpcTalk = { selfId: 7004 };
    BuyShop(session, ['buy-shop', 'npc']);
    const listId = session.activeNpcShop.listId;

    const firstEntered = deferred();
    const releaseFirst = deferred();
    const originalSetItemInstances = Database.setItemInstances;
    let gatedOnce = false;
    Database.setItemInstances = async (...args) => {
        if (!gatedOnce) {
            gatedOnce = true;
            firstEntered.resolve();
            await releaseFirst.promise;
        }
        return originalSetItemInstances.apply(Database, args);
    };

    try {
        const pendingPurchase = Purchase(session, buildPurchasePacket(listId, [
            [NG_SOULSHOT, 2],
            [NG_SPIRITSHOT, 3],
            [NG_BLESSED_SPIRITSHOT, 4]
        ]));

        await firstEntered.promise;
        session.setActor(structuredClone(charBProps));
        const charBActor = session.actor;
        session.sentPackets.length = 0;

        releaseFirst.resolve();
        await pendingPurchase;

        // Purchase() itself must have awaited all 3 deliveries without needing an extra flush.
        assert.equal(InventoryMutationQueue.hasPending(9503), false, 'Purchase settled all queued mutations for charA');

        const dbA = await Database.fetchItems(9503);
        const dbB = await Database.fetchItems(9504);
        assert.equal(amountInDb(dbA, NG_SOULSHOT), 2, 'charA gets item 1 in DB');
        assert.equal(amountInDb(dbA, NG_SPIRITSHOT), 3, 'charA gets item 2 in DB');
        assert.equal(amountInDb(dbA, NG_BLESSED_SPIRITSHOT), 4, 'charA gets item 3 in DB');
        assert.equal(amountInBag(charAActor, NG_SOULSHOT), 2, 'charA gets item 1 in bag');
        assert.equal(amountInBag(charAActor, NG_SPIRITSHOT), 3, 'charA gets item 2 in bag');
        assert.equal(amountInBag(charAActor, NG_BLESSED_SPIRITSHOT), 4, 'charA gets item 3 in bag');

        assert.equal(dbB.length, 0, 'charB gets 0 items in DB');
        assert.equal(charBActor.backpack.fetchItems().length, 0, 'charB gets 0 items in bag');
        assert.deepEqual(session.sentPackets, [], 'charB receives no UserInfo/ItemsList from charA purchase');
    } finally {
        Database.setItemInstances = originalSetItemInstances;
        charAActor.destructor?.();
        session.actor?.destructor?.();
        session.setActor(null);
    }
}

async function testPartialFailureRefundsUndeliveredAdena() {
    const accountId = 'headless_7';
    const charProps = await createCharacterProps(9511, 'headless_char11', accountId, { adena: 1000 });
    const session = createRealSession(accountId);
    session.setActor(structuredClone(charProps));

    session.activeNpcTalk = { selfId: 7004 };
    BuyShop(session, ['buy-shop', 'npc']);
    const listId = session.activeNpcShop.listId;
    const prices = session.activeNpcShop.prices;
    const cost1 = prices.get(NG_SOULSHOT) * 2;
    const cost2 = prices.get(NG_SPIRITSHOT) * 3;
    const cost3 = prices.get(NG_BLESSED_SPIRITSHOT) * 2;
    assert(cost1 + cost2 + cost3 <= 1000);

    const originalSetItemInstances = Database.setItemInstances;
    const originalWarn = utils.infoWarn;
    const warnings = [];
    utils.infoWarn = (prefix, ...args) => {
        if (prefix === 'GameServer') warnings.push(args.join(' '));
        else originalWarn(prefix, ...args);
    };
    Database.setItemInstances = async (charId, item) => {
        if (Number(item.selfId) === NG_SPIRITSHOT) {
            throw new Error('fixture_mid_basket_db_failure');
        }
        return originalSetItemInstances.call(Database, charId, item);
    };

    try {
        session.sentPackets.length = 0;
        await Purchase(session, buildPurchasePacket(listId, [
            [NG_SOULSHOT, 2],
            [NG_SPIRITSHOT, 3],
            [NG_BLESSED_SPIRITSHOT, 2]
        ]));

        const dbRows = await Database.fetchItems(9511);
        assert.equal(amountInBag(session.actor, NG_SOULSHOT), 2, 'delivered line 1 remains in bag');
        assert.equal(amountInDb(dbRows, NG_SOULSHOT), 2, 'delivered line 1 remains in DB');
        assert.equal(amountInBag(session.actor, NG_SPIRITSHOT), 0, 'failed line 2 not delivered');
        assert.equal(amountInBag(session.actor, NG_BLESSED_SPIRITSHOT), 0, 'subsequent line 3 not attempted after failure');
        assert.equal(session.actor.backpack.fetchTotalAdena(), 1000 - cost1, 'undelivered lines 2+3 refunded in bag');
        assert.equal(amountInDb(dbRows, 57), 1000 - cost1, 'undelivered lines 2+3 refunded in DB');
        assert(session.sentPackets.some((p) => p[0] === 0x25), 'failed basket sends ActionFailed');
        assert(warnings.some((msg) => /fixture_mid_basket_db_failure/.test(msg)), 'failure is logged');

        // Exact full-wallet spend where line 1 fails (Adena stack deleted to 0, then recreated by refund).
        const exactBalance = session.actor.backpack.fetchTotalAdena();
        const spiritPrice = prices.get(NG_SPIRITSHOT);
        const exactCount = Math.floor(exactBalance / spiritPrice);
        const exactProps = await createCharacterProps(9512, 'headless_char12', accountId, { adena: exactCount * spiritPrice });
        session.actor.destructor?.();
        session.setActor(structuredClone(exactProps));
        session.activeNpcTalk = { selfId: 7004 };
        BuyShop(session, ['buy-shop', 'npc']);
        const exactListId = session.activeNpcShop.listId;

        session.sentPackets.length = 0;
        await Purchase(session, buildPurchasePacket(exactListId, [[NG_SPIRITSHOT, exactCount]]));
        const refundedDb = await Database.fetchItems(9512);
        assert.equal(session.actor.backpack.fetchTotalAdena(), exactCount * spiritPrice, 'full-wallet failure recreates Adena in bag');
        assert.equal(amountInDb(refundedDb, 57), exactCount * spiritPrice, 'full-wallet failure recreates Adena in DB');
        assert(session.sentPackets.some((p) => p[0] === 0x25));

        // If the refund award itself resolves to false, PurchaseItems logs a refund failure warning.
        warnings.length = 0;
        const fakeWorld = {
            purchaseItem: async () => false
        };
        const failedResult = await PurchaseItems.call(
            fakeWorld,
            session,
            [{ selfId: NG_SPIRITSHOT, amount: 1 }],
            { prices: new Map([[NG_SPIRITSHOT, spiritPrice]]) }
        );
        assert.equal(failedResult, false);
        assert(warnings.some((msg) => /Purchase refund failed/.test(msg)), 'false refund award logs a warning');
    } finally {
        Database.setItemInstances = originalSetItemInstances;
        utils.infoWarn = originalWarn;
        session.actor?.destructor?.();
        session.setActor(null);
    }
}

async function testDestroyedSocketAbortsQueuedPurchaseAndSuppressesPackets() {
    const accountId = 'headless_9';
    const charProps = await createCharacterProps(9514, 'headless_char14', accountId, { adena: 10000 });
    const session = createRealSession(accountId);
    session.setActor(structuredClone(charProps));

    session.activeNpcTalk = { selfId: 7004 };
    BuyShop(session, ['buy-shop', 'npc']);
    const listId = session.activeNpcShop.listId;
    const soulshotCost = session.activeNpcShop.prices.get(NG_SOULSHOT) * 2;

    const firstEntered = deferred();
    const releaseFirst = deferred();
    const originalSetItemInstances = Database.setItemInstances;
    let gatedOnce = false;
    Database.setItemInstances = async (...args) => {
        if (!gatedOnce) {
            gatedOnce = true;
            firstEntered.resolve();
            await releaseFirst.promise;
        }
        return originalSetItemInstances.apply(Database, args);
    };

    try {
        const inFlight = Purchase(session, buildPurchasePacket(listId, [[NG_SOULSHOT, 2]]));
        await firstEntered.promise;

        // Queue a second purchase behind the active one, then destroy the socket before its turn runs.
        const queued = Purchase(session, buildPurchasePacket(listId, [[NG_SPIRITSHOT, 3]]));
        session.sentPackets.length = 0;
        session.socket.destroyed = true;

        releaseFirst.resolve();
        await Promise.all([inFlight, queued]);

        const dbRows = await Database.fetchItems(9514);
        assert.equal(amountInDb(dbRows, NG_SOULSHOT), 2, 'in-flight purchase finishes committing for paying actor');
        assert.equal(amountInDb(dbRows, NG_SPIRITSHOT), 0, 'queued purchase after socket destroy writes 0 items to DB');
        assert.equal(amountInBag(session.actor, NG_SPIRITSHOT), 0, 'queued purchase after socket destroy adds 0 items to bag');
        assert.equal(amountInDb(dbRows, 57), 10000 - soulshotCost, 'queued purchase after socket destroy deducts 0 Adena');
        assert.equal(session.actor.backpack.fetchTotalAdena(), 10000 - soulshotCost);
        assert.deepEqual(session.sentPackets, [], 'destroyed socket receives 0 packets from in-flight or aborted purchases');
    } finally {
        Database.setItemInstances = originalSetItemInstances;
        session.actor?.destructor?.();
        session.setActor(null);
    }
}

async function testConcurrentSlotCapNotBypassed() {
    const accountId = 'headless_3';
    const charProps = await createCharacterProps(9505, 'headless_char5', accountId, { adena: 0 });
    const session = createRealSession(accountId);
    session.setActor(structuredClone(charProps));
    const capacity = Limits.forActor(session.actor);
    assert.equal(capacity, 80, 'default non-dwarf inventory capacity is 80');

    AdminShop(session, ['admin-shop', 'weapon-none']);
    const listId = session.activeAdminShop.listId;
    assert(session.activeAdminShop.itemIds.has(SHORT_SWORD), 'weapon-none includes Short Sword');

    const firstEntered = deferred();
    const releaseFirst = deferred();
    const originalSetItemInstances = Database.setItemInstances;
    let gatedOnce = false;
    Database.setItemInstances = async (...args) => {
        if (!gatedOnce) {
            gatedOnce = true;
            firstEntered.resolve();
            await releaseFirst.promise;
        }
        return originalSetItemInstances.apply(Database, args);
    };

    try {
        session.sentPackets.length = 0;
        const first = Purchase(session, buildPurchasePacket(listId, [[SHORT_SWORD, 50]]));
        await firstEntered.promise;

        const second = Purchase(session, buildPurchasePacket(listId, [[SHORT_SWORD, 50]]));
        releaseFirst.resolve();
        await Promise.all([first, second]);

        const swordsInBag = session.actor.backpack.fetchItems().filter((item) => item.fetchSelfId() === SHORT_SWORD);
        const swordsInDb = (await Database.fetchItems(9505)).filter((row) => Number(row.selfId) === SHORT_SWORD);
        assert.equal(swordsInBag.length, 50, 'back-to-back Purchase cannot exceed 80-slot cap in bag');
        assert.equal(swordsInDb.length, 50, 'back-to-back Purchase cannot exceed 80-slot cap in DB');
        assert(session.sentPackets.some((packet) => packet[0] === 0x25), 'rejected second Purchase receives ActionFailed');

        session.sentPackets.length = 0;
        await Purchase(session, buildPurchasePacket(listId, [[SHORT_SWORD, 30]]));
        assert.equal(session.actor.backpack.fetchItems().length, 80);

        session.sentPackets.length = 0;
        await Purchase(session, buildPurchasePacket(listId, [[SHORT_SWORD, 1]]));
        assert.equal(session.actor.backpack.fetchItems().length, 80);
        assert.deepEqual(session.sentPackets.map((p) => p[0]), [0x25]);
    } finally {
        Database.setItemInstances = originalSetItemInstances;
        session.actor?.destructor?.();
        session.setActor(null);
    }
}

async function testConcurrentStackCapAndQueuedAdenaNotBypassed() {
    const accountId = 'headless_4';
    const charProps = await createCharacterProps(9506, 'headless_char6', accountId, {
        adena: 100,
        items: [{ selfId: NG_SOULSHOT, name: 'Soulshot: No Grade', amount: 1500000000 }]
    });
    const session = createRealSession(accountId);
    session.setActor(structuredClone(charProps));

    AdminShop(session, ['admin-shop', 'supply-soulshots']);
    const adminListId = session.activeAdminShop.listId;
    assert(session.activeAdminShop.itemIds.has(NG_SOULSHOT), 'supply-soulshots includes NG soulshot');

    const firstEntered = deferred();
    const releaseFirst = deferred();
    const originalUpdateAmount = Database.updateItemAmount;
    let gatedOnce = false;
    Database.updateItemAmount = async (...args) => {
        if (!gatedOnce) {
            gatedOnce = true;
            firstEntered.resolve();
            await releaseFirst.promise;
        }
        return originalUpdateAmount.apply(Database, args);
    };

    try {
        session.sentPackets.length = 0;
        const first = Purchase(session, buildPurchasePacket(adminListId, [[NG_SOULSHOT, 500000000]]));
        await firstEntered.promise;
        const second = Purchase(session, buildPurchasePacket(adminListId, [[NG_SOULSHOT, 500000000]]));
        releaseFirst.resolve();
        await Promise.all([first, second]);

        assert.equal(amountInBag(session.actor, NG_SOULSHOT), 2000000000, 'stack stays within Int32 in bag');
        assert.equal(amountInDb(await Database.fetchItems(9506), NG_SOULSHOT), 2000000000, 'stack stays within Int32 in DB');
        assert(session.sentPackets.some((packet) => packet[0] === 0x25), 'overflowing second Purchase gets ActionFailed');
    } finally {
        Database.updateItemAmount = originalUpdateAmount;
    }

    // Direct PurchaseItem defense-in-depth must also reject Int32 stack overflow.
    const originalWarn = utils.infoWarn;
    const warnings = [];
    utils.infoWarn = (prefix, ...args) => {
        if (prefix === 'GameServer') warnings.push(args.join(' '));
        else originalWarn(prefix, ...args);
    };
    try {
        const overflowResult = await World.purchaseItem(session, NG_SOULSHOT, 200000000);
        assert.equal(overflowResult, false, 'direct purchaseItem returns false on Int32 overflow');
        assert.equal(amountInBag(session.actor, NG_SOULSHOT), 2000000000, 'direct purchaseItem cannot overflow Int32 in bag');
        assert.equal(amountInDb(await Database.fetchItems(9506), NG_SOULSHOT), 2000000000, 'direct purchaseItem cannot overflow Int32 in DB');
        assert(warnings.some((msg) => /Int32/i.test(msg)), 'overflow refusal is logged');
    } finally {
        utils.infoWarn = originalWarn;
    }

    // Paid NPC purchase on the overweight 2B-soulshot character must be rejected by maxLoad.
    session.activeNpcTalk = { selfId: 7004 };
    BuyShop(session, ['buy-shop', 'npc']);
    const overweightListId = session.activeNpcShop.listId;
    session.sentPackets.length = 0;
    await Purchase(session, buildPurchasePacket(overweightListId, [[NG_SPIRITSHOT, 4]]));
    assert.equal(amountInBag(session.actor, NG_SPIRITSHOT), 0, 'overweight paid Purchase must be rejected by maxLoad');
    assert(session.sentPackets.some((packet) => packet[0] === 0x25), 'overweight paid Purchase must emit ActionFailed');
    session.actor?.destructor?.();
    session.setActor(null);

    // Hold the character queue on a non-overweight character so BOTH paid Purchases pass
    // the synchronous pre-check and exercise the inside-lock Adena re-validation against double-spending.
    const budgetProps = await createCharacterProps(9598, 'headless_char98', accountId, { adena: 100 });
    session.setActor(structuredClone(budgetProps));
    session.activeNpcTalk = { selfId: 7004 };
    BuyShop(session, ['buy-shop', 'npc']);
    const npcListId = session.activeNpcShop.listId;
    const spiritCost = session.activeNpcShop.prices.get(NG_SPIRITSHOT);
    assert(spiritCost * 4 <= 100 && spiritCost * 8 > 100, 'fixture budget affords exactly one 4x spiritshot order');

    const hold = deferred();
    const blocker = InventoryMutationQueue.run(session.actor.backpack, () => hold.promise);
    const firstPaid = Purchase(session, buildPurchasePacket(npcListId, [[NG_SPIRITSHOT, 4]]));
    const secondPaid = Purchase(session, buildPurchasePacket(npcListId, [[NG_SPIRITSHOT, 4]]));
    hold.resolve();
    await Promise.all([blocker, firstPaid, secondPaid]);

    try {
        assert.equal(amountInBag(session.actor, NG_SPIRITSHOT), 4, 'queued Adena re-check allows only one affordable order in bag');
        assert.equal(amountInDb(await Database.fetchItems(9598), NG_SPIRITSHOT), 4, 'queued Adena re-check allows only one affordable order in DB');
        assert.equal(session.actor.backpack.fetchTotalAdena(), 100 - spiritCost * 4, 'Adena matches single purchase');
        assert(session.actor.backpack.fetchTotalAdena() >= 0 && session.actor.backpack.fetchTotalAdena() <= MAX_INT32);
    } finally {
        session.actor?.destructor?.();
        session.setActor(null);
    }
}

async function testInventoryMutationQueueInvariants() {
    // 1. Synchronous hasPending + numeric/string ID normalization + self-deadlock-free re-entrant flushCharacter.
    const ownedBag = { ownerId: '9599' };
    const gate = deferred();
    let syncHasPending = false;
    let reentrantRan = false;
    let reentrantFlushCompleted = false;
    const order = [];

    const first = InventoryMutationQueue.run(ownedBag, async () => {
        syncHasPending = InventoryMutationQueue.hasPending(9599) && InventoryMutationQueue.hasPending('9599');
        order.push('first-start');
        await InventoryMutationQueue.run(ownedBag, async () => {
            reentrantRan = true;
            order.push('reentrant');
        });
        await InventoryMutationQueue.flushCharacter(9599);
        reentrantFlushCompleted = true;
        await gate.promise;
        order.push('first-end');
    });
    const second = InventoryMutationQueue.run({ ownerId: 9599 }, async () => {
        order.push('second');
    });
    gate.resolve();
    await Promise.all([first, second]);

    assert.equal(syncHasPending, true, 'hasPending is true synchronously during work prefix for numeric and string IDs');
    assert.equal(reentrantRan, true, 'nested run inside same async turn executes without deadlock');
    assert.equal(reentrantFlushCompleted, true, 'flushCharacter inside same active turn returns without self-deadlock');
    assert.deepEqual(order, ['first-start', 'reentrant', 'first-end', 'second']);
    assert.equal(InventoryMutationQueue.hasPending(9599), false);

    // 2. Leaked timer spawned inside turn 1 inherits ALS store but CANNOT bypass turn 2's active lock.
    const bag2 = { ownerId: 9600 };
    const turn2Gate = deferred();
    const leakLog = [];
    let leakedPromise = null;
    await InventoryMutationQueue.run(bag2, () => {
        leakedPromise = new Promise((resolve) => {
            setTimeout(() => {
                InventoryMutationQueue.run(bag2, () => {
                    leakLog.push('leaked-ran');
                }).then(resolve);
            }, 5);
        });
    });
    const turn2 = InventoryMutationQueue.run(bag2, async () => {
        leakLog.push('turn2-start');
        await new Promise((resolve) => setTimeout(resolve, 25));
        await turn2Gate.promise;
        leakLog.push('turn2-end');
    });
    turn2Gate.resolve();
    await Promise.all([turn2, leakedPromise]);
    assert.deepEqual(leakLog, ['turn2-start', 'turn2-end', 'leaked-ran'], 'leaked callback cannot bypass a later turn lock');

    // 3. Unowned backpacks (ownerId = 0 or '0') serialize and allow re-entrancy via WeakMap.
    const unownedBag = { ownerId: '0' };
    assert.equal(InventoryMutationQueue.hasPending('0'), false);
    const unownedOrder = [];
    const unownedGate = deferred();
    const u1 = InventoryMutationQueue.run(unownedBag, async () => {
        unownedOrder.push('u1-start');
        await InventoryMutationQueue.run(unownedBag, () => { unownedOrder.push('u1-reentrant'); });
        await unownedGate.promise;
        unownedOrder.push('u1-end');
    });
    const u2 = InventoryMutationQueue.run(unownedBag, () => { unownedOrder.push('u2'); });
    unownedGate.resolve();
    await Promise.all([u1, u2]);
    assert.deepEqual(unownedOrder, ['u1-start', 'u1-reentrant', 'u1-end', 'u2']);

    // 3b. Nullish or primitive backpack targets execute cleanly without WeakMap TypeErrors.
    assert.equal(await InventoryMutationQueue.run(null, () => 'null-ok'), 'null-ok');
    assert.equal(await InventoryMutationQueue.run(undefined, () => 'undef-ok'), 'undef-ok');
    assert.equal(await InventoryMutationQueue.run(42, () => 'prim-ok'), 'prim-ok');

    // 3c. target() resolves owned backpack, actor.fetchId() fallback, unowned bag, and nullish cleanly.
    assert.deepEqual(InventoryMutationQueue.target({ fetchId: () => 9610, backpack: {} }), { ownerId: 9610 });
    const ownedWithId = { ownerId: 9611 };
    assert.equal(InventoryMutationQueue.target({ fetchId: () => 9999, backpack: ownedWithId }), ownedWithId);
    assert.equal(InventoryMutationQueue.target(null), null);

    // 3d. runMany() acquires locks in deterministic ascending order (genuine AB-BA deadlock freedom),
    // deduplicates targets, holds both locks for flushCharacter, and releases cleanly on throw.
    const bagA = { ownerId: 9620 };
    const bagB = { ownerId: 9621 };
    const gateA = deferred();
    const gateB = deferred();
    const holdA = InventoryMutationQueue.run(bagA, () => gateA.promise);
    const holdB = InventoryMutationQueue.run(bagB, () => gateB.promise);
    const manyOrder = [];
    // Both opposing-order runMany calls enqueue while A and B are separately held:
    // without deterministic sorting, m1 would take B and block on A while m2 takes A and blocks on B.
    const m1 = InventoryMutationQueue.runMany([bagB, bagA, bagB], async () => {
        manyOrder.push('m1-start');
        assert.equal(InventoryMutationQueue.hasPending(9620), true);
        assert.equal(InventoryMutationQueue.hasPending(9621), true);
        await Promise.resolve();
        manyOrder.push('m1-end');
    });
    const m2 = InventoryMutationQueue.runMany([bagA, bagB], async () => {
        manyOrder.push('m2-start');
        await Promise.resolve();
        manyOrder.push('m2-end');
    });
    let flushBDone = false;
    const flushB = InventoryMutationQueue.flushCharacter(9621).then(() => { flushBDone = true; });
    await Promise.resolve();
    assert.equal(flushBDone, false, 'flushCharacter(B) waits while runMany holds lock');
    gateA.resolve();
    gateB.resolve();
    await Promise.race([
        Promise.all([holdA, holdB, m1, m2, flushB]),
        new Promise((_, reject) => setTimeout(() => reject(new Error('runMany AB-BA deadlock timeout')), 2000))
    ]);
    assert.equal(flushBDone, true);
    assert.deepEqual(manyOrder, ['m1-start', 'm1-end', 'm2-start', 'm2-end']);
    assert.equal(InventoryMutationQueue.hasPending(9620), false);
    assert.equal(InventoryMutationQueue.hasPending(9621), false);

    // hasPending(actorOrBag) also reports unowned bags.
    {
        const unownedPendingBag = {};
        const unownedPendingGate = deferred();
        const unownedPendingHold = InventoryMutationQueue.run(unownedPendingBag, () => unownedPendingGate.promise);
        assert.equal(InventoryMutationQueue.hasPending(unownedPendingBag), true);
        assert.equal(InventoryMutationQueue.hasPending({ backpack: unownedPendingBag }), true);
        unownedPendingGate.resolve();
        await unownedPendingHold;
        assert.equal(InventoryMutationQueue.hasPending(unownedPendingBag), false);
    }

    await assert.rejects(
        InventoryMutationQueue.runMany([bagA, bagB], () => { throw new Error('sync-boom'); }),
        /sync-boom/
    );
    assert.equal(InventoryMutationQueue.hasPending(9620), false, 'sync throw in runMany releases lock A');
    assert.equal(InventoryMutationQueue.hasPending(9621), false, 'sync throw in runMany releases lock B');

    // 3e. Async mutators (Enchant, Crystallize, RecipeCrafting, PersonalWarehouse, BotTradeService) serialize on InventoryMutationQueue.
    const BotTradeService = invoke('GameServer/Bot/BotTradeService');
    const Enchant = invoke('GameServer/Enchant');
    const Crystallize = invoke('GameServer/Crystallize');
    const RecipeCrafting = invoke('GameServer/Crafting/RecipeCrafting');
    const PersonalWarehouse = invoke('GameServer/Warehouse/PersonalWarehouse');
    const CharacterWriteQueue = invoke('GameServer/Persistence/CharacterWriteQueue');
    const qAccount = 'headless_20';
    const qProps = await createCharacterProps(9520, 'headless_char20', qAccount, { adena: 10000 });
    const qSession = createRealSession(qAccount);
    qSession.setActor(structuredClone(qProps));
    const qActor = qSession.actor;
    const origWarn2 = utils.infoWarn;
    const origFlush2 = CharacterWriteQueue.flushCharacter;
    utils.infoWarn = () => {};
    try {
        // Enchant serializes concurrent requests so duplicate confirm sees activeEnchantItem === null
        const scrollRow = Number((await Database.setItem(9520, { selfId: 955, name: 'Scroll: Enchant Weapon (D)', amount: 2, equipped: false, slot: 0 })).insertId);
        const dWeaponTpl = DataCache.items.find((it) => String(it?.etc?.rank || '').toLowerCase() === 'd'
            && Number(it?.etc?.cristals || 0) > 0 && String(it?.template?.kind || '').startsWith('Weapon.'));
        const wepRow = Number((await Database.setItem(9520, { selfId: dWeaponTpl.selfId, name: dWeaponTpl.template.name, amount: 1, equipped: false, slot: 7 })).insertId);
        qActor.backpack.insertItem(scrollRow, 955, { amount: 2 });
        qActor.backpack.insertItem(wepRow, dWeaponTpl.selfId, { amount: 1, enchant: 0 });
        qSession.activeEnchantItem = { itemId: scrollRow, selfId: 955 };
        let pendingDuringEnchant = false;
        const origEnchantDb = Database.enchantInventoryItem;
        const enchantGate = deferred();
        const enchantEntered = deferred();
        Database.enchantInventoryItem = async (...args) => {
            pendingDuringEnchant = InventoryMutationQueue.hasPending(9520);
            enchantEntered.resolve();
            await enchantGate.promise;
            return origEnchantDb.apply(Database, args);
        };
        try {
            const firstEnchant = Enchant.enchant(qSession, wepRow, { rng: () => 0 });
            await enchantEntered.promise;
            const secondEnchant = Enchant.enchant(qSession, wepRow, { rng: () => 0 });
            enchantGate.resolve();
            const [r1, r2] = await Promise.all([firstEnchant, secondEnchant]);
            assert.equal(pendingDuringEnchant, true, 'Enchant.enchant holds InventoryMutationQueue');
            assert.equal(r1.ok, true);
            assert.equal(r2.ok, false, 'serialized duplicate Enchant sees cleared activeEnchantItem');
            assert.equal(qActor.backpack.fetchItemRaw(wepRow).fetchEnchantLevel(), 1);
        } finally {
            enchantGate.resolve();
            Database.enchantInventoryItem = origEnchantDb;
        }

        // Crystallize holds InventoryMutationQueue during flush
        qActor.skillset = { fetchSkill: (id) => (id === 248 ? { fetchLevel: () => 5 } : null) };
        let pendingDuringCryst = false;
        CharacterWriteQueue.flushCharacter = async (id) => {
            if (Number(id) === 9520) pendingDuringCryst = InventoryMutationQueue.hasPending(9520);
            return origFlush2(id);
        };
        assert.equal(await Crystallize.crystallize(qSession, wepRow, 1), true);
        assert.equal(pendingDuringCryst, true, 'Crystallize holds InventoryMutationQueue during flush');

        // RecipeCrafting holds InventoryMutationQueue and waits behind an active turn
        const stemRow = Number((await Database.setItem(9520, { selfId: 1864, name: 'Stem', amount: 8, equipped: false, slot: 0 })).insertId);
        const oreRow = Number((await Database.setItem(9520, { selfId: 1869, name: 'Iron Ore', amount: 4, equipped: false, slot: 0 })).insertId);
        qActor.backpack.insertItem(stemRow, 1864, { amount: 8 });
        qActor.backpack.insertItem(oreRow, 1869, { amount: 4 });
        qActor.backpack.fetchDwarvenCraftLevel = () => 6;
        qActor.backpack.fetchRecipeBook = () => [{ recipeId: 1 }];
        qActor.setMp(500);
        const craftOrder = [];
        const craftGate = deferred();
        let pendingDuringCraft = false;
        CharacterWriteQueue.flushCharacter = async (id) => {
            if (Number(id) === 9520) {
                pendingDuringCraft = InventoryMutationQueue.hasPending(9520);
                craftOrder.push('craft-flush');
            }
            return origFlush2(id);
        };
        const outerHold = InventoryMutationQueue.run(qActor.backpack, async () => {
            craftOrder.push('outer-start');
            await craftGate.promise;
            craftOrder.push('outer-end');
        });
        const craftPromise = RecipeCrafting.craftSelf(qSession, 1, () => 0);
        await Promise.resolve();
        assert.deepEqual(craftOrder, ['outer-start'], 'RecipeCrafting waits until prior InventoryMutationQueue turn finishes');
        craftGate.resolve();
        assert.equal(await craftPromise, true);
        await outerHold;
        assert.equal(pendingDuringCraft, true, 'RecipeCrafting holds InventoryMutationQueue during flush');
        assert.deepEqual(craftOrder, ['outer-start', 'outer-end', 'craft-flush']);

        // PersonalWarehouse.deposit holds InventoryMutationQueue and rebinds backpack after .filter(...)
        const origNpc = World.npc;
        World.npc = {
            spawns: [{
                fetchId: () => 55001, fetchSelfId: () => 7086, fetchTitle: () => 'Warehouse Keeper',
                fetchLocX: () => qActor.fetchLocX(), fetchLocY: () => qActor.fetchLocY(), fetchLocZ: () => qActor.fetchLocZ()
            }]
        };
        qSession.activeNpcTalk = { selfId: 7086, objectId: 55001 };
        qSession.activeWarehouse = { type: 'personal', mode: 'deposit' };
        let pendingDuringWh = false;
        CharacterWriteQueue.flushCharacter = async (id) => {
            if (Number(id) === 9520) pendingDuringWh = InventoryMutationQueue.hasPending(9520);
            return origFlush2(id);
        };
        try {
            const stemItem = qActor.backpack.fetchItemRaw(stemRow);
            const oreItem = qActor.backpack.fetchItemRaw(oreRow);
            await PersonalWarehouse.deposit(qSession, [{ objectId: stemRow, amount: stemItem.fetchAmount() }]);
            assert.equal(pendingDuringWh, true, 'PersonalWarehouse.deposit holds InventoryMutationQueue');
            assert.equal(qActor.backpack.fetchItemRaw(stemRow), undefined, 'deposited stack removed from backpack');
            const revAfterWh = Number(qActor.backpack.inventoryRevision || 0);
            oreItem.setAmount(oreItem.fetchAmount() - 1);
            assert.equal(Number(qActor.backpack.inventoryRevision || 0), revAfterWh + 1,
                'PersonalWarehouse.deposit rebinds backpack items via Item.bindInventory');
        } finally {
            World.npc = origNpc;
        }

        // BotTradeService.commit serializes both actors via runMany and aborts cleanly if leaving while queued
        const botProps = await createCharacterProps(9521, 'headless_char21', 'bot_headless21', { adena: 2000 });
        const botSession = createRealSession('bot_headless21');
        botSession.partyCompanion = true;
        botSession.followPlayerSession = qSession;
        botSession.setActor(structuredClone(botProps));
        try {
            const botActor = botSession.actor;
            const adenaRow = botActor.backpack.fetchItemFromSelfId(57);
            assert.equal(BotTradeService.startBotTrade(botSession, qSession).ok, true);
            assert.equal(BotTradeService.offerBotItem(botSession, adenaRow.fetchId(), 50).ok, true);
            const tradeGate = deferred();
            const tradeOrder = [];
            const priorTurn = InventoryMutationQueue.run(qActor.backpack, async () => {
                tradeOrder.push('prior-start');
                await tradeGate.promise;
                tradeOrder.push('prior-end');
            });
            const tradeCommit = BotTradeService.commit(qSession);
            qSession.characterLeaving = true;
            tradeGate.resolve();
            const [tradeResult] = await Promise.all([tradeCommit, priorTurn]);
            assert.equal(tradeResult.ok, false);
            assert.equal(tradeResult.reason, 'leaving');
            assert.equal(qSession.activeTrade, null);
            assert.equal(botSession.activeTrade, null);
            assert.deepEqual(tradeOrder, ['prior-start', 'prior-end']);
        } finally {
            qSession.characterLeaving = false;
            botSession.actor?.destructor?.();
            botSession.setActor(null);
        }

        // Cross-actor switch while queued in Enchant and PersonalWarehouse aborts without clobbering actorB
        const altProps = await createCharacterProps(9522, 'headless_char22', qAccount, { adena: 500 });
        const origNpc2 = World.npc;
        World.npc = {
            spawns: [{
                fetchId: () => 55001, fetchSelfId: () => 7086, fetchTitle: () => 'Warehouse Keeper',
                fetchLocX: () => qActor.fetchLocX(), fetchLocY: () => qActor.fetchLocY(), fetchLocZ: () => qActor.fetchLocZ()
            }]
        };
        try {
            const switchGate = deferred();
            const holdFirst = InventoryMutationQueue.run(qActor.backpack, () => switchGate.promise);
            const queuedEnchant = Enchant.enchant(qSession, wepRow, { rng: () => 0 });
            const queuedWh = PersonalWarehouse.deposit(qSession, [{ objectId: oreRow, amount: 1 }]);
            qSession.setActor(structuredClone(altProps));
            qSession.activeEnchantItem = { itemId: 123456, selfId: 955 };
            qSession.activeNpcTalk = { selfId: 7086, objectId: 55001 };
            qSession.activeWarehouse = { type: 'personal', mode: 'deposit' };
            qSession.sentPackets.length = 0;
            switchGate.resolve();
            const [encRes] = await Promise.all([queuedEnchant, holdFirst]);
            await assert.rejects(queuedWh, /warehouse NPC is no longer active/);
            assert.equal(encRes.ok, false, 'queued Enchant aborts after actor switch');
            assert.deepEqual(qSession.activeEnchantItem, { itemId: 123456, selfId: 955 },
                'queued Enchant for actorA must not wipe actorB activeEnchantItem');
            assert.deepEqual(qSession.sentPackets, [], 'actorB receives no failure packets from actorA queued Enchant');

            // WarehouseDeposit during actor-detach (e.g. Logout during resolveClan) neither throws nor sends stale packets
            const WarehouseDeposit = invoke('GameServer/Network/Request/WarehouseDeposit');
            const ClanWarehouse = invoke('GameServer/Warehouse/ClanWarehouse');
            const origClanDeposit = ClanWarehouse.deposit;
            const depositGate = deferred();
            ClanWarehouse.deposit = async () => { await depositGate.promise; return []; };
            try {
                qSession.activeWarehouse = { type: 'clan', mode: 'deposit', clanId: 1 };
                qSession.sentPackets.length = 0;
                const pkt = Buffer.alloc(13);
                pkt[0] = 0x31;
                pkt.writeInt32LE(1, 1);
                pkt.writeInt32LE(1, 5);
                pkt.writeInt32LE(1, 9);
                const pendingDep = WarehouseDeposit(qSession, pkt);
                qSession.setActor(null);
                depositGate.resolve();
                await pendingDep;
                assert.deepEqual(qSession.sentPackets, [], 'WarehouseDeposit sends no packets after actor detach');
            } finally {
                depositGate.resolve();
                ClanWarehouse.deposit = origClanDeposit;
            }

            // PetInventory.autoFeedMounted serializes through InventoryMutationQueue
            const PetInventory = invoke('GameServer/Pets/PetInventory');
            const PetRuntime = invoke('GameServer/Pets/PetRuntime');
            const origPersist = PetRuntime.persist;
            const origFeedMounted = Database.feedMountedPet;
            const feedActor = qActor;
            const feedSession = {
                accountId: qAccount,
                actor: feedActor,
                characterLeaving: false,
                sentPackets: [],
                dataSendToMe(p) { this.sentPackets.push(p); }
            };
            const foodRow = Number((await Database.setItem(9520, { selfId: 2515, name: 'Wolf Food', amount: 3, equipped: false, slot: 0 })).insertId);
            feedActor.backpack.insertItem(foodRow, 2515, { amount: 3 });
            feedActor.mounted = true;
            const mockPet = {
                ownerSession: feedSession,
                petData: { dead: false, expired: false },
                fetchSelfId: () => 12077,
                fetchPetControlItemObjectId: () => 77777,
                setCurrentFeed() {}
            };
            feedActor.pet = mockPet;
            let pendingDuringAutoFeed = false;
            PetRuntime.persist = () => Promise.resolve();
            Database.feedMountedPet = async () => {
                pendingDuringAutoFeed = InventoryMutationQueue.hasPending(9520);
                return { remaining: 2, currentFeed: 500 };
            };
            try {
                await PetInventory.autoFeedMounted(mockPet);
                assert.equal(pendingDuringAutoFeed, true, 'PetInventory.autoFeedMounted holds InventoryMutationQueue');
                assert.equal(feedActor.backpack.fetchItemRaw(foodRow).fetchAmount(), 2);
            } finally {
                PetRuntime.persist = origPersist;
                Database.feedMountedPet = origFeedMounted;
                feedActor.mounted = false;
                feedActor.pet = null;
            }
        } finally {
            World.npc = origNpc2;
            qActor.destructor?.();
        }
    } finally {
        CharacterWriteQueue.flushCharacter = origFlush2;
        utils.infoWarn = origWarn2;
        qSession.actor?.destructor?.();
        qSession.setActor(null);
    }

    // 4. Unknown selfId in World.purchaseItem rejects cleanly without wedging the character queue.
    const accountId = 'headless_8';
    const charProps = await createCharacterProps(9513, 'headless_char13', accountId, { adena: 0 });
    const session = createRealSession(accountId);
    session.setActor(structuredClone(charProps));
    const originalWarn = utils.infoWarn;
    utils.infoWarn = () => {};
    try {
        const badResult = await World.purchaseItem(session, 99999999, 1);
        assert.equal(badResult, false, 'unknown selfId resolves to false instead of hanging');
        await World.purchaseItem(session, NG_SOULSHOT, 5);
        assert.equal(amountInBag(session.actor, NG_SOULSHOT), 5, 'subsequent award succeeds cleanly after unknown selfId');
    } finally {
        utils.infoWarn = originalWarn;
        session.actor?.destructor?.();
        session.setActor(null);
    }
}

async function testSessionSetActorAndResetClearTransientStates() {
    const accountId = 'headless_5';
    const charAProps = await createCharacterProps(9507, 'headless_char7', accountId, { adena: 1000 });
    const charBProps = await createCharacterProps(9508, 'headless_char8', accountId, { adena: 1000 });
    const session = createRealSession(accountId);
    const cloneProps = (props) => structuredClone(props);
    session.setActor(cloneProps(charAProps));

    const transientFields = {
        activeNpcTalk: { selfId: 7004, objectId: 101 },
        activeNpcShop: { listId: 7, itemIds: new Set([NG_SOULSHOT]), prices: new Map([[NG_SOULSHOT, 8]]) },
        activeNpcSellShop: { items: new Map() },
        activeAdminShop: { listId: 8, category: 'weapon-none', itemIds: new Set([SHORT_SWORD]) },
        activeMerchantTrade: { listId: 0, store: { storeType: 1, items: [] }, merchant: {} },
        activeWarehouse: { type: 'personal', mode: 'deposit' },
        activeEnchantItem: { scrollId: 1, targetId: 2 },
        viewedPrivateStoreSeller: { fetchId: () => 555 },
        afkTradeDraft: 1,
        activeMultiSell: { listId: 100, npcObjectId: 101 },
        activeWeaponSA: { token: 'abc' },
        activeCrystallization: { token: 'def' },
        activePetExchange: { token: 'ghi', objectId: 101 },
        pendingPartyInvite: { fromSession: {} },
        pendingClanInvite: { clanId: 1 }
    };

    const seedAll = () => {
        Object.assign(session, transientFields);
        session.clanAlliancePage = 3;
        session.nextPurchaseListId = 42;
    };

    try {
        // Null purchaseOptions must be rejected cleanly instead of throwing.
        session.sentPackets.length = 0;
        assert.equal(PurchaseItems.call(World, session, [{ selfId: NG_SOULSHOT, amount: 1 }], null), false);
        assert.deepEqual(session.sentPackets.map((p) => p[0]), [0x25]);

        // 1. Session.setActor(null) clears actor + all transient states while preserving monotonic listId counter.
        seedAll();
        session.actor?.destructor?.();
        session.setActor(null);
        assert.equal(session.actor, null, 'setActor(null) detaches actor');
        assert.equal(session.characterId, null, 'setActor(null) clears characterId');
        assert.equal(session.characterName, null, 'setActor(null) clears characterName');
        for (const key of Object.keys(transientFields)) {
            assert.equal(session[key], null, `setActor(null) must clear ${key}`);
        }
        assert.equal(session.clanAlliancePage, undefined, 'setActor(null) clears clanAlliancePage');
        assert.equal(session.nextPurchaseListId, 42, 'setActor(null) preserves monotonic nextPurchaseListId');

        // 2. Session.setActor(charB) clears all transient interaction states before attaching charB.
        session.setActor(cloneProps(charAProps));
        seedAll();
        session.actor?.destructor?.();
        session.setActor(cloneProps(charBProps));
        assert.equal(session.actor.fetchId(), 9508, 'setActor(charB) attaches charB');
        for (const key of Object.keys(transientFields)) {
            assert.equal(session[key], null, `setActor(charB) must clear ${key}`);
        }
        assert.equal(session.clanAlliancePage, undefined, 'setActor(charB) clears clanAlliancePage');
        assert.equal(session.nextPurchaseListId, 42, 'setActor(charB) preserves monotonic nextPurchaseListId');

        // 3. Direct NativeUiSession.reset(session) clears all transient interaction states too.
        seedAll();
        NativeUiSession.reset(session);
        for (const key of Object.keys(transientFields)) {
            assert.equal(session[key], null, `NativeUiSession.reset must clear ${key}`);
        }
        assert.equal(session.clanAlliancePage, undefined, 'NativeUiSession.reset clears clanAlliancePage');
        assert.equal(session.nextPurchaseListId, 42, 'NativeUiSession.reset preserves monotonic nextPurchaseListId');

        // 4. Char A opens AdminShop, switches to Char B, and Char B cannot buy from Char A's AdminShop.
        session.actor?.destructor?.();
        session.setActor(cloneProps(charAProps));
        AdminShop(session, ['admin-shop', 'weapon-none']);
        const adminListId = session.activeAdminShop.listId;
        assert(adminListId > 42, 'new shop listId advances monotonically past previous character listId');
        session.actor?.destructor?.();
        session.setActor(cloneProps(charBProps));
        session.sentPackets.length = 0;
        await Purchase(session, buildPurchasePacket(adminListId, [[SHORT_SWORD, 1]]));
        assert.deepEqual(session.sentPackets.map((p) => p[0]), [0x25], 'charB cannot use charA AdminShop');
        assert.equal(amountInBag(session.actor, SHORT_SWORD), 0);
    } finally {
        session.actor?.destructor?.();
        session.setActor(null);
    }
}

async function main() {
    await Database.init();
    try {
        await testImmediateDeliveryAndGatedRestartFlush();
        await testLogoutFlushesPendingPurchaseAndAbortsQueuedPurchase();
        await testMidFlightMultiItemSwitchPinsPayingActor();
        await testPartialFailureRefundsUndeliveredAdena();
        await testDestroyedSocketAbortsQueuedPurchaseAndSuppressesPackets();
        await testConcurrentSlotCapNotBypassed();
        await testConcurrentStackCapAndQueuedAdenaNotBypassed();
        await testInventoryMutationQueueInvariants();
        await testSessionSetActorAndResetClearTransientStates();
    } finally {
        await Database.close();
        fs.rmSync(isolated.directory, { recursive: true, force: true });
    }
    console.log('Purchase synchronization, inventory bounds, and session reset checks passed');
}

main().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
