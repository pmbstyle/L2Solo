const assert = require('node:assert/strict');
const { createWorld, enableQuestSpawns, withRandom, Service, Database, DataCache } = require('./helpers/c4QuestHarness');
const { reloadActor } = require('./helpers/fighterProfessionHarness');
const Dialogue = require('./helpers/npcDialogueHarness');
const { contracts } = require('../src/GameServer/Items/RecipeFieldContracts');
const Acquisition = require('../src/GameServer/Items/ItemAcquisitionCatalog');

function verifyOrigins() {
    const [gateway, tower, lair] = contracts;
    assert.deepEqual(contracts.map(row => row.rewardIds.length), [8, 12, 3]);
    for (const contract of contracts) {
        assert(contract.rewardIds.every(id => Acquisition.hasSource(id) && Acquisition.hasNonRaidSource(id)));
    }
    for (const id of [5364, 5368, 5348]) assert(Acquisition.hasSource(id));
    assert(!Acquisition.hasSource(6881), 'a data-only S-grade exchange does not provide a real source');

    const withSpawns = (...ids) => Acquisition.build({
        items: DataCache.items,
        npcs: DataCache.npcs,
        npcSpawns: [{ spawns: ids.map(selfId => ({ selfId, total: 1 })) }],
        recipeContracts: [gateway, tower, lair]
    });
    assert(!withSpawns(672).hasSource(5364), 'a missing quest giver blocks admission');
    assert(withSpawns(gateway.npc, 672).hasSource(5364), 'one eligible spawn can satisfy a kill group');
    assert(!withSpawns(tower.npc, 817, 823).hasSource(5368), 'all required tower groups need a spawn');
    assert(withSpawns(tower.npc, 817, 823, 830).hasSource(5368));
    assert(!withSpawns(lair.npc, 624).hasSource(5348));
}

async function run() {
    const id = 711101;
    const belowLevel = 711102;
    const world = await createWorld([
        { id, level: 65, classId: 2 }, { id: belowLevel, level: 62, classId: 2 }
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
        const [gateway, tower, lair] = contracts;
        session = await player(belowLevel);
        for (const contract of contracts) {
            await visit(contract);
            assert.equal(await action(contract.id, 'start'), false);
        }

        session = await player(id);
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
    } finally {
        await world.close();
    }
    console.log('Recipe field contracts: three routes, recipe origins, persistent draw, inventory limits and replay checks passed');
}

run().catch(error => {
    console.error(error);
    process.exitCode = 1;
});
