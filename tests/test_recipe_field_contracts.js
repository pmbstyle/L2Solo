const assert = require('node:assert/strict');
const { AsyncResource } = require('node:async_hooks');
const { createWorld, enableQuestSpawns, withRandom, Service, Database, DataCache } = require('./helpers/c4QuestHarness');
const { reloadActor } = require('./helpers/fighterProfessionHarness');
const Dialogue = require('./helpers/npcDialogueHarness');
const { contracts } = require('../src/GameServer/Items/RecipeFieldContracts');
const Acquisition = require('../src/GameServer/Items/ItemAcquisitionCatalog');
const RecipeItems = require('../src/GameServer/Items/C4RecipeItems');
const NpcDied = invoke('GameServer/Actor/Generics/NpcDied');
const NpcTalk = invoke('GameServer/World/Generics/NpcTalk');
const QuestAbort = invoke('GameServer/Network/Request/QuestAbort');
const Item = invoke('GameServer/Item/Item');
const PickupItem = invoke('GameServer/World/Generics/PickupItem');
const PurchaseItem = invoke('GameServer/World/Generics/PurchaseItem');

function verifyOrigins() {
    const [gateway, tower, lair, forge, tomb, upper, lower] = contracts;
    assert.deepEqual(contracts.map(row => row.rewardIds.length), [8, 12, 3, 10, 10, 8, 4]);
    for (const contract of contracts) {
        assert(contract.rewardIds.every(id => Acquisition.hasSource(id) && Acquisition.hasNonRaidSource(id)));
    }
    for (const id of [5364, 5368, 5348]) assert(Acquisition.hasSource(id));
    assert.deepEqual(forge.rewardIds, tomb.rewardIds, 'both regions use the same ten weapon scrolls');
    for (const id of [...forge.rewardIds, ...upper.rewardIds, ...lower.rewardIds]) {
        assert(Acquisition.allowsRecipe(RecipeItems.resolve(id)), `recipe ${id} has all its crafting inputs`);
    }

    const withSpawns = (...ids) => Acquisition.build({
        items: DataCache.items,
        npcs: DataCache.npcs,
        npcSpawns: [{ spawns: ids.map(selfId => ({ selfId, total: 1 })) }],
        recipeContracts: contracts
    });
    assert(!withSpawns(672).hasSource(5364), 'a missing quest giver blocks admission');
    assert(withSpawns(gateway.npc, 672).hasSource(5364), 'one eligible spawn can satisfy a kill group');
    assert(!withSpawns(tower.npc, 817, 823).hasSource(5368), 'all required tower groups need a spawn');
    assert(withSpawns(tower.npc, 817, 823, 830).hasSource(5368));
    assert(!withSpawns(lair.npc, 624).hasSource(5348));
    assert(!withSpawns(forge.npc, 1376, tomb.npc, 1406).hasSource(6881), 'two incomplete expeditions cannot supply the scroll');
    assert(withSpawns(forge.npc, 1376, 1379).hasNonRaidSource(6881));
    assert(withSpawns(tomb.npc, 1396, 1406).hasNonRaidSource(6881));
    assert(!withSpawns(lower.npc, 654, 657).hasSource(5422), 'the lower survey needs a reachable upper survey');
    const cave = withSpawns(upper.npc, 647, 649, 654, 657);
    assert(cave.hasNonRaidSource(5346) && cave.hasNonRaidSource(5422));
}

