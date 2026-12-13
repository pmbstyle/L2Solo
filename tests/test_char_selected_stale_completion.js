const assert = require('assert');

require('../src/Global');

const Shared              = invoke('GameServer/Network/Shared');
const ServerResponse      = invoke('GameServer/Network/Response');
const Database            = invoke('Database');
const DataCache           = invoke('GameServer/DataCache');
const ShotStock           = invoke('GameServer/Inventory/ShotStock');
const AfkTradeService     = invoke('GameServer/AfkTrade/AfkTradeService');
const TradeMeetingService = invoke('GameServer/AfkTrade/TradeMeetingService');
const charSelected        = invoke('GameServer/Network/Request/CharSelected');
const charDelete          = invoke('GameServer/Network/Request/CharDelete');
const createNewChar       = invoke('GameServer/Network/Request/CreateNewChar');
const enterCharCreation   = invoke('GameServer/Network/Request/EnterCharCreation');
const authLogin           = invoke('GameServer/Network/Request/AuthLogin');
const AutopilotRuntime    = invoke('GameServer/PlayerAutopilot/Runtime');

const unhandled = [];
process.on('unhandledRejection', (error) => unhandled.push(error));

const settle = async () => { for (let i = 0; i < 6; i++) await new Promise((resolve) => setImmediate(resolve)); };
function deferred() {
    let resolve, reject;
    const promise = new Promise((res, rej) => { resolve = res; reject = rej; });
    return { promise, resolve, reject };
}

const original = {
    Shared: {
        fetchCharacters: Shared.fetchCharacters,
        fetchClassInformation: Shared.fetchClassInformation,
        enterCharacterHall: Shared.enterCharacterHall
    },
    ServerResponse: {
        charSelected: ServerResponse.charSelected,
        charCreateSuccess: ServerResponse.charCreateSuccess,
        charCreateFail: ServerResponse.charCreateFail,
        charTemplates: ServerResponse.charTemplates
    },
    Database: {
        deleteCharacter: Database.deleteCharacter,
        fetchCharacters: Database.fetchCharacters,
        fetchCharacterName: Database.fetchCharacterName,
        createCharacter: Database.createCharacter,
        setSkill: Database.setSkill,
        setItem: Database.setItem,
        setShortcut: Database.setShortcut
    },
    AfkTradeService: { leave: AfkTradeService.leave },
    TradeMeetingService: { acceptRows: TradeMeetingService.acceptRows },
    ShotStock: { ensureCharacterStock: ShotStock.ensureCharacterStock },
    DataCache: {
        newbieSpawns: DataCache.newbieSpawns,
        newbieItems: DataCache.newbieItems,
        newbieShortcuts: DataCache.newbieShortcuts,
        items: DataCache.items,
        fetchSkillTreeFromClassId: DataCache.fetchSkillTreeFromClassId,
        fetchSkillFromSelfId: DataCache.fetchSkillFromSelfId
    }
};
const roster = [{ id: 1, name: 'First', classId: 0 }, { id: 2, name: 'Second', classId: 0 }];

// Each character list read waits until the test releases it.
const reads = [];
Shared.fetchCharacters = () => new Promise((resolve) => reads.push(() => resolve(roster.map((row) => ({ ...row })))));
Shared.fetchClassInformation = () => Promise.resolve({ vitals: { maxHp: 100 } });
ServerResponse.charSelected = (actor) => ({ packet: 'CharSelected', id: actor.id });
ServerResponse.charCreateSuccess = () => ({ packet: 'CharCreateSuccess' });
ServerResponse.charCreateFail = (reason) => ({ packet: 'CharCreateFail', reason });
ServerResponse.charTemplates = () => ({ packet: 'CharTemplates' });

function newSession() {
    return {
        accountId: 'fixture',
        socket: { destroyed: false },
        actor: null,
        selected: [],
        sent: [],
        setActor(properties) {
            this.actor = properties;
            this.selected.push(properties.id);
        },
        dataSendToMe(packet) {
            this.sent.push(packet);
        }
    };
}

function slot(index) {
    const packet = Buffer.alloc(5);
    packet[0] = 0x0d;
    packet.writeInt32LE(index, 1);
    return packet;
}

function deleteSlot(index) {
    const packet = Buffer.alloc(5);
    packet[0] = 0x0c;
    packet.writeInt32LE(index, 1);
    return packet;
}

function createPacket(name) {
    const parts = [Buffer.from([0x0b]), Buffer.from(name, 'ucs2'), Buffer.alloc(2)];
    for (let i = 0; i < 12; i++) parts.push(Buffer.alloc(4));
    return Buffer.concat(parts);
}

function loginPacket(name, key2 = 1, key1 = 2) {
    const encoded = Buffer.from(`${name}\0`, 'utf16le');
    const keys = Buffer.alloc(8);
    keys.writeInt32LE(key2, 0);
    keys.writeInt32LE(key1, 4);
    return Buffer.concat([Buffer.from([0x08]), encoded, keys]);
}

function release(order) {
    const pending = reads.splice(0);
    order.forEach((index) => pending[index]());
}

function configureStarterCatalog() {
    DataCache.newbieSpawns = [{ classId: 0, spawns: [{ locX: 0, locY: 0, locZ: 0 }] }];
    DataCache.newbieItems = [{ classId: 0, items: [{ selfId: 57, amount: 1 }] }];
    DataCache.newbieShortcuts = [{ classId: 0, shortcuts: [{ id: 3, kind: 3, slot: 0 }] }];
    DataCache.items = [];
    DataCache.fetchSkillTreeFromClassId = (classId, callback) => callback({
        skills: [{ selfId: 1177, name: 'Wind Strike', levels: [{ pLevel: 1, level: 1 }] }]
    });
    DataCache.fetchSkillFromSelfId = (selfId, callback) => callback({ template: { passive: false } });
}

