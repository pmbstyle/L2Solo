const assert = require('node:assert/strict');
const { createWorld, enableQuestSpawns, Service, Database, DataCache } = require('./helpers/c4QuestHarness');
const Dialogue = require('./helpers/npcDialogueHarness');
const { reloadActor } = require('./helpers/fighterProfessionHarness');
const experience = require('../data/Templates/Experience/experience.json');

const MATHIAS = 8340;
const SIRIUS = 8346;
const TELSON = 8592;
const ILYANA = 8320;
const CHARACTER = 711001;
const BELOW_LEVEL = 711002;

function spawnForTalk(selfId) {
    const { name, title } = DataCache.npcs.find(npc => npc.selfId === selfId).template;
    const coords = DataCache.npcSpawns.flatMap(area => area.spawns).find(npc => npc.selfId === selfId).coords[0];
    return {
        fetchId: () => 400000 + selfId, fetchSelfId: () => selfId,
        fetchName: () => name, fetchTitle: () => title,
        fetchLocX: () => coords.locX, fetchLocY: () => coords.locY, fetchLocZ: () => coords.locZ,
        isDead: () => false
    };
}

async function run() {
    const world = await createWorld([
        { id: CHARACTER, classId: 2, level: 65, exp: experience[64] },
        { id: BELOW_LEVEL, classId: 2, level: 64, exp: experience[63] }
    ], 'forest-watch');
    const game = enableQuestSpawns();
    const contacts = new Map([MATHIAS, SIRIUS, TELSON, ILYANA].map(id => [id, spawnForTalk(id)]));
    game.npc.spawns.push(...contacts.values());
    const player = async (id, reopen = false) => {
        const session = await (reopen ? world.reopen(id) : world.session(id));
        await reloadActor({ world, session, id });
        return session;
    };
    let session;
    const state = id => world.state(session, id);
    const visit = async selfId => {
        const npc = contacts.get(selfId);
        session.actor.setLocXYZ({ locX: npc.fetchLocX(), locY: npc.fetchLocY(), locZ: npc.fetchLocZ() });
        await Dialogue.talk(session, world, selfId, npc);
    };
    const click = (id, event) => Dialogue.click(session, world, `quest ${id} ${event}`);
    const action = (questId, name) => Service.onEvent(session, { questId, name });
    async function kill(target, count) {
        for (let i = 0; i < count; i++) await world.kill(session, target);
    }

    try {
        session = await player(BELOW_LEVEL);
        await visit(MATHIAS);
        assert.equal(await action(1002, 'start'), false);
        assert.equal(await world.questRow(BELOW_LEVEL, 1002), null);

        session = await player(CHARACTER);
        await visit(SIRIUS);
        assert.equal(await action(1003, 'start'), false);
        assert.equal(await action(1006, 'start'), false);
        await visit(TELSON);
        assert.equal(await action(1005, 'start'), false);
        await visit(MATHIAS);
        assert.equal(await action(1004, 'start'), false);
        await click(1002, 'start');
        assert.deepEqual(Service.active(session), []);
        assert.equal(await action(1002, 'advance'), false, 'only Ilyana has the first report');
        await visit(ILYANA);
        await Dialogue.click(session, world, 'gatekeeper-teleport');
        assert.match(world.page(session), /Entrance to the Forest of the Dead/);
        await visit(ILYANA);
        await Dialogue.click(session, world, 'gatekeeper-quest');
        await click(1002, 'advance');
        assert.match(world.page(session), /Tell Guard Sirius/);
        await visit(SIRIUS);
        await click(1002, 'advance');
        await click(1003, 'show_quest');
        await click(1003, 'start');

        await kill(1574, 1);
        await kill(1557, 2);
        await visit(SIRIUS);
        await click(1003, 'confirm_abandon');
        await click(1003, 'abandon');
        assert.equal(state(1003).state, 'created');
        assert(state(1002).isCompleted());
        await visit(SIRIUS);
        await click(1003, 'start');
        await kill(1551, 3);
        session = await player(CHARACTER, true);
        assert.deepEqual(state(1003).get('kills'), [3]);
        await visit(MATHIAS);
        assert.match(world.page(session), /3\/6/);
        assert.equal(await action(1003, 'advance'), false);
        await kill(1561, 5);
        assert.deepEqual(state(1003).get('kills'), [6]);
        await visit(MATHIAS);
        await click(1003, 'advance');
        await click(1004, 'show_quest');
        await click(1004, 'start');

        await Service.giveItem(session, 1869, 5);
        await Service.giveItem(session, 1870, 12);
        await visit(TELSON);
        assert.match(world.page(session), /Iron Ore: 5\/6/);
        assert.equal(await action(1004, 'advance'), false);
        await Service.giveItem(session, 1869, 2);
        await Database.execute([`CREATE TRIGGER fail_forest_watch_hand_in BEFORE UPDATE OF state ON character_quests
            WHEN NEW.questId = 1004 AND NEW.state = 'completed'
            BEGIN SELECT RAISE(ABORT, 'test lantern hand-in failure'); END`]);
        await assert.rejects(action(1004, 'advance'), /test lantern hand-in failure/);
        assert.equal(await world.amount(CHARACTER, 1869), 7);
        assert.equal(await world.amount(CHARACTER, 1870), 12);
        assert.equal(await world.amount(CHARACTER, 57), 34000);
        assert(state(1004).isStarted());
        await Database.execute(['DROP TRIGGER fail_forest_watch_hand_in']);
        assert.deepEqual(await Promise.all([action(1004, 'advance'), action(1004, 'advance')]), [true, false]);
        assert.equal(await world.amount(CHARACTER, 1869), 1);
        assert.equal(await world.amount(CHARACTER, 1870), 0);
        await click(1005, 'show_quest');
        await click(1005, 'start');

        await kill(1563, 3);
        assert.equal(state(1005).get('kills'), null);
        await visit(ILYANA);
        await Dialogue.click(session, world, 'gatekeeper-quest');
        await click(1005, 'advance');
        await kill(1570, 4);
        session = await player(CHARACTER, true);
        await visit(SIRIUS);
        assert.match(world.page(session), /Upper approach.*4\/4/);
        assert.match(world.page(session), /Lower approach.*0\/4/);
        assert.equal(await action(1005, 'advance'), false);
        await kill(1564, 4);
        await visit(SIRIUS);
        await click(1005, 'advance');
        await click(1006, 'show_quest');
        await click(1006, 'start');
        assert.equal((world.page(session).match(/Vampire Wizard/g) || []).length, 1);

        await kill(1574, 4);
        await kill(1588, 3);
        await kill(1589, 3);
        await visit(MATHIAS);
        const captain = contacts.get(MATHIAS);
        session.actor.setLocXYZ({ locX: captain.fetchLocX() + 300, locY: captain.fetchLocY(), locZ: captain.fetchLocZ() });
        assert.equal(await action(1006, 'advance'), false, 'a report requires a nearby contact');
        await visit(MATHIAS);
        await click(1006, 'advance');
        assert.equal(await action(1006, 'advance'), false);
        assert.equal(await world.amount(CHARACTER, 57), 144000);
        const result = await world.character(CHARACTER);
        assert.equal(result.exp, experience[64] + 1370000);
        assert.equal(result.sp, 52000);
        session = await player(CHARACTER, true);
        for (const id of [1002, 1003, 1004, 1005, 1006]) assert(state(id).isCompleted());
    } finally {
        await world.close();
    }
    console.log('Forest watch: five chapters, town dialogues, parallel objectives, persistence and atomic rewards passed');
}

run().catch(error => {
    console.error(error);
    process.exitCode = 1;
});
