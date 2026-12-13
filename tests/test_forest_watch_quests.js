const assert = require('node:assert/strict');
const { createWorld, enableQuestSpawns, Service, Database, DataCache } = require('./helpers/c4QuestHarness');
const Dialogue = require('./helpers/npcDialogueHarness');
const { reloadActor } = require('./helpers/fighterProfessionHarness');
const ForestWatchQuests = require('../src/GameServer/Quest/ForestWatchQuests');
const Q1001 = require('../src/GameServer/Quest/quests/Q1001_ThirdProfessionTrial');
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

        // After completing the entire chain, Mathias must show Q1006's closing rather than
        // being shadowed by completed Q1003 or offering a dead Continue link to Q1004.
        await visit(MATHIAS);
        assert.match(world.page(session), /first wagons are through/,
            'Mathias must display Q1006 closing dialog once all five chapters are complete');
        assert.doesNotMatch(world.page(session), /quest 1004 show_quest/,
            'Mathias must not emit a dead Q1004 link after Q1004 is completed');

        // Sirius must not emit dead Continue links to already-completed Q1003 or Q1006.
        await visit(SIRIUS);
        assert.doesNotMatch(world.page(session), /quest 1003 show_quest/,
            'Sirius must not emit a dead Q1003 link after Q1003 is completed');
        assert.doesNotMatch(world.page(session), /quest 1006 show_quest/,
            'Sirius must not emit a dead Q1006 link after Q1006 is completed');

        // Unit-level verification of completed-page gating (positive control, completed next, de-leveled)
        const q1002 = ForestWatchQuests.create(1002);
        const q1003 = ForestWatchQuests.create(1003);
        const siriusNpc = { fetchSelfId: () => SIRIUS };
        const makeState = (completed, sess) => ({
            session: sess,
            isCompleted: () => completed,
            isStarted: () => false,
            getInt: () => 0,
            get: (_k, fb) => fb
        });
        const beforeQ1003 = {
            actor: { fetchLevel: () => 65, fetchClassId: () => 2 },
            questStates: new Map([[1002, { isCompleted: () => true, isStarted: () => false }], [1003, { isCompleted: () => false, isStarted: () => false }]])
        };
        assert.match(q1002.onTalk(makeState(true, beforeQ1003), siriusNpc), /quest 1003 show_quest/,
            'positive control: completed Q1002 offers Q1003 link at Lv 65 while Q1003 is uncompleted');
        assert.equal(q1003.canTalk(makeState(false, beforeQ1003), siriusNpc), true,
            'positive control: Q1003 accepts talk at Sirius when eligible');

        const afterQ1003 = {
            actor: { fetchLevel: () => 65, fetchClassId: () => 2 },
            questStates: new Map([[1002, { isCompleted: () => true, isStarted: () => false }], [1003, { isCompleted: () => true, isStarted: () => false }]])
        };
        assert.doesNotMatch(q1002.onTalk(makeState(true, afterQ1003), siriusNpc), /quest 1003 show_quest/,
            'completed Q1002 must not emit dead quest 1003 show_quest link once Q1003 is completed');
        assert.equal(q1002.canTalk(makeState(true, afterQ1003), siriusNpc), false,
            'completed Q1002 yields Sirius once Q1003 is completed');

        const deleveledQ1002 = {
            actor: { fetchLevel: () => 64, fetchClassId: () => 2 },
            questStates: new Map([[1002, { isCompleted: () => true, isStarted: () => false }], [1003, { isCompleted: () => false, isStarted: () => false }]])
        };
        assert.doesNotMatch(q1002.onTalk(makeState(true, deleveledQ1002), siriusNpc), /quest 1003 show_quest/,
            'completed Q1002 must not emit dead quest 1003 show_quest link when de-leveled below 65');

        // Q1001 onTalk level-76 gating for report/finish links (positive control vs de-leveled < 76)
        const trialState = (level, cond) => ({
            session: { actor: { fetchLevel: () => level, fetchClassId: () => 2 } },
            isCompleted: () => false,
            isStarted: () => true,
            getInt: (k) => (k === 'targetClassId' ? 88 : k === 'cond' ? cond : 6),
            get: () => 6
        });
        assert.match(Q1001.onTalk(trialState(76, 1), { fetchSelfId: () => 7070 }), /quest 1001 report/,
            'positive control: Q1001.onTalk offers report link at level 76 when patrol 1 is complete');
        assert.match(Q1001.onTalk(trialState(76, 2), { fetchSelfId: () => 7070 }), /quest 1001 finish/,
            'positive control: Q1001.onTalk offers finish link at level 76 when patrol 2 is complete');
        const delevelStage1Html = Q1001.onTalk(trialState(75, 1), { fetchSelfId: () => 7070 });
        assert.doesNotMatch(delevelStage1Html, /quest 1001 report/,
            'Q1001.onTalk must not render dead report link when character de-leveled below 76');
        assert.match(delevelStage1Html, /level 76/i,
            'Q1001.onTalk should explain the level 76 requirement when de-leveled on patrol 1');
        const delevelStage2Html = Q1001.onTalk(trialState(75, 2), { fetchSelfId: () => 7070 });
        assert.doesNotMatch(delevelStage2Html, /quest 1001 finish/,
            'Q1001.onTalk must not render dead finish link when character de-leveled below 76');
        assert.match(delevelStage2Html, /level 76/i,
            'Q1001.onTalk should explain the level 76 requirement when de-leveled on patrol 2');
    } finally {
        await world.close();
    }
    console.log('Forest watch: five chapters, town dialogues, parallel objectives, persistence and atomic rewards passed');
}

run().catch(error => {
    console.error(error);
    process.exitCode = 1;
});
