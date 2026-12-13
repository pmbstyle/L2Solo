const assert = require('node:assert/strict');
const { createWorld, Service, Database, DataCache } = require('./helpers/c4QuestHarness');
const Actor = invoke('GameServer/Actor/Actor');
const Exchange = invoke('GameServer/World/Generics/NpcBypasses/DiamondExchange');
const World = invoke('GameServer/World/World');
const WriteQueue = invoke('GameServer/Persistence/CharacterWriteQueue');

function deferred() {
    let resolve;
    const promise = new Promise(done => { resolve = done; });
    return { promise, resolve };
}

const inventory = actor => actor.backpack.fetchItems().map(item => ({
    id: item.fetchId(), selfId: item.fetchSelfId(), amount: item.fetchAmount()
})).sort((a, b) => a.id - b.id);

async function run() {
    const world = await createWorld([710201, 710202, 710203, 710204, 710205, 710206, 710207]
        .map(id => ({ id, classId: 1, level: 40 })), 'diamond-exchange-session-race');
    const npc = { fetchId: () => 170080, fetchSelfId: () => 7080, isDead: () => false,
        fetchLocX: () => 0, fetchLocY: () => 0, fetchLocZ: () => 0 };
    World.npc = { spawns: [npc] };
    const talk = () => ({ selfId: npc.fetchSelfId(), objectId: npc.fetchId() });
    async function sessionFor(id, diamonds = 16) {
        const session = await world.session(id);
        if (diamonds) await Service.giveItem(session, 7562, diamonds);
        const row = await world.character(id);
        const template = DataCache.classTemplates.find(item => item.classId === row.classId);
        session.actor = new Actor(session, { ...row, ...utils.crushOb(template), id,
            name: row.name, username: row.username, level: row.level, classId: row.classId,
            locX: 0, locY: 0, locZ: 0, head: 0, title: '', isActive: 1,
            items: await Database.fetchItems(id), paperdoll: utils.tupleAlloc(16, {}) });
        session.activeNpcTalk = talk();
        session.packets.length = 0;
        return session;
    }
    async function whileDatabaseWaits(session, change) {
        const id = session.actor.fetchId(), entered = deferred(), release = deferred();
        Database.registerCharacterWriteFlush(async characterId => {
            if (characterId === id) { entered.resolve(); await release.promise; }
            await WriteQueue.flushCharacter(characterId);
        });
        const pending = Exchange(session, ['diamond-exchange', '7126']);
        try {
            await entered.promise;
            change();
            release.resolve();
            await pending;
        } finally {
            release.resolve();
            Database.registerCharacterWriteFlush(WriteQueue.flushCharacter);
        }
    }
    try {
        const replacement = await sessionFor(710202, 11);
        await Service.giveItem(replacement, 7126, 2);
        const replacementBag = inventory(replacement.actor);
        const replacementRows = await Database.fetchItems(710202);

        const pending = await sessionFor(710201), originalActor = pending.actor;
        const originalBag = inventory(originalActor);
        await whileDatabaseWaits(pending, () => {
            pending.actor = replacement.actor;
            pending.activeNpcTalk = null;
        });
        assert.deepEqual(inventory(replacement.actor), replacementBag,
            'late exchange rows cannot insert another character\'s physical item IDs');
        assert.deepEqual(await Database.fetchItems(710202), replacementRows);
        assert.equal(pending.packets.length, 0, 'the replacement character receives no old inventory, receipt, HTML or failure packets');
        assert.deepEqual(inventory(originalActor), originalBag, 'the detached actor is not refreshed');
        assert.equal(await world.amount(710201, 7562), 8);
        assert.equal(await world.amount(710201, 7126), 1, 'the accepted transaction remains committed for its original character');
        const reconnected = await world.session(710201);
        assert.equal(reconnected.actor.backpack.fetchItemFromSelfId(7126).fetchAmount(), 1,
            'reconnecting loads the original character\'s committed scroll');

        const queued = await sessionFor(710203), queueGate = deferred();
        queued.questMutationTail = queueGate.promise;
        const queuedExchange = Exchange(queued, ['diamond-exchange', '7126']);
        // Keep the valid NPC context so this scenario requires an actor guard.
        queued.actor = replacement.actor;
        queueGate.resolve();
        await queuedExchange;
        assert.equal(await world.amount(710203, 7562), 16, 'a retired queued request never starts an exchange');
        assert.equal(await world.amount(710203, 7126), 0);
        assert.deepEqual(await Database.fetchItems(710202), replacementRows);
        assert.deepEqual(inventory(replacement.actor), replacementBag);
        assert.equal(queued.packets.length, 0);

        const changedTalk = await sessionFor(710204), talkGate = deferred();
        changedTalk.questMutationTail = talkGate.promise;
        const queuedTalk = Exchange(changedTalk, ['diamond-exchange', '7126']);
        changedTalk.activeNpcTalk = talk();
        talkGate.resolve();
        await queuedTalk;
        assert.equal(await world.amount(710204, 7562), 16, 'a queued request cannot use a newer NPC dialogue');
        assert.equal(changedTalk.packets.length, 0);

        const failed = await sessionFor(710205, 0);
        await whileDatabaseWaits(failed, () => {
            failed.actor = replacement.actor;
            failed.activeNpcTalk = null;
        });
        assert.equal(failed.packets.length, 0, 'a late SQL refusal sends no failure or stale NPC page to the replacement');
        assert.equal(await world.amount(710205, 7126), 0);
        assert.deepEqual(inventory(replacement.actor), replacementBag);

        const closedTalk = await sessionFor(710206);
        await whileDatabaseWaits(closedTalk, () => { closedTalk.activeNpcTalk = null; });
        assert.equal(closedTalk.actor.backpack.fetchItemFromSelfId(7562).fetchAmount(), 8);
        assert.equal(closedTalk.actor.backpack.fetchItemFromSelfId(7126).fetchAmount(), 1,
            'a committed exchange still refreshes the current actor when its NPC dialogue closes');
        assert(!closedTalk.packets.some(packet => packet[0] === 0x0f), 'a closed NPC page is not reopened');

        const control = await sessionFor(710207);
        let controlVitals = 0;
        control.actor.statusUpdateVitals = target => { if (target === control.actor) controlVitals++; };
        const revBeforeControl = Number(control.actor.backpack.inventoryRevision || 0);
        await Exchange(control, ['diamond-exchange', '7126']);
        assert.equal(await world.amount(710207, 7562), 8);
        assert.equal(control.actor.backpack.fetchItemFromSelfId(7126).fetchAmount(), 1);
        assert.match(world.page(control), /Received/);
        assert.equal(controlVitals, 1, 'diamond exchange refreshes actor vitals/load');
        assert(Number(control.actor.backpack.inventoryRevision || 0) > revBeforeControl);
        // Non-vacuous bindInventory check: exact depletion of the remaining 8 diamonds replaces
        // backpack.items via .filter(...) while updating the ALREADY-EXISTING scroll stack via
        // setAmount (no insertItem runs). Item.bindInventory must rebind the new array.
        const scrollItem = control.actor.backpack.fetchItemFromSelfId(7126);
        await Exchange(control, ['diamond-exchange', '7126']);
        assert.equal(await world.amount(710207, 7562), 0);
        assert.equal(scrollItem.fetchAmount(), 2);
        const revAfterDeplete = Number(control.actor.backpack.inventoryRevision || 0);
        scrollItem.setAmount(3);
        assert.equal(Number(control.actor.backpack.inventoryRevision || 0), revAfterDeplete + 1,
            'exact diamond depletion + existing scroll update must rebind backpack items');
        scrollItem.setAmount(2);
        await Database.updateItemAmount(710207, scrollItem.fetchId(), 1);
        scrollItem.setAmount(1);
        assert.deepEqual(await Database.fetchItems(710202), replacementRows);

        // Detached dead original actor after actor-switch during flush must abort without leaking ActionFailed
        // onto the replacement character's session (Actor.prototype.isDead sends ActionFailed side-effectfully).
        const deadSwitch = await sessionFor(710205, 16);
        const deadOriginal = deadSwitch.actor;
        await whileDatabaseWaits(deadSwitch, () => {
            deadOriginal.state.setDead(true);
            deadSwitch.actor = replacement.actor;
            deadSwitch.activeNpcTalk = null;
        });
        assert.equal(deadSwitch.packets.length, 0, 'dead detached actor must not leak ActionFailed onto replacement session');
        assert.equal(await world.amount(710205, 7562), 16, 'dead actor during flush aborts diamond exchange');
        assert.equal(await world.amount(710205, 7126), 0);

        // State guards: trade, enchant, private store, combat, ephemeral, offline, leaving
        await Service.giveItem(control, 7562, 72);
        const guardedCases = [
            [() => { control.activeTrade = { state: 'open' }; }, () => { delete control.activeTrade; }],
            [() => { control.botTrade = {}; }, () => { delete control.botTrade; }],
            [() => { control.activeEnchantItem = {}; }, () => { delete control.activeEnchantItem; }],
            [() => { control.actor.fetchPrivateStoreType = () => 1; }, () => { delete control.actor.fetchPrivateStoreType; }],
            [() => { control.actor.state.fetchCombats = () => true; }, () => { control.actor.state.fetchCombats = () => false; }],
            [() => { control.persistenceMode = 'ephemeral'; }, () => { delete control.persistenceMode; }],
            [() => { control.actor.fetchIsOnline = () => false; }, () => { delete control.actor.fetchIsOnline; }]
        ];
        for (const [block, unblock] of guardedCases) {
            const beforeDiamonds = await world.amount(710207, 7562);
            block();
            await Exchange(control, ['diamond-exchange', '7126']);
            unblock();
            assert.equal(await world.amount(710207, 7562), beforeDiamonds, 'guarded diamond exchange must not deduct diamonds');
        }
        control.characterLeaving = true;
        control.packets.length = 0;
        await Exchange(control, ['diamond-exchange', '7126']);
        assert.equal(control.packets.length, 0, 'leaving session receives no diamond exchange packets');
        delete control.characterLeaving;

        // Weight limit (+30 mass for Scroll 7126) rejects when load + 30 > fetchMaxLoad
        const beforeWeightDiamonds = await world.amount(710207, 7562);
        const currentBagMass = control.actor.backpack.fetchItems().reduce((sum, entry) => sum + Number(entry.fetchMass?.() || 0) * Number(entry.fetchAmount?.() || 0), 0);
        control.actor.fetchMaxLoad = () => currentBagMass + 10;
        await Exchange(control, ['diamond-exchange', '7126']);
        assert.equal(await world.amount(710207, 7562), beforeWeightDiamonds, 'weight limit must block diamond exchange');
        delete control.actor.fetchMaxLoad;

        // MAX_INT32 stack overflow rejects both in bypass and direct SQLite
        await Database.updateItemAmount(710207, scrollItem.fetchId(), 2147483647);
        scrollItem.setAmount(2147483647);
        await Exchange(control, ['diamond-exchange', '7126']);
        assert.equal(await world.amount(710207, 7126), 2147483647, 'bypass blocks MAX_INT32 scroll overflow');
        await assert.rejects(Database.exchangeDimensionalDiamond(710207, 7126), /stack overflow/);

        // Slot limit: 80/80 non-dwarf cannot add a new scroll slot (even with a legacy 0-amount ghost row),
        // unless depleting the diamond stack frees a slot
        control.actor.fetchMaxLoad = () => 500000;
        const diamondRowId = control.actor.backpack.fetchItemFromSelfId(7562).fetchId();
        await Database.deleteItem(710207, scrollItem.fetchId());
        control.actor.backpack.items = control.actor.backpack.items.filter(entry => entry.fetchId() !== scrollItem.fetchId());
        await Database.execute([`INSERT INTO items(selfId,name,amount,equipped,slot,characterId) VALUES (7126,'Ghost Scroll',0,0,0,710207)`]);
        const neededFillers = 80 - control.actor.backpack.fetchItems().length;
        for (let i = 0; i < neededFillers; i += 1) {
            const added = await Database.setItem(710207, { selfId: 1, name: 'Short Sword', amount: 1, equipped: false, slot: 0 });
            control.actor.backpack.insertItem(Number(added.insertId), 1, { amount: 1 });
        }
        assert.equal(control.actor.backpack.fetchItems().length, 80);
        await assert.rejects(Database.exchangeDimensionalDiamond(710207, 7126), /Inventory is full/);
        const diamondsAtFull = await world.amount(710207, 7562);
        await Exchange(control, ['diamond-exchange', '7126']);
        assert.equal(await world.amount(710207, 7562), diamondsAtFull, 'bypass enforces 80-slot limit when diamonds are not depleted');

        // Exact cost (8 diamonds) frees 1 slot -> succeeds even at 80/80 slots
        await Database.updateItemAmount(710207, diamondRowId, 8);
        control.actor.backpack.fetchItemRaw(diamondRowId).setAmount(8);
        await Exchange(control, ['diamond-exchange', '7126']);
        assert.equal(await world.amount(710207, 7562), 0);
        assert.equal(await world.amount(710207, 7126), 1, 'exact diamond depletion frees a slot at 80/80');

        console.log('PASS diamond exchange session race: queued and pending character changes, failure, closed dialogue and normal receipt');
    } finally {
        Database.registerCharacterWriteFlush(WriteQueue.flushCharacter);
        await world.close();
    }
}

run().catch(error => { console.error(error); process.exitCode = 1; });
