const assert = require('assert');

require('../src/Global');

// "Sell unequipped junk" commits item deletions and Adena credit through one
// transactional Database.sellItemsToNpc write under InventoryMutationQueue.
// Failed writes must roll back cleanly, reach the handler log without unhandled
// rejections, and player invocations must enforce merchant proximity, state,
// Int32 overflow, and actor-pin guards.
const SellJunk = invoke('GameServer/World/Generics/NpcBypasses/SellJunk');
const Database = invoke('Database');
const ServerResponse = invoke('GameServer/Network/Response');
const World = invoke('GameServer/World/World');
const NpcObjectIndex = require('../src/GameServer/World/NpcObjectIndex');

// Counted only in this test: the server itself has no such listener.
const unhandled = [];
process.on('unhandledRejection', (error) => unhandled.push(error?.message || String(error)));

function item(id, selfId, amount, price, name) {
    return {
        fetchId: () => id,
        fetchSelfId: () => selfId,
        fetchAmount: () => amount.value,
        setAmount: (value) => { amount.value = value; },
        fetchPrice: () => price,
        fetchName: () => name,
        fetchEquipped: () => false,
        fetchStackable: () => true,
        fetchClass1: () => 4,
        fetchClass2: () => 5,
        fetchSlot: () => 0
    };
}

const merchant = {
    fetchId: () => 7001002,
    fetchSelfId: () => 7001,
    fetchLocX: () => 1000,
    fetchLocY: () => 2000,
    fetchLocZ: () => -3000,
    isDead: () => false
};

const nonMerchant = {
    fetchId: () => 7002002,
    fetchSelfId: () => 7006,
    fetchLocX: () => 5000,
    fetchLocY: () => 2000,
    fetchLocZ: () => -3000,
    isDead: () => false
};

function fixture({ withAdena = true, locX = 1040, talk = { objectId: 7001002, selfId: 7001 }, overrides = {} } = {}) {
    const cash = { value: 100 };
    const junk = item(1001, 1539, { value: 1 }, 100, 'Junk');
    const adena = item(1002, 57, cash, 1, 'Adena');
    const packets = [];
    const inserted = [];
    const changed = [];
    const backpack = {
        items: withAdena ? [junk, adena] : [junk],
        inventoryRevision: 0,
        onInventoryChange(selfId) { changed.push(selfId); },
        insertItem(id, selfId, opts) {
            inserted.push({ id, selfId, amount: opts.amount });
            const created = item(id, selfId, { value: opts.amount }, 1, 'Adena');
            this.items.push(created);
            cash.value = opts.amount;
        },
        fetchItems() { return this.items; }
    };
    const actor = {
        fetchId: () => 42,
        fetchName: () => 'headless-char-selljunk',
        fetchLocX: () => locX,
        fetchLocY: () => 2000,
        fetchLocZ: () => -3000,
        isDead: () => false,
        fetchPrivateStoreType: () => 0,
        backpack,
        ...(overrides.actor || {})
    };
    const session = {
        accountId: 'headless-account-selljunk',
        activeNpcTalk: talk,
        actor,
        dataSendToMe(packet) { packets.push(packet); },
        ...(overrides.session || {})
    };
    return { session, actor, cash, junk, packets, backpack, inserted, changed };
}

const ticks = async (n = 5) => { for (let i = 0; i < n; i++) await new Promise((resolve) => setImmediate(resolve)); };

async function scenario(name, sellItemsToNpc, options) {
    const f = fixture(options);
    const warnings = [];
    const startUnhandled = unhandled.length;
    Database.sellItemsToNpc = sellItemsToNpc;
    utils.infoWarn = (...args) => warnings.push(args);
    await SellJunk(f.session, ['sell-junk']);
    await ticks();
    return {
        name,
        cash: f.cash.value,
        successMessages: f.packets.filter((packet) => typeof packet === 'string' && packet.startsWith('speak:Successfully')).length,
        speakTexts: f.packets.filter((packet) => typeof packet === 'string' && packet.startsWith('speak:')).map((p) => p.slice(6)),
        actionFailedCount: f.packets.filter((packet) => packet?.[0] === 0x25).length,
        sellJunkWarnings: warnings.filter((args) => args[0] === 'SellJunk').length,
        warnings,
        unhandled: unhandled.slice(startUnhandled),
        insertedCount: f.inserted.length,
        junkInMemory: f.backpack.items.includes(f.junk),
        revision: f.backpack.inventoryRevision,
        changed: f.changed
    };
}