async function verifyPartyCredit(game, owner, companion, forge, tomb) {
    const originalRemoveNpc = game.removeNpc;
    const generics = invoke(path.actor);
    const originalExperienceReward = generics.experienceReward;
    const rewardRecipients = new Set();
    game.removeNpc = () => {};
    generics.experienceReward = session => rewardRecipients.add(session);
    game.user.sessions.push(owner, companion);
    companion.partyCompanion = true;
    companion.followPlayerSession = owner;
    companion.actor.setIsOnline(true);
    owner.actor.setIsOnline(true);

    async function defeat(selfId, killer, locX = 0, questSpawn = undefined) {
        const target = {
            fetchId: () => 820000 + selfId, fetchSelfId: () => selfId,
            fetchAcquiredExp: () => 1000, fetchRewardSp: () => 100,
            fetchLevel: () => 78, fetchLocX: () => locX, fetchLocY: () => 0, fetchLocZ: () => 0, questSpawn
        };
        NpcDied(killer, killer.actor, target);
        await Promise.all([owner.questMutationTail, companion.questMutationTail]);
    }

    const progress = quest => owner.questStates.get(quest.id).get('kills');
    try {
        owner.actor.setLocXYZ({ locX: 3100, locY: 0, locZ: 0 });
        await defeat(1376, companion);
        assert.equal(progress(forge), null, 'leaving party reward range prevents credit');

        owner.actor.setLocXYZ({ locX: 20, locY: 0, locZ: 1164 });
        await defeat(1376, companion);
        assert(rewardRecipients.has(owner), 'ordinary party experience still reaches the player');
        assert.equal(progress(forge), null, 'a kill on another floor does not advance the survey');

        owner.actor.setLocXYZ({ locX: 20, locY: 0, locZ: 96 });
        await defeat(1376, companion, 0, { ownerId: companion.actor.fetchId(), questId: forge.id });
        assert.equal(progress(forge), null, 'a personal quest spawn does not advance other players');

        const packetCount = owner.packets.length;
        await defeat(1652, companion);
        assert.deepEqual(progress(forge), [1], 'a nearby companion kill advances the player');
        assert(!owner.packets.slice(packetCount).some(packet => packet[0] === 0x1b),
            'counter progress does not resend the inventory');
        assert.equal(progress(tomb), null);
        await defeat(1397, owner);
        assert.deepEqual(progress(tomb), [1], 'the killer receives progress once');
    } finally {
        owner.actor.setIsOnline(false);
        companion.actor.setIsOnline(false);
        game.user.sessions = [];
        generics.experienceReward = originalExperienceReward;
        game.removeNpc = originalRemoveNpc;
    }
}

async function claimDuringPickup(session, contract, dropId) {
    const actor = session.actor;
    actor.setIsOnline(true);
    const template = DataCache.items.find(item => item.selfId === dropId);
    const drop = new Item(830000 + dropId, { ...utils.crushOb(template), amount: 1,
        locX: actor.fetchLocX(), locY: actor.fetchLocY(), locZ: actor.fetchLocZ() });
    let picked;
    let pickupAward;
    const ground = { items: { spawns: [drop] }, purchaseItem(...args) {
        pickupAward = PurchaseItem(...args);
        return pickupAward;
    } };
    const pickup = AsyncResource.bind(() => PickupItem.call(ground, session, actor, drop));
    const apply = Database.applyQuestStep;
    Database.applyQuestStep = (...args) => {
        const step = apply(...args);
        // A separate pickup action arrives while the quest write is pending.
        picked = pickup();
        return step;
    };
    try {
        assert(await Service.onEvent(session, { questId: contract.id, name: 'claim' }));
        await pickupAward;
        assert.equal(typeof picked, 'boolean');
        assert.equal(ground.items.spawns.includes(drop), !picked);
        return picked;
    } finally {
        Database.applyQuestStep = apply;
        actor.setIsOnline(false);
    }
}