(async () => {
    try {
        {
            // Normal path: one selection creates its actor and tells the client.
            const session = newSession();
            charSelected(session, slot(1));
            release([0]);
            await settle();
            assert.deepStrictEqual(session.selected, [2], 'the selected character becomes the actor');
            assert.deepStrictEqual(session.sent, [{ packet: 'CharSelected', id: 2 }], 'the client is told once');
            assert.strictEqual(session.actor.name, 'Second');
            await charSelected(session, slot(0));
            assert.equal(reads.length, 0, 'a duplicate selection cannot start another load while an actor is attached');
            assert.deepStrictEqual(session.selected, [2]);
        }

        {
            // Two selections whose reads finish out of order: the newer one wins.
            const session = newSession();
            charSelected(session, slot(0));
            charSelected(session, slot(1));
            release([1, 0]);
            await settle();
            assert.deepStrictEqual(session.selected, [2], 'an older selection finishing last does not replace the newer one');
            assert.deepStrictEqual(session.sent, [{ packet: 'CharSelected', id: 2 }]);
        }

        {
            // Two selections finishing in order: only the newer one creates an actor.
            const session = newSession();
            charSelected(session, slot(0));
            charSelected(session, slot(1));
            release([0, 1]);
            await settle();
            assert.deepStrictEqual(session.selected, [2], 'a superseded selection creates no actor');
        }

        {
            // The connection closes while the list is read.
            const session = newSession();
            charSelected(session, slot(0));
            session.socket.destroyed = true;
            release([0]);
            await settle();
            assert.deepStrictEqual(session.selected, [], 'a closed connection gets no new actor');
            assert.deepStrictEqual(session.sent, [], 'nothing is sent to a closed connection');
        }

        // --- CharSelected entry guards, stale-slot protection and EnterCharCreation preemption ---
        {
            for (const [label, mutator] of [
                ['missing accountId', (s) => { s.accountId = null; }],
                ['characterLeaving', (s) => { s.characterLeaving = true; }],
                ['characterMutating', (s) => { s.characterMutating = true; }],
                ['destroyed socket', (s) => { s.socket.destroyed = true; }]
            ]) {
                const blocked = newSession();
                mutator(blocked);
                const result = charSelected(blocked, slot(0));
                assert.strictEqual(result, undefined, `${label}: CharSelected returns synchronously`);
                assert.strictEqual(reads.length, 0, `${label}: CharSelected does not fetch characters`);
                assert.strictEqual(blocked.actor, null);
                assert.deepStrictEqual(blocked.sent, []);
            }

            // Superseded CharSelected(1) resolving after the roster shrinks to 1 row must not throw TypeError.
            const shrunkReads = [];
            Shared.fetchCharacters = () => new Promise((resolve) => shrunkReads.push(resolve));
            const shrunkViaCreation = newSession();
            const staleViaCreation = charSelected(shrunkViaCreation, slot(1));
            enterCharCreation(shrunkViaCreation);
            assert.deepStrictEqual(shrunkViaCreation.sent, [{ packet: 'CharTemplates' }],
                'EnterCharCreation sends CharTemplates while superseding in-flight CharSelected');
            shrunkReads.splice(0)[0]([{ id: 2, name: 'Second', classId: 0 }]);
            await staleViaCreation;
            assert.strictEqual(shrunkViaCreation.actor, null, 'superseded CharSelected(1) on shrunk roster attaches no actor');
            assert.deepStrictEqual(shrunkViaCreation.sent, [{ packet: 'CharTemplates' }]);

            // Live out-of-bounds CharSelected(1) on the exact same 1-row roster resolves cleanly without actor.
            const liveBadSlot = newSession();
            const livePending = charSelected(liveBadSlot, slot(1));
            shrunkReads.splice(0)[0]([{ id: 2, name: 'Second', classId: 0 }]);
            await livePending;
            assert.strictEqual(liveBadSlot.actor, null, 'live CharSelected with out-of-bounds slot attaches no actor');
            assert.deepStrictEqual(liveBadSlot.sent, [], 'live CharSelected with out-of-bounds slot sends no packet');

            // Positive control: a valid live CharSelected(0) on the exact same 1-row roster attaches the actor.
            const liveGoodSlot = newSession();
            const liveGoodPending = charSelected(liveGoodSlot, slot(0));
            shrunkReads.splice(0)[0]([{ id: 2, name: 'Second', classId: 0 }]);
            await liveGoodPending;
            assert.strictEqual(liveGoodSlot.actor.id, 2, 'positive control: live CharSelected(0) on 1-row roster attaches actor');
            assert.deepStrictEqual(liveGoodSlot.sent, [{ packet: 'CharSelected', id: 2 }]);

            Shared.fetchCharacters = () => new Promise((resolve) => reads.push(() => resolve(roster.map((row) => ({ ...row })))));
        }

        // --- CharDelete mutation lock, double-click FIFO serialization, error cleanup and positive control ---
        {
            const events = [];
            const halls = [];
            const resetDeleteMocks = () => {
                events.length = 0;
                halls.length = 0;
                reads.length = 0;
                Shared.fetchCharacters = () => new Promise((resolve) => reads.push(() => resolve(roster.map((row) => ({ ...row })))));
                AfkTradeService.leave = (id) => { events.push(['leave', id]); return Promise.resolve(); };
                Database.deleteCharacter = (accountId, name) => {
                    events.push(['delete', accountId, name]);
                    return Promise.resolve({ meetings: [{ meeting: { id: 77 } }] });
                };
                TradeMeetingService.acceptRows = (result) => events.push(['acceptRows', result.meeting.id]);
                Shared.enterCharacterHall = (session, characters) => {
                    halls.push(characters.map((row) => row.name));
                    session.actor = null;
                    session.characterHall = true;
                };
            };

            // Positive control: lobby CharDelete deletes slot 0, refreshes hall, releases mutation lock,
            // and allows a follow-up CharSelected on the same session.
            resetDeleteMocks();
            const lobby = newSession();
            const lobbyDelete = charDelete(lobby, deleteSlot(0));
            assert.strictEqual(lobby.characterMutating, true, 'CharDelete holds characterMutating while in flight');
            release([0]);
            await lobbyDelete;
            assert.strictEqual(lobby.characterMutating, false, 'CharDelete releases characterMutating on completion');
            assert.deepStrictEqual(events, [['leave', 1], ['delete', 'fixture', 'First'], ['acceptRows', 77]]);
            assert.deepStrictEqual(halls, [['Second']], 'lobby CharDelete enters character hall with remaining roster');
            charSelected(lobby, slot(1));
            release([0]);
            await settle();
            assert.strictEqual(lobby.actor.id, 2, 'follow-up CharSelected succeeds once CharDelete releases lock');

            // Double-click CharDelete(0) + CharDelete(0) over a serialized FIFO DB queue:
            // ONLY slot 0 ('First') is deleted and slot 1 ('Second') survives intact.
            resetDeleteMocks();
            const dbRows = [{ id: 1, name: 'First', classId: 0 }, { id: 2, name: 'Second', classId: 0 }];
            let queryTail = Promise.resolve();
            const enqueueDb = (fn) => {
                const next = queryTail.then(fn);
                queryTail = next.catch(() => {});
                return next;
            };
            const deleteGate = deferred();
            Shared.fetchCharacters = () => enqueueDb(() => dbRows.map((row) => ({ ...row })));
            Database.deleteCharacter = (accountId, name) => enqueueDb(async () => {
                events.push(['delete', accountId, name]);
                const idx = dbRows.findIndex((row) => row.name === name);
                if (idx >= 0) dbRows.splice(idx, 1);
                await deleteGate.promise;
                return { meetings: [] };
            });
            const doubleClick = newSession();
            const firstDelete = charDelete(doubleClick, deleteSlot(0));
            // Second click immediately during fetchCharacters: ignored by mutation lock.
            assert.strictEqual(charDelete(doubleClick, deleteSlot(0)), undefined);
            await settle();
            assert.deepStrictEqual(events, [['leave', 1], ['delete', 'fixture', 'First']]);
            // Third click while deleteCharacter is mid-flight on the FIFO queue: still ignored.
            assert.strictEqual(charDelete(doubleClick, deleteSlot(0)), undefined);
            deleteGate.resolve();
            await firstDelete;
            await settle();
            assert.strictEqual(doubleClick.characterMutating, false);
            assert.deepStrictEqual(dbRows.map((row) => row.name), ['Second'], 'double-click CharDelete(0) never deletes shifted slot 1');
            assert.deepStrictEqual(events, [['leave', 1], ['delete', 'fixture', 'First']]);
            assert.deepStrictEqual(halls, [['Second']]);

            // Concurrent CharSelected, CreateNewChar, EnterCharCreation, and CharDelete are all ignored
            // while CharDelete is in flight (during fetchCharacters AND during AfkTradeService.leave),
            // so AfkTradeService.leave is never orphaned; follow-up requests succeed once finished.
            resetDeleteMocks();
            const leaveGate = deferred();
            let createNameCalls = 0;
            Database.fetchCharacterName = () => { createNameCalls++; return Promise.resolve([]); };
            AfkTradeService.leave = (id) => { events.push(['leave', id]); return leaveGate.promise; };
            const locked = newSession();
            const pendingLockDelete = charDelete(locked, deleteSlot(0));
            assert.strictEqual(charSelected(locked, slot(1)), undefined);
            assert.strictEqual(createNewChar(locked, createPacket('ConcurrentHero')), undefined);
            assert.strictEqual(enterCharCreation(locked), undefined);
            assert.strictEqual(charDelete(locked, deleteSlot(0)), undefined);
            assert.strictEqual(reads.length, 1, 'concurrent requests during CharDelete fetch start no reads');
            release([0]);
            await settle();
            assert.deepStrictEqual(events, [['leave', 1]]);
            assert.strictEqual(charSelected(locked, slot(1)), undefined);
            assert.strictEqual(createNewChar(locked, createPacket('ConcurrentHero2')), undefined);
            assert.strictEqual(enterCharCreation(locked), undefined);
            assert.strictEqual(charDelete(locked, deleteSlot(0)), undefined);
            assert.strictEqual(createNameCalls, 0);
            assert.deepStrictEqual(locked.sent, []);
            leaveGate.resolve();
            await pendingLockDelete;
            assert.strictEqual(locked.characterMutating, false);
            assert.deepStrictEqual(events, [['leave', 1], ['delete', 'fixture', 'First'], ['acceptRows', 77]]);
            assert.deepStrictEqual(halls, [['Second']]);
            // Positive control: subsequent lobby request works once lock clears.
            enterCharCreation(locked);
            assert.deepStrictEqual(locked.sent, [{ packet: 'CharTemplates' }]);

            // Out-of-bounds slot resolves cleanly without TypeError and clears characterMutating;
            // DB rejection and synchronous throw also clear characterMutating.
            resetDeleteMocks();
            const oobSession = newSession();
            const oobPending = charDelete(oobSession, deleteSlot(9));
            release([0]);
            await assert.doesNotReject(() => oobPending, 'out-of-bounds CharDelete resolves cleanly without TypeError');
            assert.strictEqual(oobSession.characterMutating, false, 'out-of-bounds CharDelete clears characterMutating');
            assert.deepStrictEqual(events, [], 'out-of-bounds CharDelete starts no board leave or DB delete');
            assert.deepStrictEqual(halls, [], 'out-of-bounds CharDelete does not re-enter character hall');

            resetDeleteMocks();
            Database.deleteCharacter = () => Promise.reject(new Error('injected delete failure'));
            const dbFailSession = newSession();
            const dbFailPending = charDelete(dbFailSession, deleteSlot(0));
            release([0]);
            await assert.rejects(dbFailPending, /injected delete failure/);
            assert.strictEqual(dbFailSession.characterMutating, false, 'DB rejection clears characterMutating');
            enterCharCreation(dbFailSession);
            assert.deepStrictEqual(dbFailSession.sent, [{ packet: 'CharTemplates' }], 'lobby remains usable after delete failure');

            resetDeleteMocks();
            Shared.fetchCharacters = () => { throw new Error('sync fetch throw'); };
            const syncThrowSession = newSession();
            assert.throws(() => charDelete(syncThrowSession, deleteSlot(0)), /sync fetch throw/);
            assert.strictEqual(syncThrowSession.characterMutating, false, 'sync throw clears characterMutating');

            // Disconnect or Logout (characterLeaving) while Database.deleteCharacter is in flight:
            // surviving counterparties still receive meeting refunds, enterCharacterHall is skipped, lock clears.
            for (const [label, leaveLobby] of [
                ['destroyed socket', (s) => { s.socket.destroyed = true; }],
                ['characterLeaving', (s) => { s.characterLeaving = true; }]
            ]) {
                resetDeleteMocks();
                const midDeleteGate = deferred();
                Database.deleteCharacter = (accountId, name) => {
                    events.push(['delete', accountId, name]);
                    return midDeleteGate.promise;
                };
                const midSession = newSession();
                const midPending = charDelete(midSession, deleteSlot(0));
                release([0]);
                await settle();
                leaveLobby(midSession);
                midDeleteGate.resolve({ meetings: [{ meeting: { id: 88 } }] });
                await midPending;
                assert.strictEqual(midSession.characterMutating, false, `${label}: lock clears after mid-delete exit`);
                assert.deepStrictEqual(events, [['leave', 1], ['delete', 'fixture', 'First'], ['acceptRows', 88]],
                    `${label}: meeting counterparty refunds still land`);
                assert.deepStrictEqual(halls, [], `${label}: enterCharacterHall is skipped`);
            }

            // CharSelected(1) starts first, then CharDelete(0) supersedes it and shrinks the roster to 1 row:
            // CharDelete(0) succeeds cleanly and stale CharSelected(1) resolves without TypeError or actor attachment.
            resetDeleteMocks();
            const shrunkQueue = [];
            Shared.fetchCharacters = () => new Promise((resolve) => shrunkQueue.push(resolve));
            const deleteSupersedesSelect = newSession();
            const oldSelect = charSelected(deleteSupersedesSelect, slot(1));
            const newDelete = charDelete(deleteSupersedesSelect, deleteSlot(0));
            assert.strictEqual(shrunkQueue.length, 2);
            shrunkQueue[1]([{ id: 1, name: 'First', classId: 0 }, { id: 2, name: 'Second', classId: 0 }]);
            await newDelete;
            shrunkQueue[0]([{ id: 2, name: 'Second', classId: 0 }]);
            await oldSelect;
            assert.strictEqual(deleteSupersedesSelect.actor, null, 'stale CharSelected superseded by CharDelete creates no actor');
            assert.strictEqual(deleteSupersedesSelect.characterMutating, false);
            assert.deepStrictEqual(deleteSupersedesSelect.sent, [], 'stale CharSelected sends no CharSelected packet');
            assert.deepStrictEqual(events, [['leave', 1], ['delete', 'fixture', 'First'], ['acceptRows', 77]]);
            assert.deepStrictEqual(halls, [['Second']]);
        }

        // --- CreateNewChar mutation lock, double-click, async boundaries, error cleanup and positive control ---
        {
            configureStarterCatalog();
            const events = [];
            const halls = [];
            let nameCheckCalls = 0;
            let createCalls = 0;
            let classInfoCalls = 0;

            const resetCreateMocks = () => {
                events.length = 0;
                halls.length = 0;
                reads.length = 0;
                nameCheckCalls = 0;
                createCalls = 0;
                classInfoCalls = 0;
                Shared.fetchCharacters = () => new Promise((resolve) => reads.push(() => resolve(roster.map((row) => ({ ...row })))));
                Database.fetchCharacters = () => Promise.resolve([]);
                Database.fetchCharacterName = () => { nameCheckCalls++; return Promise.resolve([]); };
                Shared.fetchClassInformation = () => { classInfoCalls++; return Promise.resolve({ vitals: { maxHp: 100, maxMp: 50 } }); };
                Database.createCharacter = () => { createCalls++; events.push('create'); return Promise.resolve({ insertId: 99 }); };
                Database.setSkill = () => { events.push('skill'); return Promise.resolve(); };
                Database.setItem = () => { events.push('item'); return Promise.resolve(); };
                Database.setShortcut = () => { events.push('shortcut'); return Promise.resolve(); };
                ShotStock.ensureCharacterStock = () => { events.push('shots'); return Promise.resolve(); };
                Shared.enterCharacterHall = (session, characters) => {
                    halls.push(characters.map((row) => row.name));
                    session.actor = null;
                    session.characterHall = true;
                };
            };

            // In-world, leaving, mutating, unauthenticated and destroyed sessions must ignore CreateNewChar.
            resetCreateMocks();
            for (const [label, mutator] of [
                ['active actor', (s) => { s.actor = { id: 2, name: 'Second' }; }],
                ['characterLeaving', (s) => { s.characterLeaving = true; }],
                ['characterMutating', (s) => { s.characterMutating = true; }],
                ['missing accountId', (s) => { s.accountId = null; }],
                ['destroyed socket', (s) => { s.socket.destroyed = true; }]
            ]) {
                const blocked = newSession();
                mutator(blocked);
                const actorBefore = blocked.actor;
                await createNewChar(blocked, createPacket('BlockedHero'));
                await settle();
                assert.strictEqual(nameCheckCalls, 0, `${label}: CreateNewChar never queries character names`);
                assert.strictEqual(createCalls, 0, `${label}: CreateNewChar never creates a character`);
                assert.deepStrictEqual(blocked.sent, [], `${label}: CreateNewChar sends no packets`);
                assert.strictEqual(blocked.actor, actorBefore, `${label}: session.actor stays untouched`);
                assert.deepStrictEqual(halls, [], `${label}: CreateNewChar never enters character hall`);
            }

            // Positive control: lobby CreateNewChar creates character, refreshes hall, releases lock.
            resetCreateMocks();
            const lobbyCreate = newSession();
            const lobbyCreateDone = createNewChar(lobbyCreate, createPacket('LobbyHero'));
            assert.strictEqual(lobbyCreate.characterMutating, true);
            await settle();
            assert.strictEqual(reads.length, 1, 'lobby CreateNewChar reloads character list after starter writes');
            release([0]);
            await lobbyCreateDone;
            assert.strictEqual(lobbyCreate.characterMutating, false, 'CreateNewChar releases characterMutating on completion');
            assert.strictEqual(createCalls, 1);
            assert.deepStrictEqual(events, ['create', 'skill', 'item', 'shots', 'shortcut']);
            assert.deepStrictEqual(lobbyCreate.sent, [{ packet: 'CharCreateSuccess' }]);
            assert.deepStrictEqual(halls, [['First', 'Second']]);
            enterCharCreation(lobbyCreate);
            assert.deepStrictEqual(lobbyCreate.sent.at(-1), { packet: 'CharTemplates' }, 'follow-up lobby packet succeeds');

            // Double-click CreateNewChar('Hero') + CreateNewChar('Hero') during starter-kit writes:
            // created once, CharCreateSuccess + enterCharacterHall fire, zero spurious CharCreateFail(0x02).
            resetCreateMocks();
            const existingNames = new Set();
            const starterGate = deferred();
            Database.fetchCharacterName = (name) => {
                nameCheckCalls++;
                return Promise.resolve(existingNames.has(name) ? [{ name }] : []);
            };
            Database.createCharacter = (_accountId, data) => {
                createCalls++;
                events.push('create');
                existingNames.add(data.name);
                return Promise.resolve({ insertId: 101 });
            };
            Database.setSkill = () => { events.push('skill'); return starterGate.promise; };
            const doubleCreate = newSession();
            const firstCreate = createNewChar(doubleCreate, createPacket('Hero'));
            await settle();
            assert.strictEqual(createCalls, 1);
            assert.strictEqual(doubleCreate.characterMutating, true);
            // Second click + other lobby packets arrive while starter writes are in flight.
            assert.strictEqual(createNewChar(doubleCreate, createPacket('Hero')), undefined);
            assert.strictEqual(charSelected(doubleCreate, slot(0)), undefined);
            assert.strictEqual(charDelete(doubleCreate, deleteSlot(0)), undefined);
            assert.strictEqual(enterCharCreation(doubleCreate), undefined);
            assert.strictEqual(nameCheckCalls, 1, 'double-click CreateNewChar never re-queries name table');
            starterGate.resolve();
            await settle();
            assert.strictEqual(reads.length, 1);
            release([0]);
            await firstCreate;
            assert.strictEqual(doubleCreate.characterMutating, false);
            assert.strictEqual(createCalls, 1, 'Hero is created exactly once');
            assert.deepStrictEqual(doubleCreate.sent, [{ packet: 'CharCreateSuccess' }], 'zero false CharCreateFail(0x02) sent');
            assert.deepStrictEqual(halls, [['First', 'Second']]);

            // Duplicate-name early exit clears characterMutating so a follow-up attempt succeeds.
            resetCreateMocks();
            Database.fetchCharacterName = (name) => {
                nameCheckCalls++;
                return Promise.resolve(name === 'TakenHero' ? [{ name }] : []);
            };
            const dupSession = newSession();
            await createNewChar(dupSession, createPacket('TakenHero'));
            assert.strictEqual(dupSession.characterMutating, false, 'duplicate-name exit releases characterMutating');
            assert.deepStrictEqual(dupSession.sent, [{ packet: 'CharCreateFail', reason: 0x02 }]);
            const retryCreate = createNewChar(dupSession, createPacket('FreshHero'));
            await settle();
            release([0]);
            await retryCreate;
            assert.strictEqual(dupSession.characterMutating, false);
            assert.strictEqual(createCalls, 1, 'positive control: retry after duplicate-name fail creates character');
            assert.deepStrictEqual(dupSession.sent, [
                { packet: 'CharCreateFail', reason: 0x02 },
                { packet: 'CharCreateSuccess' }
            ]);

            // Disconnect / characterLeaving at all 4 async boundaries aborts cleanly and releases characterMutating.
            for (const [label, rows] of [['available name', []], ['duplicate name', [{ name: 'TakenHero' }]]]) {
                resetCreateMocks();
                const nameGate = deferred();
                Database.fetchCharacterName = () => { nameCheckCalls++; return nameGate.promise; };
                const session = newSession();
                const pending = createNewChar(session, createPacket('TakenHero'));
                session.characterLeaving = true;
                nameGate.resolve(rows);
                await pending;
                assert.strictEqual(session.characterMutating, false, `${label}: boundary 1 clears lock`);
                assert.strictEqual(classInfoCalls, 0, `${label}: boundary 1 skips fetchClassInformation`);
                assert.strictEqual(createCalls, 0, `${label}: boundary 1 skips createCharacter`);
                assert.deepStrictEqual(session.sent, [], `${label}: boundary 1 sends no packet`);
                assert.deepStrictEqual(halls, []);
            }

            resetCreateMocks();
            const classGate = deferred();
            Shared.fetchClassInformation = () => { classInfoCalls++; return classGate.promise; };
            const raceClass = newSession();
            const pendingClass = createNewChar(raceClass, createPacket('ClassRaceHero'));
            await settle();
            raceClass.socket.destroyed = true;
            classGate.resolve({ vitals: { maxHp: 100, maxMp: 50 } });
            await pendingClass;
            assert.strictEqual(raceClass.characterMutating, false, 'boundary 2 clears lock');
            assert.strictEqual(createCalls, 0, 'boundary 2 skips createCharacter');
            assert.deepStrictEqual(raceClass.sent, []);
            assert.deepStrictEqual(halls, []);

            resetCreateMocks();
            const starterExitGate = deferred();
            Database.setSkill = () => { events.push('skill'); return starterExitGate.promise; };
            const raceStarter = newSession();
            const pendingStarter = createNewChar(raceStarter, createPacket('StarterRaceHero'));
            await settle();
            assert.strictEqual(createCalls, 1);
            raceStarter.characterLeaving = true;
            starterExitGate.resolve();
            await pendingStarter;
            assert.strictEqual(raceStarter.characterMutating, false, 'boundary 3 clears lock');
            assert.strictEqual(reads.length, 0, 'boundary 3 skips post-create fetchCharacters');
            assert.deepStrictEqual(raceStarter.sent, [], 'boundary 3 sends no CharCreateSuccess');
            assert.deepStrictEqual(halls, []);

            resetCreateMocks();
            const raceHall = newSession();
            const pendingHall = createNewChar(raceHall, createPacket('HallRaceHero'));
            await settle();
            assert.strictEqual(reads.length, 1);
            assert.deepStrictEqual(raceHall.sent, [{ packet: 'CharCreateSuccess' }]);
            raceHall.socket.destroyed = true;
            release([0]);
            await pendingHall;
            assert.strictEqual(raceHall.characterMutating, false, 'boundary 4 clears lock');
            assert.deepStrictEqual(halls, [], 'boundary 4 skips enterCharacterHall');

            // Starter-kit write (setSkill / setItem) rejecting after socket disconnect:
            // suppresses CharCreateFail, clears characterMutating, zero unhandled rejections.
            for (const failingWrite of ['setSkill', 'setItem']) {
                resetCreateMocks();
                const writeGate = deferred();
                Database[failingWrite] = () => { events.push(failingWrite); return writeGate.promise; };
                const disconnectedErr = newSession();
                const pendingErr = createNewChar(disconnectedErr, createPacket(`Disc${failingWrite}`));
                await settle();
                disconnectedErr.socket.destroyed = true;
                writeGate.reject(new Error(`injected ${failingWrite} failure after disconnect`));
                await pendingErr;
                assert.strictEqual(disconnectedErr.characterMutating, false, `${failingWrite} failure clears lock after disconnect`);
                assert.deepStrictEqual(disconnectedErr.sent, [], `${failingWrite} failure after disconnect sends no CharCreateFail`);
            }

            // Positive control: starter-kit write failing while still in lobby sends CharCreateFail(0x00) and clears lock.
            resetCreateMocks();
            const liveFailGate = deferred();
            Database.setSkill = () => liveFailGate.promise;
            const liveError = newSession();
            const pendingLiveErr = createNewChar(liveError, createPacket('LiveErrHero'));
            await settle();
            liveFailGate.reject(new Error('injected live starter failure'));
            await pendingLiveErr;
            assert.strictEqual(liveError.characterMutating, false, 'live failure releases characterMutating');
            assert.deepStrictEqual(liveError.sent, [{ packet: 'CharCreateFail', reason: 0x00 }],
                'positive control: active lobby session receives CharCreateFail(0x00)');

            // Sync throw from fetchCharacterName clears characterMutating immediately.
            resetCreateMocks();
            Database.fetchCharacterName = () => { throw new Error('sync name throw'); };
            const syncCreateErr = newSession();
            assert.throws(() => createNewChar(syncCreateErr, createPacket('SyncErrHero')), /sync name throw/);
            assert.strictEqual(syncCreateErr.characterMutating, false, 'sync throw clears characterMutating');
        }

        // --- EnterCharCreation (0x0e) lobby guards and positive control ---
        {
            for (const [label, mutator] of [
                ['active actor', (s) => { s.actor = { id: 2, name: 'Second' }; }],
                ['characterLeaving', (s) => { s.characterLeaving = true; }],
                ['characterMutating', (s) => { s.characterMutating = true; }],
                ['missing accountId', (s) => { s.accountId = null; }],
                ['destroyed socket', (s) => { s.socket.destroyed = true; }]
            ]) {
                const blocked = newSession();
                blocked.characterSelection = 5;
                mutator(blocked);
                enterCharCreation(blocked);
                assert.deepStrictEqual(blocked.sent, [], `${label}: EnterCharCreation sends no packets`);
                assert.strictEqual(blocked.characterSelection, 5, `${label}: EnterCharCreation does not bump characterSelection`);
            }

            const lobby = newSession();
            lobby.characterSelection = 5;
            enterCharCreation(lobby);
            assert.strictEqual(lobby.characterSelection, 6, 'positive control: lobby EnterCharCreation bumps characterSelection');
            assert.deepStrictEqual(lobby.sent, [{ packet: 'CharTemplates' }],
                'positive control: lobby EnterCharCreation sends CharTemplates');
        }

        // --- Pre-AuthLogin / lobby opcode gate (Session.dataReceive) and CharSelected out-of-range guard ---
        {
            const Frame = invoke('Packet/Frame');
            const Session = invoke('GameServer/Session');
            const Opcodes = invoke('GameServer/Network/Opcodes');
            const preAuth = new Session({ destroyed: false, destroy() { this.destroyed = true; } });
            const postAuthPendingHall = new Session({ destroyed: false, destroy() { this.destroyed = true; } });
            postAuthPendingHall.accountId = 'headless-account-121';
            const hallSession = new Session({ destroyed: false, destroy() { this.destroyed = true; } });
            hallSession.accountId = 'headless-account-121';
            hallSession.characterHall = true;
            const inWorldSession = new Session({ destroyed: false, destroy() { this.destroyed = true; } });
            inWorldSession.accountId = 'headless-account-121';
            inWorldSession.characterHall = false;
            inWorldSession.actor = { fetchId: () => 121 };

            const observed = [];
            const trackedOpcodes = [0x00, 0x03, 0x08, 0x09, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x2f, 0x46];
            const savedHandlers = new Map(trackedOpcodes.map((op) => [op, Opcodes.table[op]]));
            let calls = 0;
            for (const op of trackedOpcodes) {
                Opcodes.table[op] = () => {
                    observed.push(op);
                    if (op === 0x0f) calls++;
                };
            }
            try {
                // Positive control: authenticated characterHall ignores 0x0f ItemsList.
                hallSession.dataReceive(Frame.frame(Buffer.from([0x0f])));
                assert.strictEqual(calls, 0, 'positive control: characterHall must ignore 0x0f');

                // Bug assertion: pre-AuthLogin session (no accountId, no actor) must also ignore 0x0f.
                preAuth.dataReceive(Frame.frame(Buffer.from([0x0f])));
                assert.strictEqual(calls, 0, 'pre-AuthLogin session must block 0x0f ItemsList');

                // Pre-AuthLogin allows only 0x00, 0x08, 0x09 and drops lobby/in-world opcodes and empty frames.
                observed.length = 0;
                for (const op of [0x03, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x2f, 0x46]) {
                    preAuth.dataReceive(Frame.frame(Buffer.from([op])));
                }
                preAuth.dataReceive(Buffer.from([2, 0]));
                assert.deepStrictEqual(observed, [], 'pre-AuthLogin must drop lobby, in-world, and empty frames');
                for (const op of [0x00, 0x08, 0x09]) {
                    preAuth.dataReceive(Frame.frame(Buffer.from([op])));
                }
                assert.deepStrictEqual(observed, [0x00, 0x08, 0x09], 'positive control: pre-AuthLogin allows 0x00, 0x08, 0x09');

                // Authenticated session without an attached actor (characterHall or pre-hall window) allows only lobby opcodes.
                for (const lobbySession of [postAuthPendingHall, hallSession]) {
                    observed.length = 0;
                    for (const op of [0x03, 0x0f, 0x2f, 0x46]) {
                        lobbySession.dataReceive(Frame.frame(Buffer.from([op])));
                    }
                    assert.deepStrictEqual(observed, [], 'actorless authenticated session must block EnterWorld and in-world opcodes');
                    for (const op of [0x00, 0x08, 0x09, 0x0b, 0x0c, 0x0d, 0x0e]) {
                        lobbySession.dataReceive(Frame.frame(Buffer.from([op])));
                    }
                    assert.deepStrictEqual(observed, [0x00, 0x08, 0x09, 0x0b, 0x0c, 0x0d, 0x0e],
                        'positive control: lobby session allows all lobby opcodes');
                }

                // Transition after CharSelected attaches an actor: EnterWorld (0x03) and in-world opcodes dispatch cleanly.
                observed.length = 0;
                inWorldSession.dataReceive(Frame.frame(Buffer.from([0x03])));
                inWorldSession.dataReceive(Frame.frame(Buffer.from([0x0f])));
                inWorldSession.dataReceive(Frame.frame(Buffer.from([0x2f])));
                inWorldSession.dataReceive(Frame.frame(Buffer.from([0x46])));
                assert.deepStrictEqual(observed, [0x03, 0x0f, 0x2f, 0x46],
                    'positive control: authenticated session with actor allows EnterWorld and in-world opcodes');
            } finally {
                for (const [op, handler] of savedHandlers.entries()) Opcodes.table[op] = handler;
            }
        }

        {
            const SendPacket = invoke('Packet/Send');
            const origFetch = Shared.fetchCharacters;
            const origClass = Shared.fetchClassInformation;
            const origResp = ServerResponse.charSelected;
            Shared.fetchCharacters = () => Promise.resolve([{ id: 1, name: 'headless-char-121', classId: 0 }]);
            Shared.fetchClassInformation = () => Promise.resolve({ vitals: { maxHp: 100, maxMp: 50 } });
            ServerResponse.charSelected = () => Buffer.from([0x15]);
            try {
                const session = {
                    accountId: 'headless-account-121',
                    socket: { destroyed: false },
                    sent: [],
                    setActor(props) { this.actor = { ...props, fetchId: () => props.id, fetchLocX: () => 0, fetchLocY: () => 0, fetchLocZ: () => 0, setLocXYZH() {} }; },
                    dataSendToMe(p) { this.sent.push(p); }
                };
                // Positive control: slot 0 succeeds and sends CharSelected.
                await charSelected(session, new SendPacket(0x0d).writeD(0).buffer);
                assert.strictEqual(session.sent.length, 1, 'positive control: slot 0 must send CharSelected');

                // Bug assertions: out-of-range (99, -1) and truncated buffers must not reject with TypeError.
                session.actor = null;
                for (const badPacket of [
                    new SendPacket(0x0d).writeD(99).buffer,
                    new SendPacket(0x0d).writeD(-1).buffer,
                    Buffer.from([0x0d, 0x00])
                ]) {
                    await assert.doesNotReject(
                        () => Promise.resolve(charSelected(session, badPacket)),
                        'out-of-range or truncated characterSlot must not throw'
                    );
                    assert.strictEqual(session.actor, null, 'invalid characterSlot must not attach an actor');
                    assert.strictEqual(session.sent.length, 1, 'invalid characterSlot must not send CharSelected');
                }
            } finally {
                Shared.fetchCharacters = origFetch;
                Shared.fetchClassInformation = origClass;
                ServerResponse.charSelected = origResp;
            }
        }

        {
            const SendPacket = invoke('Packet/Send');
            const origFetch = Shared.fetchCharacters;
            const origHall = Shared.enterCharacterHall;
            const origDel = Database.deleteCharacter;
            const origLeave = AfkTradeService.leave;
            const deleted = [];
            let leaveCalls = 0;
            let hallCalls = 0;
            Shared.fetchCharacters = () => Promise.resolve([{ id: 101, name: 'HeadlessChar1' }]);
            Shared.enterCharacterHall = () => { hallCalls++; };
            AfkTradeService.leave = () => { leaveCalls++; return Promise.resolve(); };
            Database.deleteCharacter = (_acc, name) => { deleted.push(name); return Promise.resolve({ affectedRows: 1, meetings: [] }); };
            try {
                const makeLobby = () => ({
                    accountId: 'headless-account-w5',
                    socket: { destroyed: false },
                    sent: [],
                    dataSendToMe(p) { this.sent.push(p); }
                });
                // Positive control: valid slot 0 deletes cleanly.
                await charDelete(makeLobby(), new SendPacket(0x0c).writeD(0).buffer);
                assert.deepStrictEqual(deleted, ['HeadlessChar1'], 'positive control: valid slot 0 must delete');
                assert.strictEqual(leaveCalls, 1);
                assert.strictEqual(hallCalls, 1);

                // Bug assertions: out-of-range slots (-1, 99) and truncated buffers must resolve cleanly without TypeError.
                const badLobby = makeLobby();
                await assert.doesNotReject(
                    () => Promise.resolve(charDelete(badLobby, new SendPacket(0x0c).writeD(99).buffer)),
                    'CharDelete out-of-range slot 99 must not reject with TypeError'
                );
                assert.strictEqual(badLobby.characterMutating, false, 'out-of-range slot 99 clears characterMutating');
                await assert.doesNotReject(
                    () => Promise.resolve(charDelete(badLobby, new SendPacket(0x0c).writeD(-1).buffer)),
                    'CharDelete negative slot -1 must not reject with TypeError'
                );
                assert.ok(!badLobby.characterMutating, 'negative slot -1 does not leave characterMutating set');
                await assert.doesNotReject(
                    () => Promise.resolve(charDelete(badLobby, Buffer.from([0x0c, 0x00]))),
                    'CharDelete truncated buffer must not throw RangeError'
                );
                assert.ok(!badLobby.characterMutating, 'truncated CharDelete does not leave characterMutating set');

                // Empty account roster: slot 0 must also resolve cleanly without TypeError or DB mutation.
                Shared.fetchCharacters = () => Promise.resolve([]);
                const emptyLobby = makeLobby();
                await assert.doesNotReject(
                    () => Promise.resolve(charDelete(emptyLobby, new SendPacket(0x0c).writeD(0).buffer)),
                    'CharDelete slot 0 on empty account must not reject with TypeError'
                );
                assert.strictEqual(emptyLobby.characterMutating, false, 'empty-account CharDelete clears characterMutating');
                assert.deepStrictEqual(deleted, ['HeadlessChar1'], 'invalid CharDelete requests must not delete any character');
                assert.strictEqual(leaveCalls, 1, 'invalid CharDelete requests must not call AfkTradeService.leave');
                assert.strictEqual(hallCalls, 1, 'invalid CharDelete requests must not re-enter character hall');
            } finally {
                Shared.fetchCharacters = origFetch;
                Shared.enterCharacterHall = origHall;
                AfkTradeService.leave = origLeave;
                Database.deleteCharacter = origDel;
            }
        }

        // --- AuthLogin (0x08) re-auth, concurrency, failure cleanup and malformed packet guards ---
        {
            const savedAuth = {
                fetchCharacters: Shared.fetchCharacters,
                enterCharacterHall: Shared.enterCharacterHall,
                enterGame: AutopilotRuntime.enterGame
            };
            const halls = [], fetched = [];
            try {
                AutopilotRuntime.enterGame = (data, enter) => Promise.resolve(enter(data.username));
                Shared.fetchCharacters = (account) => {
                    fetched.push(account);
                    return Promise.resolve([{ id: 1, name: `char_${account}` }]);
                };
                Shared.enterCharacterHall = (session, chars) => {
                    halls.push({ accountId: session.accountId, chars });
                    session.characterHall = true;
                    session.actor = null;
                };

                // Positive control: fresh unauthenticated session authenticates cleanly.
                const fresh = {
                    socket: { destroyed: false, destroy() { this.destroyed = true; } },
                    accountId: null, actor: null, errors: [],
                    setAccountId(acc) { this.accountId = acc; },
                    error(err) { this.errors.push(err); }
                };
                await authLogin(fresh, loginPacket('headless_1'));
                assert.strictEqual(fresh.accountId, 'headless_1');
                assert.strictEqual(halls.length, 1);
                assert.strictEqual(fresh.socket.destroyed, false);
                assert.strictEqual(fresh.authPending, false);

                // Already-authenticated lobby session must ignore second AuthLogin.
                await authLogin(fresh, loginPacket('headless_2'));
                assert.strictEqual(fresh.accountId, 'headless_1',
                    'authenticated lobby session must not switch accountId on second AuthLogin');
                assert.strictEqual(fetched.includes('headless_2'), false);
                assert.strictEqual(halls.length, 1);

                // Live in-world session must ignore AuthLogin and keep its actor intact.
                const liveActor = { fetchId: () => 500001 };
                const inWorld = {
                    socket: { destroyed: false, destroy() { this.destroyed = true; } },
                    accountId: 'headless_1', characterHall: false, actor: liveActor, errors: [],
                    setAccountId(acc) { this.accountId = acc; },
                    error(err) { this.errors.push(err); }
                };
                await authLogin(inWorld, loginPacket('headless_2'));
                assert.strictEqual(inWorld.accountId, 'headless_1');
                assert.strictEqual(inWorld.actor, liveActor);
                assert.strictEqual(halls.length, 1);

                // Concurrent AuthLogin while first is still resolving must not race.
                let resolvePendingFetch;
                Shared.fetchCharacters = (account) => {
                    fetched.push(account);
                    return new Promise((resolve) => {
                        resolvePendingFetch = () => resolve([{ id: 2, name: `char_${account}` }]);
                    });
                };
                const racing = {
                    socket: { destroyed: false, destroy() { this.destroyed = true; } },
                    accountId: null, actor: null, errors: [],
                    setAccountId(acc) { this.accountId = acc; },
                    error(err) { this.errors.push(err); }
                };
                const hallsBeforeRace = halls.length;
                const p1 = authLogin(racing, loginPacket('headless_1'));
                const p2 = authLogin(racing, loginPacket('headless_2'));
                resolvePendingFetch();
                await Promise.all([p1, p2]);
                assert.strictEqual(racing.accountId, 'headless_1');
                assert.strictEqual(halls.length, hallsBeforeRace + 1);
                assert.strictEqual(racing.authPending, false);

                // Async enterGame window (before accountId is set): authPending alone blocks pipelined 0x08.
                Shared.fetchCharacters = (account) => {
                    fetched.push(account);
                    return Promise.resolve([{ id: 3, name: `char_${account}` }]);
                };
                let enterGameCalls = 0;
                const handoffGate = deferred();
                AutopilotRuntime.enterGame = (data, enter) => {
                    enterGameCalls++;
                    return handoffGate.promise.then(() => enter(data.username));
                };
                const handoffSession = {
                    socket: { destroyed: false, destroy() { this.destroyed = true; } },
                    accountId: null, actor: null, errors: [],
                    setAccountId(acc) { this.accountId = acc; },
                    error(err) { this.errors.push(err); }
                };
                const hallsBeforeHandoff = halls.length;
                const h1 = authLogin(handoffSession, loginPacket('headless_1'));
                assert.strictEqual(handoffSession.authPending, true, 'authPending must be set during async enterGame');
                assert.strictEqual(handoffSession.accountId, null, 'accountId is still unset during async handoff');
                const h2 = authLogin(handoffSession, loginPacket('headless_2'));
                assert.strictEqual(h2, undefined, 'second AuthLogin during authPending must be ignored synchronously');
                assert.strictEqual(enterGameCalls, 1, 'authPending must block duplicate enterGame calls');
                handoffGate.resolve();
                await h1;
                assert.strictEqual(handoffSession.accountId, 'headless_1');
                assert.strictEqual(handoffSession.authPending, false);
                assert.strictEqual(halls.length, hallsBeforeHandoff + 1);

                // Disconnect or characterLeaving while enterGame is awaiting bails cleanly and clears authPending.
                for (const [label, abort] of [
                    ['destroyed socket during enterGame', (s) => { s.socket.destroyed = true; }],
                    ['characterLeaving during enterGame', (s) => { s.characterLeaving = true; }]
                ]) {
                    const gate = deferred();
                    AutopilotRuntime.enterGame = (data, enter) => gate.promise.then(() => enter(data.username));
                    const aborting = {
                        socket: { destroyed: false, destroy() { this.destroyed = true; } },
                        accountId: null, actor: null, errors: [],
                        setAccountId(acc) { this.accountId = acc; },
                        error(err) { this.errors.push(err); }
                    };
                    const hallsBefore = halls.length;
                    const pending = authLogin(aborting, loginPacket('headless_1'));
                    abort(aborting);
                    gate.resolve();
                    await pending;
                    assert.strictEqual(aborting.accountId, null, `${label}: must not bind accountId`);
                    assert.strictEqual(aborting.authPending, false, `${label}: must clear authPending`);
                    assert.strictEqual(halls.length, hallsBefore, `${label}: must not enter character hall`);
                }

                // Failed enterGame (async rejection and sync throw) drops session and resets authPending (never wedges).
                AutopilotRuntime.enterGame = () => Promise.reject(new Error('injected async enterGame failure'));
                const asyncFail = {
                    socket: { destroyed: false, destroy() { this.destroyed = true; } },
                    accountId: null, actor: null, errors: [],
                    setAccountId(acc) { this.accountId = acc; },
                    error(err) { this.errors.push(err); }
                };
                await authLogin(asyncFail, loginPacket('headless_1'));
                assert.strictEqual(asyncFail.authPending, false, 'async enterGame rejection must reset authPending');
                assert.strictEqual(asyncFail.socket.destroyed, true);
                assert.strictEqual(asyncFail.errors.length, 1);

                // Verify authPending is not wedged after an enterGame failure if a session is reused/retried.
                const nonDestroyingRetry = {
                    socket: { destroyed: false, destroy() {} },
                    accountId: null, actor: null, errors: [],
                    setAccountId(acc) { this.accountId = acc; },
                    error(err) { this.errors.push(err); }
                };
                await authLogin(nonDestroyingRetry, loginPacket('headless_1'));
                assert.strictEqual(nonDestroyingRetry.authPending, false);
                assert.strictEqual(nonDestroyingRetry.accountId, null);
                assert.strictEqual(nonDestroyingRetry.errors.length, 1);
                AutopilotRuntime.enterGame = (data, enter) => Promise.resolve(enter(data.username));
                const hallsBeforeRetry = halls.length;
                await authLogin(nonDestroyingRetry, loginPacket('headless_1'));
                assert.strictEqual(nonDestroyingRetry.accountId, 'headless_1', 'authPending reset must allow recovery after failure');
                assert.strictEqual(nonDestroyingRetry.authPending, false);
                assert.strictEqual(halls.length, hallsBeforeRetry + 1);

                AutopilotRuntime.enterGame = () => { throw new Error('injected sync enterGame throw'); };
                const syncFail = {
                    socket: { destroyed: false, destroy() { this.destroyed = true; } },
                    accountId: null, actor: null, errors: [],
                    setAccountId(acc) { this.accountId = acc; },
                    error(err) { this.errors.push(err); }
                };
                assert.doesNotThrow(() => authLogin(syncFail, loginPacket('headless_1')));
                assert.strictEqual(syncFail.authPending, false, 'sync enterGame throw must reset authPending');
                assert.strictEqual(syncFail.socket.destroyed, true);
                assert.strictEqual(syncFail.errors.length, 1);

                // characterLeaving during Shared.fetchCharacters skips enterCharacterHall and clears authPending.
                AutopilotRuntime.enterGame = (data, enter) => Promise.resolve(enter(data.username));
                const fetchLeaveGate = deferred();
                Shared.fetchCharacters = () => fetchLeaveGate.promise;
                const leavingDuringFetch = {
                    socket: { destroyed: false, destroy() { this.destroyed = true; } },
                    accountId: null, actor: null, errors: [],
                    setAccountId(acc) { this.accountId = acc; },
                    error(err) { this.errors.push(err); }
                };
                const hallsBeforeLeaveFetch = halls.length;
                const pendingLeaveFetch = authLogin(leavingDuringFetch, loginPacket('headless_1'));
                leavingDuringFetch.characterLeaving = true;
                fetchLeaveGate.resolve([{ id: 4, name: 'char_headless_1' }]);
                await pendingLeaveFetch;
                assert.strictEqual(leavingDuringFetch.authPending, false, 'characterLeaving during fetchCharacters clears authPending');
                assert.strictEqual(halls.length, hallsBeforeLeaveFetch, 'characterLeaving during fetchCharacters skips enterCharacterHall');

                // Shared.fetchCharacters rejection drops session and clears authPending.
                Shared.fetchCharacters = () => Promise.reject(new Error('injected fetchCharacters failure'));
                const fetchFail = {
                    socket: { destroyed: false, destroy() { this.destroyed = true; } },
                    accountId: null, actor: null, errors: [],
                    setAccountId(acc) { this.accountId = acc; },
                    error(err) { this.errors.push(err); }
                };
                await authLogin(fetchFail, loginPacket('headless_1'));
                assert.strictEqual(fetchFail.authPending, false, 'fetchCharacters rejection must reset authPending');
                assert.strictEqual(fetchFail.socket.destroyed, true);
                assert.strictEqual(fetchFail.errors.length, 1);

                // Truncated 0x08 packet, unterminated string, and non-Buffer input drop cleanly without uncaught RangeError.
                for (const [label, badBuffer] of [
                    ['truncated keys', Buffer.concat([Buffer.from([0x08]), Buffer.from('headless_1\0', 'utf16le')])],
                    ['unterminated username', Buffer.from([0x08, 0x41, 0x00])],
                    ['non-Buffer payload', null]
                ]) {
                    const badSession = {
                        socket: { destroyed: false, destroy() { this.destroyed = true; } },
                        accountId: null, actor: null, errors: [],
                        setAccountId(acc) { this.accountId = acc; },
                        error(err) { this.errors.push(err); }
                    };
                    assert.doesNotThrow(() => authLogin(badSession, badBuffer), `${label}: must not throw`);
                    assert.strictEqual(badSession.socket.destroyed, true, `${label}: must destroy socket`);
                    assert.strictEqual(badSession.errors.length, 1, `${label}: must report error once`);
                    assert.ok(!badSession.authPending, `${label}: must not leave authPending set`);
                }

                // Entry guards for null session, characterLeaving, and already-destroyed socket.
                assert.doesNotThrow(() => authLogin(null, loginPacket('headless_1')));
                for (const [label, mutator] of [
                    ['characterLeaving', (s) => { s.characterLeaving = true; }],
                    ['destroyed socket', (s) => { s.socket.destroyed = true; }]
                ]) {
                    const guarded = {
                        socket: { destroyed: false, destroy() { this.destroyed = true; } },
                        accountId: null, actor: null, errors: [],
                        setAccountId(acc) { this.accountId = acc; },
                        error(err) { this.errors.push(err); }
                    };
                    mutator(guarded);
                    assert.strictEqual(authLogin(guarded, loginPacket('headless_1')), undefined, `${label}: ignored synchronously`);
                    assert.strictEqual(guarded.accountId, null, `${label}: does not authenticate`);
                    assert.strictEqual(guarded.errors.length, 0, `${label}: does not invoke error`);
                }
            } finally {
                Shared.fetchCharacters = savedAuth.fetchCharacters;
                Shared.enterCharacterHall = savedAuth.enterCharacterHall;
                AutopilotRuntime.enterGame = savedAuth.enterGame;
            }
        }

        assert.deepStrictEqual(unhandled, []);
        console.log('character selection stale completion ok');
    } finally {
        Object.assign(Shared, original.Shared);
        Object.assign(ServerResponse, original.ServerResponse);
        Object.assign(Database, original.Database);
        AfkTradeService.leave = original.AfkTradeService.leave;
        TradeMeetingService.acceptRows = original.TradeMeetingService.acceptRows;
        ShotStock.ensureCharacterStock = original.ShotStock.ensureCharacterStock;
        Object.assign(DataCache, original.DataCache);
    }
})().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