async function main() {
    const original = {
        sellItemsToNpc: Database.sellItemsToNpc,
        infoWarn: utils.infoWarn,
        speak: ServerResponse.speak,
        itemsList: ServerResponse.itemsList,
        userInfo: ServerResponse.userInfo,
        worldNpc: World.npc
    };
    World.npc = { spawns: [merchant, nonMerchant], grid: {} };
    NpcObjectIndex.reset(World);
    NpcObjectIndex.add(World, merchant);
    NpcObjectIndex.add(World, nonMerchant);
    ServerResponse.speak = (_, payload) => `speak:${String(payload.text || '')}`;
    ServerResponse.itemsList = () => 'items';
    ServerResponse.userInfo = () => 'user';

    const okSell = (withAdena = true) => async (_characterId, lines, validate) => {
        validate();
        const payout = lines.reduce((sum, line) => sum + (line.price * line.amount), 0);
        return {
            sold: lines.map((line) => ({ objectId: line.objectId, amount: line.expectedAmount - line.amount })),
            adena: withAdena ? { id: 1002, amount: 100 + payout } : { id: 7777, amount: payout }
        };
    };

    try {
        const txFails = await scenario('transaction fails', async (_characterId, _lines, validate) => {
            validate();
            throw new Error('injected transaction failure');
        });
        assert.deepStrictEqual(txFails.unhandled, [], 'a failed transaction must not reject unhandled');
        assert.strictEqual(txFails.sellJunkWarnings, 1, 'a failed transaction is logged by the sale handler');
        assert.strictEqual(txFails.cash, 100, 'failed transaction must not credit Adena in memory');
        assert.strictEqual(txFails.junkInMemory, true, 'failed transaction must retain sold items in memory');
        assert.strictEqual(txFails.successMessages, 0, 'no success message on failed transaction');
        assert.strictEqual(txFails.actionFailedCount, 1, 'failed transaction must send ActionFailed');

        const newStackFails = await scenario('new Adena stack fails', async (_characterId, _lines, validate) => {
            validate();
            throw new Error('injected new stack failure');
        }, { withAdena: false });
        assert.deepStrictEqual(newStackFails.unhandled, [], 'a failed new Adena stack must not reject unhandled');
        assert.strictEqual(newStackFails.insertedCount, 0, 'failed transaction must not insert a memory Adena stack');
        assert.strictEqual(newStackFails.sellJunkWarnings, 1);

        // Negative player state and NPC proximity guards (TON14/L2Solo#97).
        let dbCalls = 0;
        const countedSell = async (...args) => { dbCalls += 1; return okSell(true)(...args); };
        const blockedCases = [
            ['in field with no activeNpcTalk', { locX: 5000, talk: null }, 'You must be near a merchant to sell items.'],
            ['non-merchant NPC away from merchants', { locX: 5040, talk: { objectId: 7002002, selfId: 7006 } }, 'You must be near a merchant to sell items.'],
            ['merchant out of range', { locX: 5000 }, 'You must be near a merchant to sell items.'],
            ['dead actor', { overrides: { actor: { isDead: () => true } } }, 'You cannot sell items right now.'],
            ['characterLeaving', { overrides: { session: { characterLeaving: true } } }, null],
            ['activeTrade', { overrides: { session: { activeTrade: {} } } }, 'You cannot sell items right now.'],
            ['trade', { overrides: { session: { trade: {} } } }, 'You cannot sell items right now.'],
            ['botTrade', { overrides: { session: { botTrade: {} } } }, 'You cannot sell items right now.'],
            ['active Private Store', { overrides: { actor: { fetchPrivateStoreType: () => 1 } } }, 'You cannot sell items right now.'],
            ['activeEnchantItem', { overrides: { session: { activeEnchantItem: { id: 1 } } } }, 'You cannot sell items right now.']
        ];
        for (const [label, opts, expectedFeedback] of blockedCases) {
            dbCalls = 0;
            const res = await scenario(label, countedSell, opts);
            assert.strictEqual(dbCalls, 0, `SellJunk must block ${label} before touching DB`);
            assert.strictEqual(res.cash, 100, `blocked ${label} must preserve Adena`);
            assert.strictEqual(res.junkInMemory, true, `blocked ${label} must preserve junk item`);
            assert.strictEqual(res.successMessages, 0, `blocked ${label} must not announce sale`);
            if (expectedFeedback) {
                assert.strictEqual(res.actionFailedCount, 1, `blocked ${label} must send ActionFailed`);
                assert(res.speakTexts.includes(expectedFeedback),
                    `blocked ${label} must explain refusal in chat (got: ${JSON.stringify(res.speakTexts)})`);
            } else {
                assert.strictEqual(res.actionFailedCount, 0, `blocked ${label} must not send packets while leaving`);
            }
        }

        // Positive control for .sell / .menu: standing near a live merchant succeeds without prior activeNpcTalk.
        dbCalls = 0;
        const nearbyNoTalk = await scenario('nearby merchant without activeNpcTalk', countedSell, { locX: 1040, talk: null });
        assert.strictEqual(dbCalls, 1, 'positive control: standing next to merchant without activeNpcTalk must sell');
        assert.strictEqual(nearbyNoTalk.cash, 150);
        assert.strictEqual(nearbyNoTalk.junkInMemory, false);
        assert.strictEqual(nearbyNoTalk.successMessages, 1);

        // Missing actor must return cleanly without throwing or sending packets.
        const emptySessionPackets = [];
        await SellJunk({ dataSendToMe: (p) => emptySessionPackets.push(p) }, ['sell-junk']);
        assert.deepStrictEqual(emptySessionPackets, [], 'missing actor must not send packets');

        // Actor-pinning across async commit: character switch during DB write must not emit packets to new actor.
        const switched = fixture();
        Database.sellItemsToNpc = async (_characterId, lines, validate) => {
            validate();
            const result = await okSell(true)(_characterId, lines, validate);
            switched.session.actor = { fetchId: () => 99, fetchName: () => 'headless-char-other' };
            return result;
        };
        await SellJunk(switched.session, ['sell-junk']);
        assert.deepStrictEqual(switched.packets, [], 'character switch before announcement must not emit packets to new actor');

        // Positive control on the same fixture (existing Adena stack and new Adena stack).
        const success = await scenario('all writes succeed (existing Adena)', okSell(true));
        assert.deepStrictEqual(success.unhandled, []);
        assert.strictEqual(success.sellJunkWarnings, 0);
        assert.strictEqual(success.cash, 150);
        assert.strictEqual(success.successMessages, 1);
        assert.strictEqual(success.junkInMemory, false);
        assert.strictEqual(success.revision, 1, 'transactional sale must bump backpack.inventoryRevision');
        assert.deepStrictEqual(success.changed, [1539], 'transactional sale must notify onInventoryChange');

        const successNewStack = await scenario('all writes succeed (new Adena stack)', okSell(false), { withAdena: false });
        assert.strictEqual(successNewStack.cash, 50);
        assert.strictEqual(successNewStack.insertedCount, 1);
        assert.strictEqual(successNewStack.successMessages, 1);
        assert.strictEqual(successNewStack.junkInMemory, false);
        console.log('sell-junk write failure checks passed');
    } finally {
        Database.sellItemsToNpc = original.sellItemsToNpc;
        utils.infoWarn = original.infoWarn;
        ServerResponse.speak = original.speak;
        ServerResponse.itemsList = original.itemsList;
        ServerResponse.userInfo = original.userInfo;
        World.npc = original.worldNpc;
    }
}

main().then(() => process.exit(process.exitCode || 0)).catch((error) => {
    console.error(error);
    process.exit(1);
});