async function verifyWarehouseQuestAccess(session, world, walderalContact) {
    const miaRow = DataCache.npcRow(7896);
    assert.equal(miaRow?.template?.title, 'Warehouse Keeper', 'fixture: Mia (7896) is a non-quest Warehouse Keeper');
    const mia = {
        fetchSelfId: () => 7896,
        fetchId: () => 407896,
        fetchName: () => miaRow.template.name,
        fetchTitle: () => miaRow.template.title,
        fetchLocX: () => 0,
        fetchLocY: () => 0,
        fetchLocZ: () => 0,
        isDead: () => false
    };
    NpcTalk(session, mia);
    await Dialogue.settle(session);
    const miaHtml = world.page(session);
    assert.match(miaHtml, /warehouse deposit/, 'positive control: non-quest Warehouse Keeper renders Personal Warehouse links');
    assert.doesNotMatch(miaHtml, /7896-quest/, 'positive control: non-quest Warehouse Keeper omits Quest link');

    assert.equal(walderalContact.actor.fetchTitle(), 'Warehouse Keeper', 'fixture: Walderal (7844) is Warehouse Keeper');
    session.actor.setLocXYZ(walderalContact.point);
    NpcTalk(session, walderalContact.actor);
    await Dialogue.settle(session);
    const walderalHtml = world.page(session);
    assert.match(walderalHtml, /warehouse deposit/,
        'Aden Warehouse Keeper Walderal (7844) must preserve Personal Warehouse links for Lv 64+ characters');
    assert.match(walderalHtml, /warehouse withdraw/,
        'Aden Warehouse Keeper Walderal (7844) must preserve Personal Warehouse withdraw link');
    assert.match(walderalHtml, /<br><a action="bypass -h html 7844-quest">/,
        'Aden Warehouse Keeper Walderal (7844) must expose a Quest link separated by a line break for Q1008');
    assert.equal(walderalHtml.includes('</a><a'), false,
        'Warehouse Keeper dialog must not concatenate adjacent anchor tags without a line break');
    await Dialogue.click(session, world, 'html 7844-quest');
    assert.match(world.page(session), /Map the Tower Garrison/,
        'clicking Walderal Quest link must open Q1008 dialogue');
}

