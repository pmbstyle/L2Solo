const assert = require('assert');

require('../src/Global');

const Actor = invoke('GameServer/Actor/Actor');
const DataCache = invoke('GameServer/DataCache');
const Database = invoke('Database');
const World = invoke('GameServer/World/World');
const QuestService = invoke('GameServer/Quest/QuestService');
const ChangeClass = invoke('GameServer/World/Generics/NpcBypasses/ChangeClass');
const ClassTransfer = invoke('GameServer/ClassTransfer');

DataCache.init();

const thirdClassTrees = DataCache.skillTree.filter((tree) => tree.classId >= 88 && tree.classId <= 118);
assert.strictEqual(thirdClassTrees.length, 31, 'all C4 third-class skill trees must be present');
assert.strictEqual(DataCache.classTemplates.filter((template) => template.classId >= 88 && template.classId <= 118).length, 31, 'all C4 third classes must have login templates');
assert.ok(thirdClassTrees.every((tree) => tree.skills.every((skill) => DataCache.skills.some((definition) => definition.selfId === skill.selfId))), 'every third-class tree skill must have a loaded definition');

const firstProfessionRoutes = [
    [0, 1], [0, 4], [0, 7], [10, 11], [10, 15],
    [18, 19], [18, 22], [25, 26], [25, 29],
    [31, 32], [31, 35], [38, 39], [38, 42],
    [44, 45], [44, 47], [49, 50], [53, 54], [53, 56]
];
firstProfessionRoutes.forEach(([from, target]) => {
    assert.ok(DataCache.classTemplates.some((template) => template.classId === target), `class ${target} needs a login template`);
    assert.ok(DataCache.skillTree.some((tree) => tree.classId === target), `class ${target} needs a skill tree`);
    assert.deepStrictEqual(
        ClassTransfer.eligibility({ fetchClassId: () => from, isDead: () => false }, target, { firstProfessionOnly: true }).ok,
        true,
        `${from} -> ${target} must remain a valid first-profession quest result`
    );
});

let storedSkills = [{ selfId: 194, level: 1, passive: true }];
Database.updateCharacterClassId = (id, classId) => {
    Database.lastClassUpdate = { id, classId };
    return Promise.resolve();
};
Database.updateCharacterVitals = () => Promise.resolve();
Database.fetchSkill = (characterId, selfId) => Promise.resolve(storedSkills.filter((skill) => skill.selfId === selfId));
Database.setSkill = (skill) => {
    storedSkills.push(skill);
    return Promise.resolve();
};
Database.updateSkillLevel = (characterId, selfId, level) => {
    const stored = storedSkills.find((skill) => skill.selfId === selfId);
    if (stored) {
        stored.level = level;
    }
    return Promise.resolve();
};
Database.fetchSkills = () => Promise.resolve(storedSkills);
Database.fetchShortcuts = async () => storedSkills.filter(skill => !skill.passive).slice(0, 1)
    .map(skill => ({ kind: 2, slot: 0, id: skill.selfId, unknown: 1 }));

const templePriest = {
    fetchId: () => 77070,
    fetchSelfId: () => 7070,
    fetchLocX: () => 0,
    fetchLocY: () => 0,
    fetchLocZ: () => 0,
    isDead: () => false
};
const nonPriestNpc = {
    fetchId: () => 77844,
    fetchSelfId: () => 7844,
    fetchLocX: () => 0,
    fetchLocY: () => 0,
    fetchLocZ: () => 0,
    isDead: () => false
};
World.npc = {
    ...(World.npc || {}),
    spawns: [templePriest, nonPriestNpc]
};

