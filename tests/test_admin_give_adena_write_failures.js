const assert = require('assert');

require('../src/Global');

// The admin panel's "Send Adena" (NpcBypasses/AdminGiveAdena) writes the new
// Adena amount for an online or offline character. A failed write must reach
// the NPC dialog dispatcher's log, not reject unhandled (Node 22 ends the
// server on an unhandled rejection). An existing stack whose update fails is
// not paid again through a new stack.
const NpcTalkResponse = invoke('GameServer/World/Generics/NpcTalkResponse');
const Database = invoke('Database');
const ServerResponse = invoke('GameServer/Network/Response');
const World = invoke('GameServer/World/World');

// Counted only in this test: the server itself has no such listener.
const unhandled = [];
process.on('unhandledRejection', (error) => unhandled.push(error?.message || String(error)));

const ticks = async (n = 8) => { for (let i = 0; i < n; i++) await new Promise((resolve) => setImmediate(resolve)); };

function onlineFixture({ withAdena = true } = {}) {
    const cash = { value: 100 };
    const adena = {
        fetchId: () => 5001, fetchSelfId: () => 57, fetchStackable: () => true,
        fetchAmount: () => cash.value, setAmount: (value) => { cash.value = value; }
    };
    const said = [];
    const backpack = {
        items: withAdena ? [adena] : [],
        fetchItems() { return this.items; },
        stackableExists(selfId) {
            const found = this.items.find((item) => item.fetchSelfId() === selfId);
            return found ? Promise.resolve(found) : Promise.reject();
        },
        updateAmount(id, amount) { if (id === 5001) cash.value = amount; },
        insertItem() {}
    };
    const session = {
        actor: { fetchId: () => 4800001, fetchName: () => 'Online', backpack },
        dataSendToMe(packet) { if (packet?.said) said.push(packet.said); }
    };
    World.user = { sessions: [session] };
    return { session, cash, said };
}

async function scenario(link, writes, fixtureOptions) {
    const f = onlineFixture(fixtureOptions);
    const warnings = [];
    const setItemCalls = [];
    const start = unhandled.length;
    Database.updateItemAmount = writes.updateItemAmount || (() => Promise.resolve());
    Database.setItem = (...args) => { setItemCalls.push(args); return writes.setItem ? writes.setItem(...args) : Promise.resolve({ insertId: 5002 }); };
    Database.fetchCharacterName = writes.fetchCharacterName || (() => Promise.resolve([]));
    Database.fetchItems = writes.fetchItems || (() => Promise.resolve([]));
    utils.infoWarn = (...args) => warnings.push(args);
    NpcTalkResponse(f.session, { link });
    await ticks();
    return {
        unhandled: unhandled.slice(start),
        logged: warnings.filter((args) => String(args[1]).startsWith('Unhandled bypass command') && args[2] === 'admin-give-adena').length,
        setItemCalls: setItemCalls.length,
        cash: f.cash.value,
        said: f.said
    };
}

