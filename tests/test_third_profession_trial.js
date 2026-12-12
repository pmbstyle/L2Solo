const assert = require('node:assert/strict');
const { createWorld, enableQuestSpawns, Database, DataCache, Service } = require('./helpers/c4QuestHarness');
const Dialogue = require('./helpers/npcDialogueHarness');
const { reloadActor } = require('./helpers/fighterProfessionHarness');
const Trial = require('../src/GameServer/Quest/ThirdProfessionTrial');
const ClassTransfer = require('../src/GameServer/ClassTransfer');
const ClassProgression = require('../src/GameServer/ClassProgression');
const TemplePriests = require('../src/GameServer/World/C4TemplePriests');
const NpcTalk = invoke('GameServer/World/Generics/NpcTalk');

const priest = 7070;
const otherPriest = 7191;
const distantPriest = 7067;
const foreignNpc = 7623;

function npc(selfId, locX = 0) {
    const { name, title } = DataCache.npcs.find(row => row.selfId === selfId).template;
    return {
        fetchId: () => 400000 + selfId, fetchSelfId: () => selfId,
        fetchName: () => name, fetchTitle: () => title,
        fetchLocX: () => locX, fetchLocY: () => 0, fetchLocZ: () => 0,
        isDead: () => false
    };
}

function verifyAssignments() {
    const spawns = new Set(DataCache.npcSpawns.flatMap(area => area.spawns.map(npc => npc.selfId)));
    const routes = Object.entries(ClassProgression.thirdClasses).map(([id, row]) => {
        const route = Trial.forClass(row.parentClassId);
        assert.equal(route?.classId, Number(id), row.name);
        return route;
    });
    const assignments = new Set(routes.map(route => route.assignment));
    assert.equal(assignments.size, 5);
    for (const assignment of assignments) {
        for (const stage of assignment.stages) {
            for (const id of stage.targets) {
                assert(spawns.has(id), `${assignment.name}: target ${id} must spawn`);
                assert(DataCache.npcs.some(row => row.selfId === id && row.template.kind === 'Monster'));
            }
        }
    }
    assert(TemplePriests.ids.every(id => spawns.has(id)));
    return routes;
}

async function openClassMenu(world, session) {
    NpcTalk(session, npc(priest));
    await Dialogue.settle(session);
    await Dialogue.click(session, world, 'change-class menu human');
    assert.match(world.page(session), /change-class 88 Duelist/);
}

async function openTrial(world, session) {
    await openClassMenu(world, session);
    await Dialogue.click(session, world, `quest ${Trial.id} offer`);
}