function createSession({ level = 20, classId = 0, activeNpcTalk = { objectId: 77070, selfId: 7070 }, locX = 0, locY = 0, locZ = 0 } = {}) {
    const classInfo = DataCache.classTemplates.find((row) => row.classId === classId);
    const session = {
        activeNpcTalk,
        packets: [],
        dataSendToMe(packet) { this.packets.push(packet); },
        dataSendToOthers(packet) { this.packets.push(packet); },
        dataSendToMeAndOthers(packet) { this.packets.push(packet); }
    };

    session.actor = new Actor(session, {
        id: 9101,
        name: 'ClassTester',
        username: 'tester',
        level,
        exp: DataCache.experience[level - 1] ?? 0,
        sp: 0,
        hp: 80,
        mp: 30,
        sex: 0,
        classId,
        locX,
        locY,
        locZ,
        head: 0,
        face: 0,
        hair: 0,
        hairColor: 0,
        title: '',
        karma: 0,
        pk: 0,
        pvp: 0,
        evalScore: 0,
        recRemain: 0,
        isGM: 1,
        isActive: 1,
        ...utils.crushOb(classInfo),
        items: [],
        paperdoll: utils.tupleAlloc(16, {})
    });

    return session;
}

(async () => {
    const lowSession = createSession({ level: 19, classId: 0 });
    ChangeClass(lowSession, ['change-class', '4', 'Human', 'Knight']);
    assert.strictEqual(lowSession.packets.at(-1)[0], 0x0f, 'low-level class change rejection should render NPC HTML');

    const session = createSession({ level: 20, classId: 0 });
    await ChangeClass(session, ['change-class', '4', 'Human', 'Knight']);

    assert.strictEqual(session.actor.fetchClassId(), 4, 'class change should update the live actor class id');
    assert.deepStrictEqual(Database.lastClassUpdate, { id: 9101, classId: 4 }, 'class change should persist the target class id');
    assert.ok(session.actor.fetchMaxHp() > 80, 'class change should recalculate vitals');
    assert.ok(session.actor.skillset.fetchSkills().length > 1, 'class change should award target-class skills');
    assert.ok(session.packets.some((packet) => packet[0] === 0x58), 'class change should send SkillsList');
    const shortcut = session.packets.find(packet => packet[0] === 0x44);
    assert.ok(shortcut, 'class change must refresh an existing skill shortcut');
    assert.equal(shortcut.readInt32LE(13), session.actor.skillset.fetchSkill(shortcut.readInt32LE(9)).fetchLevel());
    assert.ok(session.packets.some((packet) => packet[0] === 0x04), 'class change should send UserInfo');
    assert.ok(session.packets.some((packet) => packet[0] === 0x0e), 'class change should send StatusUpdate');
    assert.ok(session.packets.some((packet) => packet[0] === 0x03), 'class change should refresh the character class for nearby clients');
    assert.strictEqual(session.packets.at(-1)[0], 0x0f, 'class change success should render NPC HTML without htmlPacket');

    const questFinishSession = createSession({ level: 20, classId: 0 });
    const profession = await ClassTransfer.transfer(questFinishSession, 1, { firstProfessionOnly: true });
    assert.deepStrictEqual(
        { ok: profession.ok, targetClassId: profession.targetClassId },
        { ok: true, targetClassId: 1 },
        'a profession quest final must use the same persisted and client-refreshed class transfer'
    );
    assert.strictEqual(questFinishSession.actor.fetchClassId(), 1);
    assert.ok(questFinishSession.packets.some((packet) => packet[0] === 0x58), 'quest profession transfer must send SkillsList');
    assert.ok(questFinishSession.packets.some((packet) => packet[0] === 0x04), 'quest profession transfer must send UserInfo');
    assert.strictEqual(
        (await ClassTransfer.transfer(createSession({ level: 20, classId: 0 }), 2, { firstProfessionOnly: true })).reason,
        'wrong_profession',
        'a quest cannot award a class outside its first-profession branch'
    );

    const incompleteDataSession = createSession({ level: 20, classId: 18 });
    await ChangeClass(incompleteDataSession, ['change-class', '22', 'Elven', 'Scout']);

    assert.strictEqual(incompleteDataSession.actor.fetchClassId(), 22, 'missing skill definitions must not leave the actor on an unrefreshed transfer');
    assert.ok(incompleteDataSession.actor.skillset.fetchSkills().some((skill) => skill.fetchSelfId() === 15), 'defined target-class skills should still be awarded');
    assert.ok(incompleteDataSession.actor.skillset.fetchSkills().some((skill) => skill.fetchSelfId() === 312), 'newly defined target-class skills must be persisted and sent to the client');
    assert.ok(incompleteDataSession.packets.some((packet) => packet[0] === 0x58), 'incomplete skill data must still finish with SkillsList');
    assert.ok(incompleteDataSession.packets.some((packet) => packet[0] === 0x04), 'incomplete skill data must still finish with UserInfo');

    const thirdClassSession = createSession({ level: 76, classId: 2 });
    await ChangeClass(thirdClassSession, ['change-class', '88', 'Duelist']);

    assert.strictEqual(thirdClassSession.actor.fetchClassId(), 88, 'third class transfer should update the live actor class id');
    assert.strictEqual(DataCache.classTemplates.find((template) => template.classId === 88)?.template.class, 'Duelist', 'third class must have a template for the next login');
    assert.ok(thirdClassSession.actor.skillset.fetchSkills().some((skill) => skill.fetchSelfId() === 329), 'third class skills should be awarded at level 76');
    assert.strictEqual(createSession({ level: 76, classId: 94 }).actor.isSpellcaster(), 1, 'third-class mages must retain caster MP and armor calculations');

    // Proximity, NPC authorization, combat/trade, and actor-switch guards:
    const remoteSession = createSession({ level: 76, classId: 2, activeNpcTalk: null, locX: 50000, locY: 50000, locZ: -5000 });
    remoteSession.actor.setHp(1);
    const remoteMenuRes = await ChangeClass(remoteSession, ['change-class', 'menu', 'human']);
    assert.strictEqual(remoteMenuRes?.ok, false, 'remote change-class menu bypass must be rejected');
    assert.strictEqual(remoteSession.packets.some((p) => p[0] === 0x0f), false,
        'remote change-class menu bypass must not render class transfer HTML');

    const remoteRes = await ChangeClass(remoteSession, ['change-class', '88', 'Duelist']);
    assert.strictEqual(remoteRes?.ok, false, 'remote change-class bypass with no active NPC must be rejected');
    assert.strictEqual(remoteSession.actor.fetchClassId(), 2, 'remote bypass must not promote class');
    assert.strictEqual(remoteSession.actor.fetchHp(), 1, 'remote bypass must not restore vitals');

    const distantSession = createSession({ level: 76, classId: 2, locX: 500, locY: 0, locZ: 0 });
    const distantRes = await ChangeClass(distantSession, ['change-class', '88', 'Duelist']);
    assert.strictEqual(distantRes?.ok, false, 'change-class beyond talk range of Temple Priest must be rejected');
    assert.strictEqual(distantSession.actor.fetchClassId(), 2, 'out-of-range bypass must not promote class');

    const nonPriestSession = createSession({ level: 76, classId: 2, activeNpcTalk: { objectId: 77844, selfId: 7844 } });
    const nonPriestRes = await ChangeClass(nonPriestSession, ['change-class', '88', 'Duelist']);
    assert.strictEqual(nonPriestRes?.ok, false, 'change-class via a non-priest NPC must be rejected');
    assert.strictEqual(nonPriestSession.actor.fetchClassId(), 2, 'non-priest NPC must not promote class');

    const combatSession = createSession({ level: 76, classId: 2 });
    combatSession.actor.setHp(1);
    combatSession.actor.state.setCombats(true);
    const combatRes = await ChangeClass(combatSession, ['change-class', '88', 'Duelist']);
    assert.strictEqual(combatRes?.ok, false, 'change-class during combat must be rejected');
    assert.strictEqual(combatSession.actor.fetchClassId(), 2, 'combat bypass must not promote class');
    assert.strictEqual(combatSession.actor.fetchHp(), 1, 'combat bypass must not heal HP via fillupVitals');

    const tradeSession = createSession({ level: 76, classId: 2 });
    tradeSession.activeTrade = { partnerId: 9999 };
    const tradeRes = await ChangeClass(tradeSession, ['change-class', '88', 'Duelist']);
    assert.strictEqual(tradeRes?.ok, false, 'change-class during active trade must be rejected');
    assert.strictEqual(tradeSession.actor.fetchClassId(), 2, 'trade bypass must not promote class');

    // Actor switch while queued in QuestService.mutate must abort without promoting or sending HTML to the new actor
    const switchSession = createSession({ level: 76, classId: 2 });
    const replacementSession = createSession({ level: 76, classId: 2 });
    let releaseQueue;
    const queueGate = new Promise((resolve) => { releaseQueue = resolve; });
    const blocker = QuestService.mutate(switchSession, () => queueGate);
    const queuedTransfer = ChangeClass(switchSession, ['change-class', '88', 'Duelist']);
    switchSession.actor = replacementSession.actor;
    const packetsBeforeRelease = switchSession.packets.length;
    releaseQueue();
    await blocker;
    const switchRes = await queuedTransfer;
    assert.strictEqual(switchRes?.ok, false, 'queued change-class must abort if session switches actor before execution');
    assert.strictEqual(replacementSession.actor.fetchClassId(), 2, 'replacement actor must not be promoted by stale queued transfer');
    assert.strictEqual(switchSession.packets.slice(packetsBeforeRelease).some((p) => p[0] === 0x0f), false,
        'aborted actor-switch transfer must not send success HTML to replacement actor');

    // Admin panel (.admin -> Change Profession) must work remotely without a nearby Temple Priest
    const AdminPanel = invoke('GameServer/Actor/Generics/AdminPanel');
    const NativeUiSession = invoke('GameServer/World/Generics/NativeUiSession');
    const NpcTalk = invoke('GameServer/World/Generics/NpcTalk');
    const adminSession = createSession({ level: 20, classId: 31, activeNpcTalk: null, locX: 50000, locY: 50000, locZ: -5000 });
    AdminPanel(adminSession, adminSession.actor);
    assert.strictEqual(adminSession.activeAdminPanel, true, '.admin must mark activeAdminPanel on the session');
    adminSession.packets.length = 0;
    await ChangeClass(adminSession, ['change-class', 'menu', 'darkelven']);
    assert.strictEqual(adminSession.packets.some((p) => p[0] === 0x0f), true,
        '.admin change-class menu darkelven must render the Dark Elven class transfer HTML without a nearby priest');
    const adminTransferRes = await ChangeClass(adminSession, ['change-class', '32', 'Palus', 'Knight']);
    assert.strictEqual(adminTransferRes?.ok, true, '.admin change-class must allow class transfer without a nearby priest');
    assert.strictEqual(adminSession.actor.fetchClassId(), 32, '.admin change-class must promote Dark Fighter to Palus Knight');

    // Lifecycle & queue-abort guards for activeAdminPanel
    NativeUiSession.reset(adminSession);
    assert.strictEqual(adminSession.activeAdminPanel, null, 'NativeUiSession.reset must clear activeAdminPanel');
    AdminPanel(adminSession, adminSession.actor);
    NpcTalk(adminSession, { fetchId: () => 77844, fetchSelfId: () => 7844, fetchName: () => 'Trader', fetchTitle: () => '' });
    assert.strictEqual(adminSession.activeAdminPanel, null, 'talking to a regular NPC must clear activeAdminPanel');

    const queuedAdminSession = createSession({ level: 40, classId: 32, activeNpcTalk: null, locX: 50000, locY: 50000, locZ: -5000 });
    AdminPanel(queuedAdminSession, queuedAdminSession.actor);
    let releaseAdminQueue;
    const adminQueueGate = new Promise((resolve) => { releaseAdminQueue = resolve; });
    const adminBlocker = QuestService.mutate(queuedAdminSession, () => adminQueueGate);
    const queuedAdminTransfer = ChangeClass(queuedAdminSession, ['change-class', '33', 'Shillien', 'Knight']);
    queuedAdminSession.activeAdminPanel = null;
    releaseAdminQueue();
    await adminBlocker;
    const queuedAdminRes = await queuedAdminTransfer;
    assert.strictEqual(queuedAdminRes?.ok, false, 'queued admin change-class must abort if activeAdminPanel is cleared before execution');
    assert.strictEqual(queuedAdminSession.actor.fetchClassId(), 32, 'aborted admin transfer must not promote class');

    console.log('Class change checks passed');
})().catch((err) => {
    console.error(err);
    process.exit(1);
});