async function run() {
    const id = 711101;
    const belowLevel = 711102;
    const endgame = 711103;
    const companionId = 711104;
    const caveExplorer = 711105;
    const world = await createWorld([
        { id, level: 65, classId: 2 }, { id: belowLevel, level: 50, classId: 2 },
        { id: endgame, level: 74, classId: 2 }, { id: companionId, level: 74, classId: 5 },
        { id: caveExplorer, level: 57, classId: 2 }
    ], 'recipe-field-contracts');
    const game = enableQuestSpawns();
    const contacts = new Map(contracts.map(({ npc }) => {
        const { name, title } = DataCache.npcs.find(row => row.selfId === npc).template;
        const point = DataCache.npcSpawns.flatMap(area => area.spawns).find(row => row.selfId === npc).coords[0];
        const actor = {
            fetchSelfId: () => npc, fetchId: () => 400000 + npc, fetchName: () => name, fetchTitle: () => title,
            fetchLocX: () => point.locX, fetchLocY: () => point.locY, fetchLocZ: () => point.locZ,
            isDead: () => false
        };
        return [npc, { actor, point }];
    }));
    game.npc.spawns.push(...[...contacts.values()].map(contact => contact.actor));
    let session;
    const action = (questId, name) => Service.onEvent(session, { questId, name });
    const click = (questId, name) => Dialogue.click(session, world, `quest ${questId} ${name}`);
    const visit = async contract => {
        const { actor, point } = contacts.get(contract.npc);
        session.actor.setLocXYZ(point);
        await Dialogue.talk(session, world, contract.npc, actor);
    };
    const player = async (characterId, restart = false) => {
        const value = await (restart ? world.reopen(characterId) : world.session(characterId));
        await reloadActor({ id: characterId, world, session: value });
        return value;
    };
    const kill = async (selfId, count) => {
        for (let i = 0; i < count; i++) await world.kill(session, selfId);
    };
    const state = contract => world.state(session, contract.id);

    try {
        verifyOrigins();
        const [gateway, tower, lair, forge, tomb, upper, lower] = contracts;
        session = await player(belowLevel);
        for (const contract of contracts) {
            await visit(contract);
            assert.equal(await action(contract.id, 'start'), false);
        }

        session = await player(id);
        await verifyWarehouseQuestAccess(session, world, contacts.get(tower.npc));
        await visit(gateway);
        await click(gateway.id, 'start');
        assert.deepEqual(Service.active(session), []);
        assert.equal(await action(gateway.id, 'reward_0'), false);
        await kill(624, 1);
        assert.equal(state(gateway).get('kills'), null);
        await kill(672, 75);
        session = await player(id, true);
        assert.deepEqual(state(gateway).get('kills'), [75]);
        await kill(673, 76);
        assert.deepEqual(state(gateway).get('kills'), [150]);
        await visit(tower);
        assert.equal(await action(gateway.id, 'reward_0'), false);
        await visit(gateway);
        await withRandom([0.999], () => click(gateway.id, 'reward_0'));
        const pending = state(gateway).getInt('rewardId');
        assert.equal(pending, 5366);
        assert.deepEqual(state(gateway).get('kills'), [150], 'selecting reward must preserve kills array');
        assert.equal(await action(gateway.id, 'reward_0'), false);

        // Change the persisted inventory before its live snapshot sees it.
        // The reward transaction must reject the extra slot and keep the draw.
        await Database.execute([`WITH RECURSIVE fill(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM fill WHERE n < 80)
            INSERT INTO items(selfId, name, amount, characterId) SELECT 1, 'Test filler', 1, ? FROM fill`, [id]]);
        assert(await action(gateway.id, 'claim'));
        assert.match(world.page(session), /Make room/);
        assert.equal(await world.amount(id, pending), 0);
        session = await player(id, true);
        await visit(gateway);
        assert.equal(state(gateway).getInt('rewardId'), pending);
        assert(await action(gateway.id, 'claim'));
        assert.match(world.page(session), /Make room/);
        await Database.execute(['DELETE FROM items WHERE characterId = ? AND selfId = 1', [id]]);
        session = await player(id, true);
        await visit(gateway);
        assert.deepEqual(await Promise.all([action(gateway.id, 'claim'), action(gateway.id, 'claim')]), [true, false]);
        assert.equal(await world.amount(id, pending), 1);
        // Stale rewardId on a non-started ('created') contract must never be claimable.
        state(gateway).variables = { ...state(gateway).variables, rewardId: String(pending) };
        assert.equal(await action(gateway.id, 'claim'), false, 'claim must reject non-started contract even with stale rewardId');
        assert.equal(await world.amount(id, pending), 1, 'rejected non-started claim must not grant extra recipe');
        delete state(gateway).variables.rewardId;
        await click(gateway.id, 'start');
        assert.equal(state(gateway).get('kills'), null);

        for (const [contract, selected] of [[tower, 2], [lair, 0]]) {
            await visit(contract);
            await click(contract.id, 'start');
            const last = contract.hunts.at(-1);
            await kill(last.targets[0], last.count);
            assert.equal(await action(contract.id, `reward_${selected}`), false, 'a single hunt cannot finish a multi-group contract');
            for (const hunt of contract.hunts.slice(0, -1)) await kill(hunt.targets[0], hunt.count);
            await visit(contract);
            if (contract === tower) assert.match(world.page(session), /Select Dark Crystal.*Select Tallum.*Select Nightmare.*Select Majestic/);
            await withRandom([0], () => click(contract.id, `reward_${selected}`));
            const recipe = contract.pools[selected].recipes[0];
            assert.equal(state(contract).getInt('rewardId'), recipe);
            await click(contract.id, 'claim');
            assert.equal(await world.amount(id, recipe), 1);
            assert.equal(state(contract).state, 'created');
        }

        for (const contract of [forge, tomb]) {
            await visit(contract);
            assert.equal(await action(contract.id, 'start'), false);
        }
        session = await player(endgame);
        const companion = await player(companionId);
        for (const contract of [forge, tomb]) {
            await visit(contract);
            await click(contract.id, 'start');
            assert.match(world.page(session), /party rewards/);
        }
        await verifyPartyCredit(game, session, companion, forge, tomb);
        session = await player(endgame, true);
        assert.deepEqual(state(forge).get('kills'), [1]);
        assert.deepEqual(state(tomb).get('kills'), [1]);

        for (const [contract, random] of [[forge, 0], [tomb, 0.999]]) {
            const [first, second] = contract.hunts;
            await kill(first.targets[0], first.count - 1);
            await visit(contract);
            assert.equal(await action(contract.id, 'reward_0'), false);
            await kill(second.targets[0], second.count);
            await visit(contract);
            await withRandom([random], () => click(contract.id, 'reward_0'));
            const expected = contract.rewardIds[Math.floor(random * contract.rewardIds.length)];
            await click(contract.id, 'claim');
            assert.equal(await world.amount(endgame, expected), 1);
            assert.equal(state(contract).state, 'created');
        }

        session = await player(caveExplorer);
        assert.equal(upper.npc, lower.npc);
        const surveyor = DataCache.npcs.find(row => row.selfId === upper.npc);
        assert.equal(surveyor.template.name, 'Mara');
        assert.equal(surveyor.template.displayId, DataCache.npcRow(8833).template.displayId,
            'Mara uses the same client model as an Adventure Guild Member');
        await visit(upper);
        assert.equal(await action(lower.id, 'start'), false, 'level alone cannot open the lower vaults');
        await click(upper.id, 'start');
        await kill(654, 1);
        assert.equal(state(upper).get('kills'), null, 'lower creatures do not advance the upper survey');
        for (const hunt of upper.hunts) await kill(hunt.targets[0], hunt.count);
        await visit(upper);
        assert.match(world.page(session), /Select Tallum Robe Pieces.*Select Light Body Armor.*Select Heavy Body Armor.*Select Leg Armor/);
        await withRandom([0.999], () => click(upper.id, 'reward_0'));
        assert.equal(await action(lower.id, 'start'), false, 'a reserved reward is not a handed-in survey');
        await Service.giveItem(session, 5354, 1);
        assert(await claimDuringPickup(session, upper, 5354));
        assert.equal(await world.amount(caveExplorer, 5354), 3, 'both awards must increase the same stack');
        assert.equal(session.actor.backpack.fetchItemFromSelfId(5354).fetchAmount(), 3);
        await click(lower.id, 'show_quest');
        assert.match(world.page(session), /Survey the Lower Vaults/);

        await visit(upper);
        await click(upper.id, 'start');
        const abortPacket = Buffer.alloc(5);
        abortPacket[0] = 0x64;
        abortPacket.writeInt32LE(upper.id, 1);
        await QuestAbort(session, abortPacket);
        session = await player(caveExplorer, true);
        assert.equal(state(upper).get('completedOnce'), '1', 'abandoning a repeat leaves the unlock receipt intact');
        await visit(lower);
        await click(lower.id, 'start');
        for (const hunt of lower.hunts) await kill(hunt.targets[0], hunt.count);
        await visit(lower);
        assert.match(world.page(session), /Select Light Body Armor.*Select Heavy Body Armor/);
        await withRandom([0], () => click(lower.id, 'reward_1'));
        await Database.execute([`WITH RECURSIVE fill(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM fill WHERE n < 78)
            INSERT INTO items(selfId, name, amount, characterId) SELECT 955, 'Test filler', 1, ? FROM fill`, [caveExplorer]]);
        session = await player(caveExplorer, true);
        await visit(lower);
        assert.equal((await Database.fetchItems(caveExplorer)).length, 79);
        const beforeClaim = session.packets.length;
        assert.equal(await claimDuringPickup(session, lower, 1865), false, 'the reward takes the last free slot');
        assert.equal(await world.amount(caveExplorer, 5422), 1);
        assert.equal((await Database.fetchItems(caveExplorer)).length, 80);
        assert.equal(session.packets.slice(beforeClaim).filter(packet => packet[0] === 0x1b).length, 1,
            'the reward updates the inventory');
        await click(lower.id, 'start');
        assert.equal(state(lower).get('kills'), null);
    } finally {
        await world.close();
    }
    console.log('Recipe field contracts: A/S routes, party credit, origins, persistent draws and reward guards passed');
}

run().catch(error => {
    console.error(error);
    process.exitCode = 1;
});
