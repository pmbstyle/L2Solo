const assert = require('assert');
const { useRate } = require('./helpers/progressionRate');
const fs = require('fs');
const path = require('path');
const { DatabaseSync } = require('node:sqlite');
require('../src/Global');
const DataCache = invoke('GameServer/DataCache');
const Database = invoke('Database');
const Backpack = invoke('GameServer/Actor/Backpack');
const Quests = invoke('GameServer/Quest/QuestService');
const Exchange = invoke('GameServer/Pets/PetExchange');
const World = invoke('GameServer/World/World');
const root = fs.mkdtempSync(path.join(process.cwd(), 'tmp', 'pet-ticket-items-'));
let read;
async function main() {
    DataCache.init();
    for (const id of [7548,7549,7550,7551,7552,7553,7583,7584,7585,6648,6649,6650,7582]) {
        assert.strictEqual(DataCache.items.filter(item => item.selfId === id).length, 1, `one real template for ${id}`);
    }
    const dbPath = path.join(root, 'world.sqlite');
    const seed = new DatabaseSync(dbPath);
    seed.exec(fs.readFileSync('database/sql/sqlite.sql', 'utf8'));
    seed.exec("INSERT INTO accounts(username,password) VALUES ('quest_items_test','test'); INSERT INTO characters(id,username,name,classId,race,level,maxHp,maxMp,sex,face,hair,hairColor,locX,locY,locZ) VALUES (2000001,'quest_items_test','QuestTester',0,0,50,500,300,0,0,0,0,0,0,0)");
    seed.close();
    options.default.Database.path = dbPath;
    Database.init();
    read = new DatabaseSync(dbPath);
    const packets = [];
    const session = { actor: { backpack: new Backpack({ id: 2000001, items: [], paperdoll: [] }), fetchId: () => 2000001, fetchLevel: () => 50,
        fetchName: () => 'QuestTester', fetchLocX: () => 0, fetchLocY: () => 0, fetchLocZ: () => 0, fetchHead: () => 0,
        fetchRadius: () => 10, fetchPvpFlag: () => 0, fetchKarma: () => 0, isDead: () => false,
        state: { fetchHits: () => false, fetchDead: () => false } }, dataSendToMe: packet => packets.push(packet), dataSendToMeAndOthers() {} };
    const count = id => session.actor.backpack.fetchItemFromSelfId(id)?.fetchAmount() || 0;
    const kill = id => Quests.onKill(session, { fetchSelfId: () => id });
    const event = (questId, npcId, name) => {
        session.activeNpcTalk = { selfId: npcId, objectId: 1000001 };
        return Quests.onEvent(session, { questId, name });
    };
    for (const [questId, startNpc, partnerNpc, mob, fragment, map, ticket] of [
        [43,7829,7097,171,7550,7551,7584], [42,7828,7735,68,7548,7549,7583], [44,7827,7505,919,7552,7553,7585]
    ]) {
        await Database.setCharacterQuest(2000001, questId, 'started', { cond: 2 });
        session.questStatesLoaded = false;
        if (questId === 43) {
            const templates = DataCache.items;
            DataCache.items = templates.filter(item => item.selfId !== fragment);
            try {
                await assert.rejects(Promise.race([kill(mob), new Promise((_, reject) => {
                    const timer = setTimeout(() => reject(new Error('quest queue hung')), 2000); timer.unref();
                })]), /Missing quest item template 7550/);
            } finally { DataCache.items = templates; }
        }
        await kill(1);
        assert.strictEqual(count(fragment), 0, 'unrelated mobs do not award fragments');
        const originalPreset = process.env.L2NODE_PROGRESSION_RATE;
        try {
            for (const preset of ['x1', 'x10', 'x50']) {
                useRate(preset);
                const before = count(fragment);
                await kill(mob);
                assert.strictEqual(count(fragment), before + 1, `one map piece per kill at ${preset}, with a working quest queue`);
            }
        } finally {
            useRate(originalPreset);
        }
        for (let i = 0; i < 30 && count(fragment) < 30; i++) await kill(mob);
        assert.strictEqual(count(fragment), 30);
        await kill(mob);
        assert.strictEqual(count(fragment), 30, 'fragment cap');
        assert.strictEqual(session.questStates.get(questId).getInt('cond'), 3);
        await event(questId, startNpc, 'map');
        assert.strictEqual(count(fragment), 0);
        assert.strictEqual(count(map), 1);
        await event(questId, partnerNpc, 'partner');
        assert.strictEqual(count(map), 0);
        await event(questId, startNpc, 'reward');
        assert.strictEqual(count(ticket), 1);
        assert.strictEqual(read.prepare('SELECT amount FROM items WHERE characterId=2000001 AND selfId=?').get(ticket).amount, 1);
    }
    const cougarTicket = session.actor.backpack.fetchItemFromSelfId(7584).fetchId();
    read.exec("CREATE TRIGGER reject_pet_exchange BEFORE INSERT ON items WHEN NEW.selfId = 6649 BEGIN SELECT RAISE(ABORT, 'exchange rollback probe'); END");
    await assert.rejects(Database.exchangePetTicket(2000001, cougarTicket), /exchange rollback probe/);
    assert.strictEqual(read.prepare('SELECT amount FROM items WHERE id=?').get(cougarTicket).amount, 1, 'failed output insertion rolls ticket consumption back');
    read.exec('DROP TRIGGER reject_pet_exchange');
    await Quests.giveItem(session, 7584, 1);
    World.user = { sessions: [session] };
    World.npc = { nextId: 1000100, grid: {}, spawns: [] };
    const Talk = invoke('GameServer/World/Generics/NpcTalk');
    for (const managerId of Exchange.managers) {
        const manager = { fetchSelfId: () => managerId, fetchId: () => 1000001, fetchName: () => 'Pet Manager',
            fetchTitle: () => 'Pet Manager', fetchLocX: () => 0, fetchLocY: () => 0, fetchLocZ: () => 0 };
        World.npc.spawns = [manager];
        Talk(session, manager);
        assert(packets.some(packet => packet.includes(Buffer.from('Exchange a Pet Ticket', 'utf16le'))), 'native manager dialog includes exchange');
        packets.length = 0;
        invoke('GameServer/World/Generics/NpcTalkResponse')(session, { link: 'pet-exchange' });
        assert(session.activePetExchange?.token);
    }
    for (const [ticketId, collarId, npcId] of [[7584,6649,12782], [7583,6648,12780], [7585,6650,12781]]) {
        Exchange.menu(session);
        const token = session.activePetExchange.token;
        const beforeTickets = count(ticketId);
        const ticketObjectId = session.actor.backpack.fetchItemFromSelfId(ticketId).fetchId();
        await assert.rejects(Database.exchangePetTicket(999999, ticketObjectId), /no longer owned/);
        session.activeTrade = {};
        await assert.rejects(Exchange.exchange(session, token, ticketId));
        session.activeTrade = null;
        const realX = session.actor.fetchLocX;
        session.actor.fetchLocX = () => 10000;
        await assert.rejects(Exchange.exchange(session, token, ticketId));
        session.actor.fetchLocX = realX;
        const results = await Promise.allSettled([Exchange.exchange(session, token, ticketId), Exchange.exchange(session, token, ticketId)]);
        assert.strictEqual(results.filter(result => result.status === 'fulfilled').length, 1, 'one exchange per menu request');
        assert.strictEqual(count(ticketId), beforeTickets - 1);
        assert.strictEqual(count(collarId), 1);
        await assert.rejects(Exchange.exchange(session, token, ticketId), /menu again/);
        if (beforeTickets === 1) await assert.rejects(Database.exchangePetTicket(2000001, ticketObjectId), /missing/);
        const collar = session.actor.backpack.fetchItemFromSelfId(collarId);
        assert.strictEqual(collar.fetchStackable(), false, 'each pet has its own control item');
        session.actor.backpack.spawnPetFromItem(session, { itemObjectId: collar.fetchId(), npcId });
        const pet = session.actor.pet;
        assert(pet, 'exchanged collar summons its pet');
        assert.strictEqual(pet.fetchSelfId(), npcId);
        await pet.persistTail;
        invoke('GameServer/Npc/SummonControl').unsummon(session, session.actor, pet);
        await pet.teardownTail;
        assert.strictEqual(JSON.parse(read.prepare('SELECT petData FROM items WHERE id=?').get(collar.fetchId()).petData).npcId, npcId);
    }
    Exchange.menu(session);
    const secondCougar = await Exchange.exchange(session, session.activePetExchange.token, 7584);
    const cougarItems = session.actor.backpack.fetchItems().filter(item => item.fetchSelfId() === 6649);
    assert.strictEqual(cougarItems.length, 2, 'two tickets produce independent control items');
    assert(cougarItems.every(item => item.fetchAmount() === 1));
    assert.strictEqual(read.prepare('SELECT petData FROM items WHERE id=?').get(secondCougar.id).petData, null, 'new collar has no inherited progress');

    // State guards, pending lock, weight limit, dynamic InventoryLimits (Expand Inventory 1372),
    // vitals refresh, Item.bindInventory, and actor-switch packet suppression in NpcBypasses/PetExchange
    const PetBypass = invoke('GameServer/World/Generics/NpcBypasses/PetExchange');
    await Quests.giveItem(session, 7584, 3);
    const currentManager = World.npc.spawns[0];
    currentManager.isDead = () => false;
    session.actor.fetchIsOnline = () => true;
    session.actor.state.fetchCombats = () => false;
    session.actor.state.fetchCasts = () => false;
    let petVitalsCalls = 0;
    session.actor.statusUpdateVitals = target => { if (target === session.actor) petVitalsCalls += 1; };

    const blockedGuards = [
        [() => { currentManager.isDead = () => true; }, () => { currentManager.isDead = () => false; }],
        [() => { session.actor.fetchIsOnline = () => false; }, () => { session.actor.fetchIsOnline = () => true; }],
        [() => { session.activeEnchantItem = {}; }, () => { delete session.activeEnchantItem; }],
        [() => { session.actor.state.fetchCombats = () => true; }, () => { session.actor.state.fetchCombats = () => false; }],
        [() => { session.actor.state.fetchCasts = () => true; }, () => { session.actor.state.fetchCasts = () => false; }]
    ];
    for (const [block, unblock] of blockedGuards) {
        Exchange.menu(session);
        const token = session.activePetExchange.token;
        block();
        await assert.rejects(Exchange.exchange(session, token, 7584));
        unblock();
    }

    // Weight limit: positive deltaMass blocks when exceeding fetchMaxLoad, while equal mass (20 -> 20) stays allowed
    const bagLoadNow = session.actor.backpack.fetchItems().reduce((sum, entry) => sum + Number(entry.fetchMass?.() || 0) * Number(entry.fetchAmount?.() || 0), 0);
    const cougarCollarTpl = DataCache.items.find(item => item.selfId === 6649);
    const origCollarMass = cougarCollarTpl.template.mass;
    try {
        cougarCollarTpl.template.mass = 50;
        session.actor.fetchMaxLoad = () => bagLoadNow + 5;
        Exchange.menu(session);
        await assert.rejects(Exchange.exchange(session, session.activePetExchange.token, 7584), /Weight limit/);
    } finally {
        cougarCollarTpl.template.mass = origCollarMass;
        session.actor.fetchMaxLoad = () => bagLoadNow + 500000;
    }

    // 80/80 slots blocks when ticket stack > 1, and Expand Inventory skill (1372) raises SQLite & service capacity above 80
    const ticketEntry = session.actor.backpack.fetchItemFromSelfId(7584);
    assert.strictEqual(ticketEntry.fetchAmount(), 3);
    const fillNeed = 80 - session.actor.backpack.fetchItems().length;
    for (let i = 0; i < fillNeed; i += 1) {
        const filler = await Database.setItem(2000001, { selfId: 1, name: 'Short Sword', amount: 1, equipped: false, slot: 0 });
        session.actor.backpack.insertItem(Number(filler.insertId), 1, { amount: 1 });
    }
    assert.strictEqual(session.actor.backpack.fetchItems().length, 80);
    Exchange.menu(session);
    await assert.rejects(Exchange.exchange(session, session.activePetExchange.token, 7584), /Inventory is full/);
    await assert.rejects(Database.exchangePetTicket(2000001, ticketEntry.fetchId()), /Inventory is full/);

    // Grant Expand Inventory (1372 lv1 -> 86 slots): now succeeds via PetBypass, refreshes vitals, rebinds backpack
    read.prepare("INSERT INTO skills(characterId,selfId,level,name,passive) VALUES (2000001,1372,1,'Expand Inventory',1)").run();
    session.actor.skillset = { fetchSkill: skillId => (skillId === 1372 ? { fetchLevel: () => 1 } : null) };
    const revBeforePet = Number(session.actor.backpack.inventoryRevision || 0);
    Exchange.menu(session);
    await PetBypass(session, ['pet-exchange', 'exchange', session.activePetExchange.token, '7584']);
    assert.strictEqual(count(7584), 2);
    assert.strictEqual(petVitalsCalls, 1, 'pet ticket exchange refreshes actor vitals/load');
    assert(Number(session.actor.backpack.inventoryRevision || 0) > revBeforePet);
    const revBound = Number(session.actor.backpack.inventoryRevision || 0);
    ticketEntry.setAmount(ticketEntry.fetchAmount() - 1);
    assert.strictEqual(Number(session.actor.backpack.inventoryRevision || 0), revBound + 1, 'pet ticket exchange rebinds backpack items');
    ticketEntry.setAmount(ticketEntry.fetchAmount() + 1);

    // Leaving session receives zero packets from NpcBypasses/PetExchange
    session.characterLeaving = true;
    packets.length = 0;
    await PetBypass(session, ['pet-exchange']);
    assert.strictEqual(packets.length, 0, 'leaving session receives no pet-exchange packets');
    delete session.characterLeaving;

    // petExchangePending prevents a second concurrent exchange while DB write is in flight,
    // and NpcBypasses/PetExchange must not overwrite activePetExchange/re-render menu on concurrent rejection
    const origExchangeTicket = Database.exchangePetTicket;
    let releaseTicket;
    const ticketStarted = new Promise(resolve => {
        Database.exchangePetTicket = async (...args) => {
            resolve();
            await new Promise(done => { releaseTicket = done; });
            return origExchangeTicket.apply(Database, args);
        };
    });
    let firstCall = null;
    try {
        Exchange.menu(session);
        const firstToken = session.activePetExchange.token;
        firstCall = Exchange.exchange(session, firstToken, 7584);
        await ticketStarted;
        await PetBypass(session, ['pet-exchange', 'exchange', firstToken, '7584']);
        assert.strictEqual(session.activePetExchange, null, 'concurrent bypass rejection must not re-issue menu token while commit is pending');
        Exchange.menu(session);
        const secondToken = session.activePetExchange.token;
        await assert.rejects(Exchange.exchange(session, secondToken, 7584), /menu again/);
        releaseTicket();
        await firstCall;
        firstCall = null;
    } finally {
        releaseTicket?.();
        if (firstCall) await firstCall.catch(() => {});
        Database.exchangePetTicket = origExchangeTicket;
    }

    assert(invoke('GameServer/World/Generics/NpcShopBuyLists').fetchForNpc(7829).some(item => item.selfId === 7582), 'Cooper sells baby food');
    assert.strictEqual(read.prepare('PRAGMA quick_check').get().quick_check, 'ok');
    console.log('Pet ticket drops, quest completion, manager exchanges, replay rejection and pet summoning passed');
}
main().catch(error => { console.error(error); process.exitCode = 1; }).finally(async () => {
    const session = World.user?.sessions?.[0];
    session?.actor?.pet?.destructor(session);
    read?.close(); await Database.close(); fs.rmSync(root, { recursive: true, force: true });
});