async function run() {
    const world = await createWorld([
        { id: 710101, classId: 2, level: 76 }, { id: 710102, classId: 2, level: 75 },
        { id: 710103, classId: 1, level: 76 }, { id: 710104, classId: 2, level: 76, race: 0 },
        ...Object.values(ClassProgression.thirdClasses).map(({ parentClassId }, index) =>
            ({ id: 710200 + index, classId: parentClassId, level: 76 }))
    ], 'third-profession-trial');
    const game = enableQuestSpawns();
    game.npc.spawns.push(npc(priest), npc(otherPriest), npc(distantPriest, 300), npc(foreignNpc));
    const click = (session, event, selfId = priest) => {
        session.activeNpcTalk = { selfId, objectId: 400000 + selfId };
        return Service.onEvent(session, { questId: Trial.id, name: event });
    };
    const player = async (id, reopen = false) => {
        const session = await (reopen ? world.reopen(id) : world.session(id));
        await reloadActor({ id, world, session });
        return session;
    };
    const progress = session => world.state(session, Trial.id);
    const fill = async (session, stage) => {
        for (let i = 0; i < stage.count; i++) await world.kill(session, stage.targets[i % stage.targets.length]);
    };

    try {
        const routes = verifyAssignments();
        const low = await player(710102);
        await openTrial(world, low);
        assert.match(world.page(low), /Return at level 76/);
        assert.equal(await click(low, 'start'), false);
        const firstClass = await player(710103);
        assert.equal(await click(firstClass, 'start'), false);

        let session = await player(710101);
        assert.equal(await click(session, 'start', foreignNpc), false);
        assert.equal(await click(session, 'start', distantPriest), false);
        await openTrial(world, session);
        assert.match(world.page(session), /Hold the Road/);
        await Dialogue.click(session, world, `quest ${Trial.id} start`);
        assert.deepEqual(Service.active(session), [], 'the custom trial has no stock client text');
        assert.equal(await click(session, 'finish'), false);
        const [first, second] = Trial.forClass(2).assignment.stages;
        await world.kill(session, second.targets[0]);
        assert.equal(progress(session).getInt('kills'), 0);
        await fill(session, first);
        await world.kill(session, first.targets[0]);
        assert.equal(progress(session).getInt('kills'), first.count);
        session = await player(710101, true);
        assert.equal(progress(session).getInt('kills'), first.count);
        assert(await click(session, 'report', otherPriest));
        assert.equal(progress(session).getInt('cond'), 2);
        assert.equal(progress(session).getInt('kills'), 0);
        await fill(session, second);
        assert.equal(await click(session, 'finish', distantPriest), false);

        // The class and the completed quest must commit together.
        await Database.execute([`CREATE TRIGGER reject_trial_hand_in BEFORE UPDATE OF state ON character_quests
            WHEN NEW.questId = ${Trial.id} AND NEW.state = 'completed'
            BEGIN SELECT RAISE(ABORT, 'test field trial failure'); END`]);
        const before = await world.questRow(710101, Trial.id);
        await assert.rejects(click(session, 'finish'), /test field trial failure/);
        assert.equal((await world.character(710101)).classId, 2);
        assert.deepEqual(await world.questRow(710101, Trial.id), before);
        await Database.execute(['DROP TRIGGER reject_trial_hand_in']);

        const originalRefresh = ClassTransfer.refresh;
        ClassTransfer.refresh = async () => { throw new Error('test skill refresh failure'); };
        try {
            assert.deepEqual(await Promise.all([click(session, 'finish'), click(session, 'finish')]), [true, false]);
        } finally {
            ClassTransfer.refresh = originalRefresh;
        }
        assert.equal(session.actor.fetchClassId(), 88);
        assert.match(world.page(session), /Your promotion is saved/);
        await Dialogue.click(session, world, `quest ${Trial.id} refresh`);
        assert(session.actor.skillset.fetchSkills().some(skill => skill.fetchSelfId() === 329));
        assert.equal((await world.character(710101)).classId, 88);
        assert.equal((await world.questRow(710101, Trial.id)).state, 'completed');
        session = await player(710101, true);
        assert.equal(session.actor.fetchClassId(), 88);
        assert(progress(session).isCompleted());
        assert.equal(await click(session, 'start'), false);

        const direct = await player(710104);
        await openTrial(world, direct);
        await Dialogue.click(direct, world, `quest ${Trial.id} start`);
        await openClassMenu(world, direct);
        await Dialogue.click(direct, world, 'change-class 88 Duelist');
        assert.equal(direct.actor.fetchClassId(), 88);
        assert.equal(await click(direct, 'report'), false);
        assert.equal(await click(direct, 'finish'), false);
        assert(await click(direct, 'abandon'));
        assert.equal(progress(direct).state, 'created');

        for (const [index, route] of routes.entries()) {
            const id = 710200 + index;
            const candidate = await player(id);
            assert(await click(candidate, 'start'));
            assert.match(world.page(candidate), new RegExp(route.assignment.name));
            const [initial, final] = route.assignment.stages;
            await fill(candidate, initial);
            assert(await click(candidate, 'report'));
            await fill(candidate, final);
            assert(await click(candidate, 'finish'));
            assert.equal((await world.character(id)).classId, route.classId);
        }
    } finally {
        await world.close();
    }
    console.log('Third profession field trial checks passed');
}

run().catch(error => {
    console.error(error);
    process.exitCode = 1;
});