async function main() {
    const original = {
        updateItemAmount: Database.updateItemAmount, setItem: Database.setItem,
        fetchCharacterName: Database.fetchCharacterName, fetchItems: Database.fetchItems,
        infoWarn: utils.infoWarn, user: World.user,
        speak: ServerResponse.speak, itemsList: ServerResponse.itemsList, userInfo: ServerResponse.userInfo
    };
    ServerResponse.speak = (_, payload) => ({ said: payload.text });
    ServerResponse.itemsList = () => ({});
    ServerResponse.userInfo = () => ({});
    const fail = (message) => () => Promise.reject(new Error(message));
    const offlineRow = () => Promise.resolve([{ id: 4800002, name: 'Offline' }]);
    try {
        const online = await scenario('admin-give-adena Online 50', { updateItemAmount: fail('injected online update failure') });
        assert.deepStrictEqual(online.unhandled, [], 'a failed online Adena update must not reject unhandled');
        assert.strictEqual(online.logged, 1, 'a failed online Adena update is logged by the dispatcher');
        assert.strictEqual(online.setItemCalls, 0, 'a failed update of an existing stack must not insert a second stack');
        assert.strictEqual(online.cash, 100, 'memory keeps the old Adena when its write fails, as before');
        assert(!online.said.some((text) => text.startsWith('Received')), 'no grant message for a failed write');

        const newStack = await scenario('admin-give-adena Online 50', { setItem: fail('injected online new stack failure') }, { withAdena: false });
        assert.deepStrictEqual(newStack.unhandled, [], 'a failed new online stack must not reject unhandled');
        assert.strictEqual(newStack.setItemCalls, 1, 'without a stack the grant creates one, as before');
        assert.strictEqual(newStack.logged, 1, 'a failed new online stack is logged by the dispatcher');

        const lookup = await scenario('admin-give-adena Offline 50', { fetchCharacterName: fail('injected name lookup failure') });
        assert.deepStrictEqual(lookup.unhandled, [], 'a failed offline name lookup must not reject unhandled');
        assert.strictEqual(lookup.logged, 1, 'a failed offline name lookup is logged by the dispatcher');

        const offlineUpdate = await scenario('admin-give-adena Offline 50', {
            fetchCharacterName: offlineRow,
            fetchItems: () => Promise.resolve([{ id: 6001, selfId: 57, amount: 300 }]),
            updateItemAmount: fail('injected offline update failure')
        });
        assert.deepStrictEqual(offlineUpdate.unhandled, [], 'a failed offline Adena update must not reject unhandled');
        assert.strictEqual(offlineUpdate.logged, 1, 'a failed offline Adena update is logged by the dispatcher');
        assert.strictEqual(offlineUpdate.setItemCalls, 0);

        const offlineNew = await scenario('admin-give-adena Offline 50', {
            fetchCharacterName: offlineRow,
            setItem: fail('injected offline new stack failure')
        });
        assert.deepStrictEqual(offlineNew.unhandled, [], 'a failed offline new stack must not reject unhandled');
        assert.strictEqual(offlineNew.logged, 1, 'a failed offline new stack is logged by the dispatcher');

        const ok = await scenario('admin-give-adena Online 50', {});
        assert.deepStrictEqual(ok.unhandled, []);
        assert.strictEqual(ok.logged, 0);
        assert.strictEqual(ok.cash, 150, 'a successful grant is unchanged');
        assert(ok.said.includes('Received 50 Adena from Admin.'));

        const offlineOk = await scenario('admin-give-adena Offline 50', {
            fetchCharacterName: offlineRow,
            fetchItems: () => Promise.resolve([{ id: 6001, selfId: 57, amount: 300 }])
        });
        assert.deepStrictEqual(offlineOk.unhandled, []);
        assert.strictEqual(offlineOk.logged, 0);
        assert(offlineOk.said.includes('Successfully gave 50 Adena to offline character Offline.'));
        // E256: the write is held while the connection selects another character.
        // The Adena stays the first character's; no grant message reaches the other one.
        const held = onlineFixture();
        const writes = [];
        let releaseWrite;
        Database.updateItemAmount = (characterId, itemId, total) => new Promise((resolve) => {
            writes.push([characterId, itemId, total]);
            releaseWrite = resolve;
        });
        utils.infoWarn = () => {};
        NpcTalkResponse(held.session, { link: 'admin-give-adena Online 50' });
        await ticks();
        held.session.actor = { fetchId: () => 4800009, fetchName: () => 'Other', backpack: { fetchItems: () => [] } };
        releaseWrite();
        await ticks();
        assert.deepStrictEqual(writes, [[4800001, 5001, 150]], 'the write is for the character that was granted');
        assert.strictEqual(held.cash.value, 150, 'the granted character keeps the Adena in memory');
        assert.deepStrictEqual(held.said, [], 'no grant message reaches the session of another character');

        // --- AdminTeleport strict Int32 coordinate validation ---
        {
            const AdminTeleport = invoke('GameServer/World/Generics/NpcBypasses/AdminTeleport');
            const actorMod = invoke(path.actor);
            const origTp = actorMod.teleportTo;
            const calls = [];
            actorMod.teleportTo = (_s, _a, coords) => { calls.push(coords); };
            try {
                const packets = [];
                const session = { actor: { fetchHead: () => 0 }, dataSendToMe(p) { packets.push(p); } };
                // Positive control: valid coordinates call teleportTo.
                AdminTeleport(session, ['admin-teleport', '83400', '148600', '-3400']);
                assert.strictEqual(calls.length, 1, 'positive control: valid coordinates must teleport');
                assert.deepStrictEqual(calls[0], { locX: 83400, locY: 148600, locZ: -3400, head: 0 });
                AdminTeleport(session, ['admin-teleport', '-2147483648', '0', '2147483647']);
                assert.strictEqual(calls.length, 2, 'positive control: signed Int32 boundary coordinates must teleport');
                AdminTeleport(session, ['admin-teleport', '-0', '-0', '-0']);
                assert.strictEqual(calls.length, 3, 'positive control: -0 coordinates normalize cleanly to 0');
                assert.strictEqual(Object.is(calls[2].locX, 0), true, '-0 locX must normalize to +0');
                assert.strictEqual(Object.is(calls[2].locY, 0), true, '-0 locY must normalize to +0');
                assert.strictEqual(Object.is(calls[2].locZ, 0), true, '-0 locZ must normalize to +0');

                // Bug assertions: NaN, missing, empty, float, non-finite, and out-of-Int32 coordinates must NOT call teleportTo.
                const invalidTeleports = [
                    ['admin-teleport', 'NaN', 'NaN', 'NaN'],
                    ['admin-teleport'],
                    ['admin-teleport', '83400', '148600'],
                    ['admin-teleport', '', '148600', '-3400'],
                    ['admin-teleport', '83400.5', '148600', '-3400'],
                    ['admin-teleport', 'Infinity', '0', '0'],
                    ['admin-teleport', '2147483648', '0', '0'],
                    ['admin-teleport', '0', '-2147483649', '0']
                ];
                for (const badParts of invalidTeleports) {
                    packets.length = 0;
                    AdminTeleport(session, badParts);
                    assert.strictEqual(calls.length, 3, `AdminTeleport must reject ${JSON.stringify(badParts)}`);
                    assert.strictEqual(packets.at(-1)?.[0], 0x25, `AdminTeleport rejection for ${JSON.stringify(badParts)} must send ActionFailed`);
                }

                // Actorless session returns safely without throwing or teleporting.
                AdminTeleport({ actor: null, dataSendToMe() {} }, ['admin-teleport', '83400', '148600', '-3400']);
                assert.strictEqual(calls.length, 3);
            } finally {
                actorMod.teleportTo = origTp;
            }
        }

        // --- AdminGiveAdena strict positive Int32 validation & overflow cap ---
        {
            const AdminGiveAdena = invoke('GameServer/World/Generics/NpcBypasses/AdminGiveAdena');
            const f = onlineFixture();
            f.cash.value = 1000;
            f.session.actor.fetchName = () => 'headless-char-125';
            let updateCalls = 0;
            let setCalls = 0;
            Database.updateItemAmount = () => { updateCalls++; return Promise.resolve(); };
            Database.setItem = () => { setCalls++; return Promise.resolve({ insertId: 5003 }); };

            // Positive control: valid +500 grant updates cash 1000 -> 1500.
            await AdminGiveAdena(f.session, ['admin-give-adena', 'headless-char-125', '500']);
            assert.strictEqual(f.cash.value, 1500, 'positive control: valid +500 grant must succeed');
            assert.strictEqual(updateCalls, 1);

            // Bug assertions: negative, zero, float, non-numeric, and > MAX_INT32 amounts must be rejected.
            for (const badAmount of ['-999999', '-1', '0', '10.5', '', 'abc', '1e6', '2147483648', '999999999999999']) {
                await AdminGiveAdena(f.session, ['admin-give-adena', 'headless-char-125', badAmount]);
            }
            assert.strictEqual(f.cash.value, 1500, 'AdminGiveAdena must reject negative, zero, non-integer, and overflow amounts');
            assert.strictEqual(updateCalls, 1);
            assert.strictEqual(setCalls, 0);

            // Online stack overflow guard: current + amount > 0x7fffffff is rejected; exact 0x7fffffff succeeds.
            f.cash.value = 2147483600;
            await AdminGiveAdena(f.session, ['admin-give-adena', 'headless-char-125', '100']);
            assert.strictEqual(f.cash.value, 2147483600, 'online grant exceeding 0x7fffffff must be rejected');
            assert.strictEqual(updateCalls, 1);
            await AdminGiveAdena(f.session, ['admin-give-adena', 'headless-char-125', '47']);
            assert.strictEqual(f.cash.value, 2147483647, 'positive control: online grant reaching exact 0x7fffffff must succeed');
            assert.strictEqual(updateCalls, 2);

            // Offline stack overflow guard: current + amount > 0x7fffffff is rejected; exact 0x7fffffff succeeds.
            const offlineWrites = [];
            Database.fetchCharacterName = () => Promise.resolve([{ id: 4800002, name: 'headless-offline-125' }]);
            Database.fetchItems = () => Promise.resolve([{ id: 6001, selfId: 57, amount: 2147483600 }]);
            Database.updateItemAmount = (...args) => { offlineWrites.push(args); return Promise.resolve(); };
            await AdminGiveAdena(f.session, ['admin-give-adena', 'headless-offline-125', '100']);
            assert.deepStrictEqual(offlineWrites, [], 'offline grant exceeding 0x7fffffff must be rejected');
            await AdminGiveAdena(f.session, ['admin-give-adena', 'headless-offline-125', '47']);
            assert.deepStrictEqual(offlineWrites, [[4800002, 6001, 2147483647]],
                'positive control: offline grant reaching exact 0x7fffffff must succeed');

            // Actorless session returns safely without throwing or writing.
            const actorlessPackets = [];
            await AdminGiveAdena({ actor: null, dataSendToMe(p) { actorlessPackets.push(p); } }, ['admin-give-adena', 'headless-char-125', '500']);
            assert.strictEqual(f.cash.value, 2147483647);
            assert.strictEqual(updateCalls, 2);
            assert.deepStrictEqual(actorlessPackets, []);
        }

        console.log('admin give-adena write failure checks passed');
    } finally {
        Object.assign(Database, {
            updateItemAmount: original.updateItemAmount, setItem: original.setItem,
            fetchCharacterName: original.fetchCharacterName, fetchItems: original.fetchItems
        });
        utils.infoWarn = original.infoWarn;
        World.user = original.user;
        Object.assign(ServerResponse, { speak: original.speak, itemsList: original.itemsList, userInfo: original.userInfo });
    }
}

main().then(() => process.exit(process.exitCode || 0)).catch((error) => {
    console.error(error);
    process.exit(1);
});
