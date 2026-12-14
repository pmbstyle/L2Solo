const assert = require('assert');
const fs = require('fs');
const path = require('path');
const isolated = require('./helpers/isolatedSocialDatabase')('pet_system', path.resolve(__dirname, '..'));
require('./helpers/databaseIsolation');
const { DatabaseSync } = require('node:sqlite');
require('../src/Global');
isolated.assertConfigured(options.default);
const Rules = invoke('GameServer/Pets/PetRules');
const Runtime = invoke('GameServer/Pets/PetRuntime');
const Inventory = invoke('GameServer/Pets/PetInventory');
const Backpack = invoke('GameServer/Actor/Backpack');
const DataCache = invoke('GameServer/DataCache');
const World = invoke('GameServer/World/World');
const Database = invoke('Database');
const Control = invoke('GameServer/Npc/SummonControl');
const Response = invoke('GameServer/Network/Response');
const temp = isolated.directory;
const dbPath = isolated.world;
function owner(backpack) {
    const packets = [];
    const actor = { backpack, pet: null, mounted: false, fetchId: () => 2000001, fetchName: () => 'PetOwner', fetchLevel: () => 40,
        fetchLocX: () => 0, fetchLocY: () => 0, fetchLocZ: () => 0, fetchHead: () => 0, fetchRadius: () => 10,
        fetchPvpFlag: () => 0, fetchKarma: () => 0, fetchIsOnline: () => true, isDead: () => false, state: { fetchHits: () => false, fetchDead: () => false } };
    const session = { actor, packets, dataSendToMe: p => packets.push(p), dataSendToMeAndOthers: p => packets.push(p) };
    actor.session = session;
    return session;
}
async function main() {
    DataCache.init();
    const seed = new DatabaseSync(dbPath);
    seed.exec(fs.readFileSync('database/sql/sqlite.sql', 'utf8'));
    seed.exec("INSERT INTO accounts(username,password) VALUES ('pet_test','test'); INSERT INTO characters(id,username,name,classId,race,level,maxHp,maxMp,sex,face,hair,hairColor,locX,locY,locZ) VALUES (2000001,'pet_test','PetOwner',0,0,40,500,300,0,0,0,0,0,0,0)");
    seed.exec("INSERT INTO items(id,selfId,name,amount,characterId) VALUES (100,2375,'Wolf Collar',1,2000001),(101,2515,'Food for Wolves',10,2000001),(102,2505,'Iron Canine',1,2000001),(103,2375,'Wolf Collar',1,2000001)");
    seed.close();
    options.default.Database.path = dbPath;
    Database.init();
    const read = new DatabaseSync(dbPath);
    const backpack = new Backpack({ id: 2000001, paperdoll: [], items: read.prepare('SELECT * FROM items').all() });
    const session = owner(backpack);
    World.user = { sessions: [session] };
    World.npc = { spawns: [], grid: {}, nextId: 9000001 };
    backpack.spawnPetFromItem(session, { itemObjectId: 100, npcId: 12077 });
    const pet = session.actor.pet;
    assert(pet, 'wolf spawns from collar');
    await pet.persistTail;
    assert.strictEqual(pet.fetchLevel(), 15);
    assert.strictEqual(pet.fetchExp(), Rules.stats(12077, 15).exp);
    assert.strictEqual(pet.fetchMaxHp(), Rules.stats(12077, 15).maxHp);
    assert.strictEqual(pet.fetchCollectiveAccur(), Rules.stats(12077, 15).accur, 'pet accuracy is already final, no NPC level addition');
    assert.strictEqual(pet.fetchMaxFeed(), Rules.stats(12077, 15).maxFeed);
    assert.strictEqual(Response.petInfo(pet, session.actor).readInt32LE(1), 2, 'native pet window uses pet type, not servitor');
    const dimensions = {12077:[13,11.5],12311:[9,10],12312:[9,10],12313:[9,10],
        12526:[23,31],12527:[23,31],12528:[23,31],12564:[10,24],12780:[12,15],12781:[7,15],12782:[11,15.7]};
    for (const [collarId, type] of Object.entries(Rules.TYPES)) {
        const collar = {fetchSelfId:()=>Number(collarId),fetchId:()=>999999,fetchPetData:()=>null,setPetData() {}};
        const candidate = Runtime.create(session, collar, {radius:1,size:1});
        const info = Response.petInfo(candidate, session.actor);
        assert.strictEqual(candidate.fetchRadius(), dimensions[type.npcId][0], 'species collision radius overrides fallback');
        assert.strictEqual(candidate.fetchSize(), dimensions[type.npcId][1], 'species collision height overrides fallback');
        assert.strictEqual(info.readDoubleLE(93), dimensions[type.npcId][0]);
        assert.strictEqual(info.readDoubleLE(101), dimensions[type.npcId][1]);
        let tail = 126;
        for (let string = 0; string < 2; string++) { while (info.readUInt16LE(tail) !== 0) tail += 2; tail += 2; }
        assert.strictEqual(info.readUInt16LE(tail + 27 * 4), type.category === 'strider' ? 1 : 0, 'C4 pet window ride button');
    }
    const status = Response.petStatusUpdate(pet);
    assert.strictEqual(status.readUInt32LE(51), pet.fetchExp(), 'client receives actual XP');
    await Inventory.rename(session, 'Fang');
    await assert.rejects(Inventory.rename(session, 'Again'));
    await Inventory.transfer(session, 101, 4, 'deposit');
    assert.strictEqual(backpack.fetchItemRaw(101).fetchAmount(), 6);
    assert.strictEqual(Inventory.items(pet)[0].fetchAmount(), 4);
    const foodId = Inventory.items(pet)[0].fetchId();
    await assert.rejects(Inventory.transfer(session, 103, 1, 'deposit'), 'cannot nest control items');
    await assert.rejects(Inventory.transfer(session, 101, 99, 'deposit'));
    await Inventory.transfer(session, 102, 1, 'deposit');
    const weapon = Inventory.items(pet).find(item => item.fetchSelfId() === 2505);
    const baseAtk = pet.fetchCollectivePAtk();
    await Inventory.use(session, weapon.fetchId());
    assert.strictEqual(pet.fetchCollectivePAtk(), baseAtk + 4);
    assert.strictEqual(invoke('GameServer/Item/ItemSlot').bodyPart(weapon), 0x020000);
    const Attack = invoke('GameServer/Actor/Attack');
    const attack = new Attack();
    const victim = { fetchCollectivePDef: () => 50, fetchDex: () => 0, fetchLocX: () => 5, fetchLocY: () => 0, fetchHead: () => 0 };
    const uncharged = attack.prepareNpcMeleeHit(pet, victim, true, () => 0.99);
    pet.setChargedSoulShot(true);
    const charged = attack.prepareNpcMeleeHit(pet, victim, true, () => 0.99);
    assert(Math.abs(charged.damage - uncharged.damage * 2) <= 1, 'beast soulshot affects pet damage');
    assert(charged.flags & Response.attack.HITFLAG_USESS);
    assert.strictEqual(pet.fetchChargedSoulShot(), false, 'charge consumed once');
    await assert.rejects(Inventory.transfer(session, weapon.fetchId(), 1, 'withdraw'));
    pet.setCurrentFeed(1);
    await Runtime.feedTick(pet);
    assert(pet.fetchCurrentFeed() > 1, 'autofeed consumes inventory food');
    assert.strictEqual(Inventory.items(pet).find(item => item.fetchId() === foodId).fetchAmount(), 3);
    const beforeXp = pet.fetchExp();
    const mob = { petDamage: new Map(), fetchHp: () => 100, fetchMaxHp: () => 100, fetchLevel: () => 15, fetchLocX: () => 0, fetchLocY: () => 0 };
    Runtime.recordDamage(mob, pet, 60);
    assert.strictEqual(Runtime.rewardDamage(mob, 1000, 100), 0.4);
    assert.strictEqual(pet.fetchExp() - beforeXp, Math.round(600 * invoke('GameServer/ProgressionRates').profile().exp));
    // Direct pet allocation above receives an already-valued pool. The kill
    // entry point first applies the owner's level gap to the mob reward.
    // These controls derive the oracle from the unchanged fixture levels,
    // not from the reward produced by NpcDied or the MobExperience helper.
    const MobExperience = invoke('GameServer/Progression/MobExperience');
    const equalLevelRewards = MobExperience.rewards(1000, 100, 15, 15);
    assert.deepStrictEqual(equalLevelRewards, { exp: 1000, sp: 100 },
        'equal-level mob rewards retain the complete authored pool');
    const ownerGapFactor = (5 / 6) ** (40 - 15 - 5);
    const gapRewards = MobExperience.rewards(1000, 100, 40, 15);
    assert.deepStrictEqual(gapRewards, { exp: 1000 * ownerGapFactor, sp: 100 * ownerGapFactor },
        'the owner-level gap scales EXP and SP before pet allocation');
    assert(gapRewards.exp < equalLevelRewards.exp,
        'the over-level owner cannot receive the equal-level reward pool');
    // Exercise the actual kill reward entry point with the pet as the killer.
    const Generics = invoke('GameServer/Actor/Generics');
    const Quests = invoke('GameServer/Quest/QuestService');
    const previous = [World.removeNpc, Generics.abortCombatState, Generics.experienceReward, Quests.onKill];
    let ownerReward = null;
    let questKiller = null;
    try {
        World.removeNpc = () => {};
        Generics.abortCombatState = () => {};
        Generics.experienceReward = (recipient, actor, exp, sp) => { ownerReward = { recipient, exp, sp }; };
        Quests.onKill = async recipient => { questKiller = recipient; };
        const target = { ...mob, petDamage: new Map(), fetchAcquiredExp: () => 1000, fetchRewardSp: () => 100 };
        Runtime.recordDamage(target, pet, 60);
        const beforeKill = pet.fetchExp();
        invoke('GameServer/Actor/Generics/NpcDied')(session, pet, target);
        assert.strictEqual(pet.fetchExp() - beforeKill, Math.round(600 * ownerGapFactor * invoke('GameServer/ProgressionRates').profile().exp));
        assert.strictEqual(ownerReward.recipient, session);
        assert.strictEqual(ownerReward.exp, Math.round(400 * ownerGapFactor), 'pet contribution is removed from the owner reward pool');
        assert.strictEqual(questKiller, session, 'pet kills are attributed to the owner quest');
    } finally {
        [World.removeNpc, Generics.abortCombatState, Generics.experienceReward, Quests.onKill] = previous;
    }
    pet.petData.exp = Rules.stats(12077, 16).exp - 1;
    Runtime.award(pet, 2);
    assert.strictEqual(pet.fetchLevel(), 16);
    const earned = pet.fetchExp();
    await Runtime.persist(pet);
    Control.unsummon(session, session.actor, pet);
    backpack.spawnPetFromItem(session, { itemObjectId: 100, npcId: 12077 });
    assert.strictEqual(session.actor.pet, null, 'cannot resummon before inventory and state saves finish');
    await pet.persistTail;
    assert.strictEqual(session.actor.pet, null);
    const saved = JSON.parse(read.prepare('SELECT petData FROM items WHERE id=100').get().petData);
    assert.strictEqual(saved.exp, earned);
    assert.strictEqual(saved.name, 'Fang');
    assert(saved.inventory.some(item => item.equipped));
    const reloaded = new Backpack({ id: 2000001, paperdoll: [], items: read.prepare('SELECT * FROM items WHERE characterId=2000001').all() });
    session.actor.backpack = reloaded;
    reloaded.spawnPetFromItem(session, { itemObjectId: 100, npcId: 12077 });
    const restored = session.actor.pet;
    assert.strictEqual(restored.fetchLevel(), 16);
    assert.strictEqual(restored.fetchName(), 'Fang');
    assert.strictEqual(restored.fetchExp(), earned);
    assert.strictEqual(restored.isHungry(), true, 'partially fed pet below 55% feed is hungry');
    assert.strictEqual(restored.fetchCollectivePAtk(), Math.round((Rules.stats(12077, 16).pAtk + 4) * 0.5), 'hungry pet suffers C4 -50% P.Atk penalty');
    restored.setCurrentFeed(restored.fetchMaxFeed());
    assert.strictEqual(restored.isHungry(), false, 'fully fed pet clears hunger');
    assert.strictEqual(restored.fetchCollectivePAtk(), Rules.stats(12077, 16).pAtk + 4, 'fed pet restores full P.Atk + weapon bonus');
    restored.destructor(session);
    restored.state.setDead(true);
    Runtime.die(restored);
    const deadline = restored.petData.deadUntil;
    const deathXp = restored.fetchExp();
    assert(deathXp < earned);
    Control.unsummon(session, session.actor, restored);
    await restored.persistTail;
    reloaded.spawnPetFromItem(session, { itemObjectId: 100, npcId: 12077 });
    const corpse = session.actor.pet;
    assert(corpse.state.fetchDead(), 'relog never revives dead pet');
    assert.strictEqual(corpse.petData.deadUntil, deadline, 'relog never resets corpse deadline');
    assert.strictEqual(corpse.fetchExp(), deathXp, 'no repeated death penalty');
    assert.strictEqual(Control.revivePet(session, corpse, 100), true);
    assert.strictEqual(corpse.fetchExp(), earned, 'resurrection recovers stored loss exactly once');
    assert.strictEqual(Control.revivePet(session, corpse, 100), false);
    await Runtime.persist(corpse);
    await Inventory.use(session, Inventory.items(corpse).find(item => item.fetchSelfId() === 2505).fetchId());
    await Inventory.transfer(session, Inventory.items(corpse).find(item => item.fetchSelfId() === 2505).fetchId(), 1, 'withdraw');
    assert(session.actor.backpack.fetchItemFromSelfId(2505));
    assert(!Inventory.items(corpse).some(item => item.fetchSelfId() === 2505));
    const loggedOutActor = session.actor;
    const transferInventory = Database.transferPetInventory;
    let enteredTransfer;
    let releaseTransfer;
    const entered = new Promise(resolve => { enteredTransfer = resolve; });
    const gate = new Promise(resolve => { releaseTransfer = resolve; });
    Database.transferPetInventory = async (...args) => { enteredTransfer(); await gate; return transferInventory(...args); };
    try {
        corpse.setCurrentFeed(1);
        const feeding = Inventory.use(session, foodId);
        await entered;
        Control.unsummon(session, session.actor, corpse);
        session.actor = null;
        releaseTransfer();
        await feeding;
        await corpse.teardownTail;
        assert.strictEqual(loggedOutActor.backpack.fetchItemRaw(100).petInUse, false, 'logout saves using the captured owner');
        const afterLogout = JSON.parse(read.prepare('SELECT petData FROM items WHERE id=100').get().petData);
        assert(afterLogout.currentFeed > 1, 'in-flight feeding completes and persists across disconnect');
        assert.strictEqual(afterLogout.inventory.find(item => item.id === foodId).amount, 2);
    } finally {
        releaseTransfer();
        Database.transferPetInventory = transferInventory;
        session.actor = loggedOutActor;
    }
    // Two collars with the same template never share pet identity or progress.
    reloaded.spawnPetFromItem(session, { itemObjectId: 103, npcId: 12077 });
    const second = session.actor.pet;
    assert.strictEqual(second.fetchLevel(), 15);
    assert.strictEqual(second.petData.name, '');
    assert.strictEqual(second.petData.inventory.length, 0);
    Runtime.remove(second, true);
    await second.expireTail;
    assert.strictEqual(read.prepare('SELECT id FROM items WHERE id=103').get(), undefined, 'expired pet loses its control item');
    // Ownership is checked inside the transaction, not only by the packet layer.
    await assert.rejects(Database.transferPetInventory(999, 100, { direction: 'withdraw', itemId: foodId, amount: 1 }));
    await Database.setItem(2000001, { selfId: 3417, name: 'Animal Lovers List', amount: 1, equipped: false, slot: 0 });
    await Database.setCharacterQuest(2000001, 419, 'started', { cond: 3, answers: 9 });
    const reward = await Database.completeWolfQuest(2000001);
    assert.strictEqual(read.prepare('SELECT selfId FROM items WHERE id=?').get(reward.id).selfId, 2375);
    await assert.rejects(Database.completeWolfQuest(2000001), /already claimed/);
    assert.strictEqual(read.prepare('SELECT state FROM character_quests WHERE characterId=2000001 AND questId=419').get().state, 'created');
    const NpcSkills = invoke('GameServer/Npc/NpcSkills');
    for (const [level, expected] of [[35,3],[55,5],[75,8],[80,9]]) {
        const heal = NpcSkills.forNpc({ fetchIsPet: () => true, fetchSelfId: () => 12312, fetchLevel: () => level }).find(skill => skill.fetchSelfId() === 4713);
        assert.strictEqual(heal.fetchLevel(), expected); assert.strictEqual(heal.fetchTargetKind(), 'self');
    }
    // Restricted items (Castle Regalia 6841, Beginner Shots 5789) must be rejected on pet deposit
    // at both service and SQLite layers; withdraw must enforce player slot/weight limits and rebind backpack.
    {
        const bag = new Backpack({ id: 2000001, paperdoll: [], items: read.prepare('SELECT * FROM items WHERE characterId=2000001').all() });
        session.actor.backpack = bag;
        let maxLoad = 100000;
        session.actor.fetchMaxLoad = () => maxLoad;
        let vitalsRefreshed = 0;
        session.actor.statusUpdateVitals = () => { vitalsRefreshed += 1; };
        bag.spawnPetFromItem(session, { itemObjectId: 100, npcId: 12077 });
        const guardPet = session.actor.pet;
        await guardPet.persistTail;

        const regaliaRow = await Database.setItem(2000001, { selfId: 6841, name: "Lord's Crown", amount: 1, equipped: false, slot: 0 });
        const shotRow = await Database.setItem(2000001, { selfId: 5789, name: 'Soulshot: No Grade for Beginners', amount: 50, equipped: false, slot: 0 });
        const stemRow = await Database.setItem(2000001, { selfId: 1864, name: 'Stem', amount: 2, equipped: false, slot: 0 });
        const swordRow = await Database.setItem(2000001, { selfId: 1, name: 'Short Sword', amount: 1, equipped: false, slot: 0 });
        bag.insertItem(Number(regaliaRow.insertId), 6841, { amount: 1 });
        bag.insertItem(Number(shotRow.insertId), 5789, { amount: 50 });
        bag.insertItem(Number(stemRow.insertId), 1864, { amount: 2 });
        bag.insertItem(Number(swordRow.insertId), 1, { amount: 1 });

        await assert.rejects(Inventory.transfer(session, Number(regaliaRow.insertId), 1, 'deposit'), /cannot be transferred/);
        await assert.rejects(Inventory.transfer(session, Number(shotRow.insertId), 10, 'deposit'), /cannot be transferred/);
        await assert.rejects(Database.transferPetInventory(2000001, 100, { direction: 'deposit', itemId: Number(regaliaRow.insertId), amount: 1, stackable: false }), /cannot be given/);
        await assert.rejects(Database.transferPetInventory(2000001, 100, { direction: 'deposit', itemId: Number(shotRow.insertId), amount: 10, stackable: true }), /cannot be given/);

        // Deposit full Stem stack & Short Sword, verify ItemModel rebinding + vitals refresh
        await Inventory.transfer(session, Number(stemRow.insertId), 2, 'deposit');
        assert.strictEqual(bag.fetchItemRaw(Number(stemRow.insertId)), undefined);
        const revAfterDeposit = Number(bag.inventoryRevision || 0);
        const retainedShot = bag.fetchItemRaw(Number(shotRow.insertId));
        retainedShot.setAmount(49);
        assert.strictEqual(bag.inventoryRevision, revAfterDeposit + 1, 'Pet deposit removing a stack must rebind backpack items');
        retainedShot.setAmount(50);
        await Inventory.transfer(session, Number(swordRow.insertId), 1, 'deposit');
        assert(vitalsRefreshed >= 2, 'Pet transfers must refresh owner vitals/weight');

        // Weight limit must block withdrawing heavy sword when exceeding maxLoad
        const petSword = Inventory.items(guardPet).find((entry) => entry.fetchSelfId() === 1);
        assert(petSword, 'Short Sword must be in pet inventory');
        maxLoad = bag.fetchTotalLoad() + 1;
        await assert.rejects(Inventory.transfer(session, petSword.fetchId(), 1, 'withdraw'), /Weight limit/);
        maxLoad = 500000;

        // Slot limit must block withdrawing non-stackable item when player is at 80/80 slots (both service & SQLite)
        const fillers = [];
        const needSlots = 80 - bag.fetchItems().length;
        for (let i = 0; i < needSlots; i += 1) {
            const filler = await Database.setItem(2000001, { selfId: 2, name: 'Long Sword', amount: 1, equipped: false, slot: 0 });
            fillers.push(Number(filler.insertId));
            bag.insertItem(Number(filler.insertId), 2, { amount: 1 });
        }
        assert.strictEqual(bag.fetchItems().length, 80);
        await assert.rejects(Inventory.transfer(session, petSword.fetchId(), 1, 'withdraw'), /Inventory is full/);
        await assert.rejects(Database.transferPetInventory(2000001, 100, { direction: 'withdraw', itemId: petSword.fetchId(), amount: 1, stackable: false }), /Inventory is full/);

        // Legacy 0-amount ghost stack must not bypass slot limit or revive on withdraw
        const petStem = Inventory.items(guardPet).find((entry) => entry.fetchSelfId() === 1864);
        assert(petStem, 'Stem must be in pet inventory');
        const ghostStem = Number(read.prepare("INSERT INTO items(selfId,name,amount,equipped,slot,characterId) VALUES (1864,'Stem',0,0,0,2000001)").run().lastInsertRowid);
        await assert.rejects(Database.transferPetInventory(2000001, 100, { direction: 'withdraw', itemId: petStem.fetchId(), amount: 1 }), /Inventory is full/);
        read.prepare('DELETE FROM items WHERE id=?').run(ghostStem);

        // Expand Inventory skill (1372) raises SQLite & service capacity above 80;
        // also verify direct DB withdraw derives stackable from template when command.stackable is omitted
        read.prepare("INSERT INTO skills(characterId,selfId,level,name,passive) VALUES (2000001,1372,1,'Expand Inventory',1)").run();
        session.actor.skills = { fetch: (skillId) => (skillId === 1372 ? { fetchLevel: () => 1 } : null) };
        const stemDirect = await Database.transferPetInventory(2000001, 100, { direction: 'withdraw', itemId: petStem.fetchId(), amount: 1 });
        assert.strictEqual(stemDirect.playerItem.amount, 1);
        const stemStacked = await Database.transferPetInventory(2000001, 100, { direction: 'withdraw', itemId: petStem.fetchId(), amount: 1 });
        assert.strictEqual(stemStacked.playerItem.id, stemDirect.playerItem.id, 'Template-derived stackable merges into existing player stack even when command.stackable is omitted');
        assert.strictEqual(stemStacked.playerItem.amount, 2);
        bag.insertItem(stemStacked.playerItem.id, 1864, { amount: 2 });
        guardPet.petData.inventory = stemStacked.inventory;
        read.prepare('DELETE FROM skills WHERE characterId=2000001 AND selfId=1372').run();
        delete session.actor.skills;

        // Pre-existing legacy restricted item in petData.inventory must still be withdrawable (no-trap),
        // and a 0-mass withdraw must succeed even when already overweight.
        const adenaRow = await Database.setItem(2000001, { selfId: 57, name: 'Adena', amount: 10, equipped: false, slot: 0 });
        bag.insertItem(Number(adenaRow.insertId), 57, { amount: 10 });
        const removedFillerIds = [fillers.pop(), fillers.pop(), fillers.pop()];
        for (const fid of removedFillerIds) {
            await Database.deleteItem(2000001, fid);
            bag.items = bag.items.filter((entry) => entry.fetchId() !== fid);
        }
        await Inventory.transfer(session, Number(adenaRow.insertId), 10, 'deposit');
        const petAdena = Inventory.items(guardPet).find((entry) => entry.fetchSelfId() === 57);
        assert(petAdena, 'Adena must be in pet inventory');
        maxLoad = Math.max(1, bag.fetchTotalLoad() - 10);
        await Inventory.transfer(session, petAdena.fetchId(), 10, 'withdraw');
        assert.strictEqual(bag.fetchItemFromSelfId(57).fetchAmount(), 10, '0-mass withdraw succeeds even while overweight');
        maxLoad = 500000;

        // Seed a legacy restricted item (Castle Regalia 6841) directly in petData.inventory and verify withdrawal works
        const legacyId = 9991234;
        const legacyState = JSON.parse(read.prepare('SELECT petData FROM items WHERE id=100').get().petData);
        legacyState.inventory.push({ id: legacyId, selfId: 6841, name: "Lord's Crown", enchant: 0, amount: 1, equipped: false });
        read.prepare('UPDATE items SET petData=? WHERE id=100').run(JSON.stringify(legacyState));
        guardPet.petData.inventory = legacyState.inventory;
        await Inventory.transfer(session, legacyId, 1, 'withdraw');
        assert(bag.fetchItems().some((entry) => entry.fetchSelfId() === 6841), 'Legacy restricted item in pet inventory can be withdrawn without being trapped');

        // In-transaction validate must abort if activeEnchantItem or ephemeral mode is set during persist
        await Inventory.transfer(session, stemStacked.playerItem.id, 1, 'deposit');
        const petStemRetry = Inventory.items(guardPet).find((entry) => entry.fetchSelfId() === 1864);
        assert(petStemRetry, 'Stem must be back in pet inventory');
        const origPersist = Runtime.persist;
        Runtime.persist = async (...args) => {
            const res = await origPersist.apply(Runtime, args);
            session.activeEnchantItem = {};
            return res;
        };
        try {
            await assert.rejects(Inventory.transfer(session, petStemRetry.fetchId(), 1, 'withdraw'), /Pet changed/);
        } finally {
            Runtime.persist = origPersist;
            delete session.activeEnchantItem;
        }
        Runtime.persist = async (...args) => {
            const res = await origPersist.apply(Runtime, args);
            session.persistenceMode = 'ephemeral';
            return res;
        };
        try {
            await assert.rejects(Inventory.transfer(session, petStemRetry.fetchId(), 1, 'withdraw'), /Pet changed|ephemeral/);
        } finally {
            Runtime.persist = origPersist;
            delete session.persistenceMode;
        }

        // PetItemList (0xb2) must filter non-representable IDs and clamp oversized amounts via WireD.bounded
        const petListPkt = Response.petItemList([
            { fetchClass1: () => 0, fetchId: () => 0x100000000, fetchSelfId: () => 57, fetchAmount: () => 1, fetchClass2: () => 4, fetchEquipped: () => false, fetchEnchantLevel: () => 0, fetchSlot: () => 0, fetchKind: () => 'Other.Adena' },
            { fetchClass1: () => 0, fetchId: () => 555, fetchSelfId: () => 57, fetchAmount: () => 0x180000000, fetchClass2: () => 4, fetchEquipped: () => false, fetchEnchantLevel: () => 0, fetchSlot: () => 0, fetchKind: () => 'Other.Adena' }
        ]);
        assert.strictEqual(petListPkt[0], 0xb2);
        assert.strictEqual(petListPkt.readUInt16LE(1), 1, 'PetItemList must omit non-representable objectIds');
        assert.strictEqual(petListPkt.readUInt32LE(13), 0xffffffff, 'PetItemList must saturate oversized amounts via WireD.bounded');

        Control.unsummon(session, session.actor, guardPet);
        await guardPet.teardownTail;
        delete session.actor.fetchMaxLoad;
        delete session.actor.statusUpdateVitals;
    }

    assert.strictEqual(read.prepare('PRAGMA quick_check').get().quick_check, 'ok');
    read.close();
    await Database.close();
    fs.rmSync(temp, { recursive: true, force: true });
    console.log('Pet system persistence, inventory, XP and death checks passed');
}
main().catch(async error => { console.error(error); if (World.user?.sessions?.[0]?.actor?.pet) World.user.sessions[0].actor.pet.destructor(World.user.sessions[0]); await Database.close().catch(() => {}); process.exitCode = 1;  }).finally(() => { fs.rmSync(temp, { recursive: true, force: true }); });
