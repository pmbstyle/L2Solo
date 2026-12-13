const assert = require('assert');
const fs = require('fs');
const path = require('path');
require('../src/Global');
options.default.SevenSigns = { enabled: false };
const Database = invoke('Database');
const Data = invoke('GameServer/DataCache');
const World = invoke('GameServer/World/World');
const Backpack = invoke('GameServer/Actor/Backpack');
const Service = invoke('GameServer/Items/MammonUnsealService');
const Catalog = invoke('GameServer/Items/C4Unseal');
const Mammon = invoke('GameServer/World/GiranMammon');
const Bot = invoke('GameServer/Bot/AI/BotMammonUnseal');
const Life = invoke('GameServer/Bot/Population/BotLifeState');
Data.init();
const folder = fs.mkdtempSync(path.join(process.cwd(),'tmp','test-mammon-'));
options.default.Database.path = path.relative(process.cwd(),path.join(folder,'test.sqlite'));
World.npc = {spawns:[{fetchId:()=>123,fetchSelfId:()=>8126,fetchName:()=> 'Blacksmith of Mammon',
    fetchLocX:()=>Mammon.loc.locX,fetchLocY:()=>Mammon.loc.locY,fetchLocZ:()=>Mammon.loc.locZ}]};
World.user = {sessions:[]};
invoke('GameServer/Actor/Generics').calculateStats = () => {};
invoke('GameServer/Skills/ToggleSkills').syncEquipment = () => {};
invoke('GameServer/Network/Response').charInfo = () => Buffer.alloc(0);
invoke('GameServer/Inventory/ShotStock').purchaseActorRestock = async () => ({});
invoke('GameServer/Inventory/ShotStock').enableAutoShot = () => {};
invoke('GameServer/Bot/AI/BotEventJournal').record = async () => {};
async function run() {
    for (const r of Catalog.recipes) {
        const source = Data.items.find(i=>i.selfId===r.sourceId);
        const target = Data.items.find(i=>i.selfId===r.productId);
        assert(source && target,`missing template ${r.sourceId} -> ${r.productId}`);
        assert(/^Sealed /i.test(source.template.name) || source.etc.rank === 'b');
        assert(!/^Sealed /i.test(target.template.name));
    }
    assert.strictEqual(Data.npcs.filter(i=>i.selfId===8126).length,1);
    assert.strictEqual(Catalog.recipes.length,92);
    assert.strictEqual(Data.items.find(i=>i.selfId===6373).template.kind,'Armor.Chain');
    assert.strictEqual(Data.items.find(i=>i.selfId===6379).template.kind,'Armor.Leather');
    assert.strictEqual(Data.items.find(i=>i.selfId===6383).template.kind,'Armor.Fabric');
    assert.strictEqual(Data.items.find(i=>i.selfId===6377).stats.pDef,290);
    assert.strictEqual(Data.items.find(i=>i.selfId===6383).stats.maxMp,866);
    Database.init();
    await Database.createAccount('bot_mammon','secret');
    await Database.createCharacter('bot_mammon',{name:'MammonTest',race:0,classId:2,maxHp:100,maxMp:100,
        sex:0,face:0,hair:0,hairColor:0,...Mammon.loc});
    const id = Number((await Database.fetchCharacterName('MammonTest'))[0].id);
    await Database.setItem(id,{selfId:5290,name:'Sealed Dark Crystal Gloves',amount:1,enchant:7,slot:9});
    await Database.setItem(id,{selfId:57,name:'Adena',amount:123,slot:0});
    const rows = await Database.fetchItems(id);
    const backpack = new Backpack({id,items:rows,paperdoll:Object.fromEntries(Array.from({length:16},(_,i)=>[i,{}]))});
    const actor = {backpack,fetchId:()=>id,fetchName:()=> 'MammonTest',fetchLevel:()=>76,fetchClassId:()=>2,
        fetchLocX:()=>Mammon.loc.locX,fetchLocY:()=>Mammon.loc.locY,fetchLocZ:()=>Mammon.loc.locZ,
        isDead:()=>false,state:{fetchCombats:()=>false,fetchHits:()=>false,fetchCasts:()=>false,fetchTowards:()=>false}};
    const session = {actor,accountId:'bot_mammon',plan:'shopping',activeNpcTalk:{selfId:8126,objectId:123},
        dataSendToMe(){},dataSendToOthers(){}};
    const source = backpack.fetchItemFromSelfId(5290);
    options.default.SevenSigns = { enabled: true, freeMammon: true };
    await assert.rejects(Service.exchange(session, source.fetchId(), 5765), /Seal access denied/);
    assert.equal(Bot.plan(session, actor, { name: 'Giran' }, { stats: { classId: 2 } }), null);
    assert.equal(Bot.candidate({ inventory: { 5290: { selfId: 5290, amount: 1 } }, stats: { classId: 2 } }), null);
    options.default.SevenSigns = { enabled: false };
    invoke('GameServer/World/Generics/NpcTalk')(session,World.npc.spawns[0]);
    // Talking to Blacksmith of Mammon while unavailable (combat/private store/trade/ephemeral)
    // must send ActionFailed instead of throwing an uncaught exception out of arrival timers.
    const mammonPackets = [];
    const origSend = session.dataSendToMe;
    session.dataSendToMe = (pkt) => { mammonPackets.push(pkt); };
    actor.fetchPrivateStoreType = () => 1;
    await invoke('GameServer/World/Generics/NpcTalk')(session,World.npc.spawns[0]);
    assert.strictEqual(mammonPackets.length, 1);
    assert.strictEqual(mammonPackets[0][0], 0x25, 'unavailable Mammon talk must reply with ActionFailed');
    actor.fetchPrivateStoreType = () => 0;
    session.dataSendToMe = origSend;
    actor.fetchLocX=()=>Mammon.loc.locX+1000;
    await assert.rejects(Service.exchange(session,source.fetchId(),5765),/mammon_unavailable/);
    actor.fetchLocX=()=>Mammon.loc.locX;
    await assert.rejects(Service.exchange(session,source.fetchId(),57),/invalid_unseal/);
    await assert.rejects(Database.unsealInventoryItem(id+1,source.fetchId(),5765),/source_changed/);
    const attempts = await Promise.allSettled([Service.exchange(session,source.fetchId(),5765),Service.exchange(session,source.fetchId(),5765)]);
    assert.strictEqual(attempts.filter(r=>r.status==='fulfilled').length,1);
    assert.strictEqual(source.fetchSelfId(),5765);
    assert.strictEqual(source.fetchEnchantLevel(),7);
    await assert.rejects(Service.exchange(session,source.fetchId(),5765),/invalid_unseal/);
    assert.strictEqual(backpack.fetchItemFromSelfId(57).fetchAmount(),123);
    for (const [classId,product] of [[2,5765],[12,5767],[9,5766],[22,5766]]) {
        assert.strictEqual(Bot.recipeFor(5290,{stats:{classId}}).productId,product);
    }
    await Database.setItem(id,{selfId:5291,name:'Sealed Dark Crystal Boots',amount:1,slot:12});
    const bootsRow = (await Database.fetchItems(id)).find(i=>i.selfId===5291);
    backpack.insertItem(bootsRow.id,bootsRow.selfId,bootsRow);
    session.coldLifeState = {characterId:id,phase:'cold',activity:'hunting',level:76,loc:{...Mammon.loc},
        currentRegion:'Giran',stats:{classId:2},inventory:Life.inventorySummaryFromItems(backpack.fetchItems())};
    assert.strictEqual(Bot.plan(session,actor,{name:'Aden'},session.coldLifeState),null);
    const errand = invoke('GameServer/Bot/AI/CompanionEquipmentShopping').planErrand(session,actor,{name:'Giran'});
    assert.strictEqual(errand.kind,'mammon_unseal');
    session.companionShopping = errand;
    const boots = backpack.fetchItemRaw(bootsRow.id);
    const originalUnseal = Database.unsealInventoryItem;
    Database.unsealInventoryItem = (...args) => {
        session.plan = 'following';
        return originalUnseal.apply(Database,args);
    };
    await assert.rejects(Bot.execute(session,actor,errand),/unseal_errand_interrupted/);
    Database.unsealInventoryItem = originalUnseal;
    session.plan = 'shopping';
    assert.strictEqual((await Database.fetchItems(id)).find(i=>i.id===bootsRow.id).selfId,5291);
    boots.setEquipped(true);backpack.equipPaperdoll(12,boots.fetchId(),boots.fetchSelfId());
    await Database.updateItemEquipState(id,boots.fetchId(),true,12);
    await Bot.execute(session,actor,errand);
    assert.strictEqual(boots.fetchSelfId(),5777);
    assert(boots.fetchEquipped(),'bot equips unsealed boots through the native equipment path');
    await Database.setItem(id,{selfId:6674,name:'Sealed Imperial Crusader Breastplate',amount:1,slot:15});
    // A field of Giran's region: the trip reads a Scroll of Escape and pays no
    // gatekeeper (N2); the character's 123 Adena stay untouched.
    const cold = {...session.coldLifeState,inventory:{6674:{selfId:6674,amount:1},736:{selfId:736,amount:1}},
        loc:{locX:90000,locY:148000,locZ:-3400}};
    const trip = Bot.beginTravel(cold,1000);
    assert(trip);
    const arrivalAt = trip.stats.travel.arrivalAt;
    // Karma keeps the bot from the Giran trip: any karma above 0 blocks it;
    // none, zero or negative karma does not.
    for (const [karma, blocked] of [[undefined, false], [null, false], [0, false], [-5, false], ['0', false], [NaN, false], [1, true], ['7', true], [45, true]]) {
        assert.strictEqual(!!Bot.beginTravel({...cold,stats:{...cold.stats,karma}},1000), !blocked, `Mammon trip with karma ${karma}`);
    }
    // The trip is a side errand of a taken build (F6): a woken build's step is main's, a
    // held one's hunt goes on; a visit under way stays main's.
    assert.strictEqual(invoke('GameServer/Bot/Population/ColdSimulationKernel').lifecycleKind(cold), 'command');
    assert.strictEqual(invoke('GameServer/Bot/Population/ColdSimulationKernel').lifecycleKind({...cold,stats:{...cold.stats,woken:0,wishSections:{}}}),
        'resolver', 'a held build waits for its next situation');
    assert.strictEqual(invoke('GameServer/Bot/Population/ColdSimulationOwner').eligibility({...cold,stats:{...cold.stats,mammonReturn:{}}}).ok, false);
    // The plain answer is kept per bag object: a new bag is read again, so a
    // sealed item added or removed shows on the next read.
    const Kernel = invoke('GameServer/Bot/Population/ColdSimulationKernel');
    const plain = {736:{selfId:736,amount:1}};
    assert.strictEqual(Catalog.sealedHeld(plain), null);
    assert.strictEqual(Catalog.sealedHeld(plain), null);
    assert.strictEqual(Catalog.sealedHeld({...plain,6674:{selfId:6674,amount:1}})?.selfId, 6674);
    assert.strictEqual(Catalog.sealedHeld({...plain,6674:{selfId:6674,amount:0}}), null);
    assert.strictEqual(Kernel.lifecycleKind({...cold,inventory:plain}), 'resolver', 'the sealed item is gone');
    assert.strictEqual(Kernel.lifecycleKind({...cold,inventory:{...plain,6674:{selfId:6674,amount:1}}}), 'command', 'and back');
    assert.strictEqual(Bot.beginTravel({...cold,party:{partyId:'test'}},1000),null);
    assert.strictEqual(Bot.beginTravel({...cold,activity:'shopping'},1000),null,'a shopping bot finishes its market steps first');
    for (const flag of ['supplyErrand','partyMarketReturn','pvpEncounter']) {
        assert.strictEqual(Bot.beginTravel({...cold,stats:{...cold.stats,[flag]:{}}},1000),null,`${flag} keeps the bot from the Mammon trip`);
    }
    const travelResolver = invoke('GameServer/Bot/Population/BackgroundResolver');
    const early = travelResolver.resolveSolo({state:trip,timestamp:2000,elapsedMs:1000});
    assert.strictEqual(early.patch.activity,'traveling');
    const arrival = travelResolver.resolveSolo({state:trip,timestamp:arrivalAt,elapsedMs:arrivalAt-1000});
    assert.strictEqual(arrival.patch.activity,'crafting');
    const arrived = {...trip,...arrival.patch};
    const returning = await Bot.finish(arrived,arrivalAt+1000);
    assert.strictEqual(returning.stats.travel.reason,'mammon_unseal_return');
    assert.deepStrictEqual(returning.stats.travel.to,cold.loc);
    assert((await Database.fetchItems(id)).some(i=>i.selfId===6373));
    await Database.close();Database.init();
    const persisted = (await Database.fetchItems(id)).find(i=>i.id===source.fetchId());
    assert.strictEqual(persisted.selfId,5765);
    assert.strictEqual(persisted.enchant,7);
    assert.strictEqual((await Database.fetchItems(id)).find(i=>i.selfId===57).amount,123);

    // Player MammonUnseal bypass guards: activeEnchantItem, offline, dead NPC,
    // leaving session, pet-locked item, and weight limit (Avadon Boots 1170 -> 1180).
    const MammonBypass = invoke('GameServer/World/Generics/NpcBypasses/MammonUnseal');
    await Database.setItem(id, { selfId: 600, name: 'Avadon Boots', amount: 1, enchant: 4, slot: 12 });
    const avadonRow = (await Database.fetchItems(id)).find(i => i.selfId === 600);
    backpack.insertItem(avadonRow.id, avadonRow.selfId, avadonRow);
    const avadon = backpack.fetchItemRaw(avadonRow.id);
    const bypassPackets = [];
    session.dataSendToMe = packet => bypassPackets.push(packet);
    let unsealVitals = 0;
    actor.statusUpdateVitals = target => { if (target === actor) unsealVitals++; };
    actor.fetchIsOnline = () => true;
    World.npc.spawns[0].isDead = () => false;

    const currentBagMass = backpack.fetchItems().reduce((sum, entry) => sum + Number(entry.fetchMass?.() || 0) * Number(entry.fetchAmount?.() || 0), 0);
    const blockedCases = [
        [() => { session.activeEnchantItem = {}; }, () => { delete session.activeEnchantItem; }],
        [() => { actor.fetchIsOnline = () => false; }, () => { actor.fetchIsOnline = () => true; }],
        [() => { World.npc.spawns[0].isDead = () => true; }, () => { World.npc.spawns[0].isDead = () => false; }],
        [() => { avadon.fetchPetLocked = () => true; }, () => { delete avadon.fetchPetLocked; }],
        [() => { actor.fetchMaxLoad = () => currentBagMass + 5; }, () => { actor.fetchMaxLoad = () => currentBagMass + 5000; }]
    ];
    for (const [block, unblock] of blockedCases) {
        block();
        await MammonBypass(session, ['mammon-unseal', 'exchange', String(avadon.fetchId()), '5730']);
        unblock();
        assert.strictEqual(avadon.fetchSelfId(), 600);
        assert.strictEqual((await Database.fetchItems(id)).find(i => i.id === avadon.fetchId()).selfId, 600);
        assert.strictEqual(unsealVitals, 0);
    }

    session.characterLeaving = true;
    bypassPackets.length = 0;
    await MammonBypass(session, ['mammon-unseal', 'exchange', String(avadon.fetchId()), '5730']);
    assert.strictEqual(bypassPackets.length, 0, 'leaving session receives no mammon-unseal packets');
    assert.strictEqual(avadon.fetchSelfId(), 600);
    delete session.characterLeaving;

    const revBefore = Number(backpack.inventoryRevision || 0);
    await MammonBypass(session, ['mammon-unseal', 'exchange', String(avadon.fetchId()), '5730']);
    assert.strictEqual(avadon.fetchSelfId(), 5730);
    assert.strictEqual(avadon.fetchEnchantLevel(), 4);
    assert.strictEqual((await Database.fetchItems(id)).find(i => i.id === avadon.fetchId()).selfId, 5730);
    assert.strictEqual(unsealVitals, 1, 'mammon unseal refreshes actor vitals/load');
    assert.strictEqual(Number(backpack.inventoryRevision || 0), revBefore + 1);
    const revBound = Number(backpack.inventoryRevision || 0);
    avadon.setEnchantLevel(5);
    assert.strictEqual(Number(backpack.inventoryRevision || 0), revBound + 1, 'bound unsealed item updates backpack revision');
    avadon.setEnchantLevel(4);

    console.log('Mammon: 92 C4 recipes, ownership/range/replay protection, hot errand, cold travel, free exchange and enchanted SQLite reopen passed');
}
run().catch(e=>{console.error(e);process.exitCode=1;}).finally(()=>Database.close());
