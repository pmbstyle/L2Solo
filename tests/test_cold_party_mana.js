'use strict';

const assert = require('node:assert/strict');
require('../src/Global');
options.default.BotPopulation.developerDiagnostics = true;
invoke('GameServer/DataCache').init();
const bot = name => invoke('GameServer/Bot/' + name);
const Cold = bot('Population/ColdCombatProfile');
const Resolver = bot('Population/BackgroundResolver');
const Policy = bot('Population/PartyHuntMana');
const Rest = bot('AI/RestPolicy');
const now = 1800000000000;
const spot = { id: 'practice', avgLevel: 70, density: 1, npcSelfIds: [], mob: { hp: 1000000, damage: 1 } };
let id = 0;
function member(classId, share = 1, skills = []) {
    const base = { characterId: ++id, level: 72, activity: 'grouped', stats: { classId },
        inventory: {}, loc: { locX: 0, locY: 0, locZ: 0 } };
    const records = Cold.skillRecordsFromTree(classId, base.level).filter(s => skills.includes(s.selfId));
    const state = { ...base, stats: { classId, coldCombat: Cold.legacySnapshot(base, records, now) } };
    const { maxHp, maxMp } = Cold.fightProfile(state, now);
    return { ...state, vitals: { maxHp, maxMp, hp: maxHp, mp: maxMp * share } };
}

const rest = (state, hunt = true) => Resolver.resolveRest(state, 0, now, { party: true, hunt });
for (const [classId, share] of [[12, 0.75], [21, 0.75], [30, 0.85], [43, 0.85], [16, 0.85]]) {
    const ready = member(classId, share);
    assert.notEqual(rest(ready).patch.activity, 'resting');
    assert.equal(rest(ready, false).patch.activity, 'resting', 'raids keep the locked line');
    const tired = member(classId, share - 0.1);
    const wait = rest(tired);
    const duration = wait.patch.stats.restUntil - now;
    assert(duration > 0 && duration < rest(tired, false).patch.stats.restUntil - now);
    const woke = Resolver.resolveRest(tired, duration, now + duration, { party: true, hunt: true });
    assert.notEqual(woke.patch.activity, 'resting', 'the deadline refills to the same line');
    assert(woke.patch.vitals.mp / woke.patch.vitals.maxMp >= share);
    assert(!Rest.restOver({ ...ready.vitals, hp: 1 }, { party: true, line: Rest.partyHuntLine(ready) }));
}

const fight = (members, extra = {}) => Resolver.resolvePartyFight({ members, spot, timestamp: now, rng: () => 0.5, ...extra });
for (const classId of [30, 43]) {
    const elder = member(classId, 1, [1013]);
    const mage = member(12, 0.15);
    const cast = fight([elder, mage]);
    const cost = Cold.skillsFor(elder).find(s => s.selfId === 1013).mp;
    assert(cast.debug.recharges > 0);
    assert.equal(cast.members[0].vitals.mp, elder.vitals.mp - cost * cast.debug.recharges);
    assert(cast.members[1].vitals.mp > mage.vitals.mp);
    assert(cast.members[1].vitals.mp <= mage.vitals.maxMp);
    assert(cast.members[0].cooldowns[1013] > now);
    assert.equal(fight([member(classId, 0.61, [1013]), mage]).debug.recharges, 0);
    assert.equal(fight([elder, member(12, 0.85)]).debug.recharges, 0);
    assert.equal(fight([elder, { ...mage, loc: { locX: 5000, locY: 0 } }]).debug.recharges, 0);
    assert.equal(fight([member(classId), mage]).debug.recharges, 0, 'must have learned Recharge');
    assert.equal(fight([elder, mage], { spot: { ...spot, raidBoss: true } }).debug.recharges, 0);
}
// A wounded ally comes first even if a mage needs mana.
const wounded = member(5);
wounded.vitals.hp *= 0.4;
const healing = fight([member(30, 1, [1013, 1217]), wounded, member(12, 0.05)]);
assert(healing.members[0].heals > 0);
assert(healing.members[0].cooldowns[1217] > now);
const skillList = ids => ids.map(selfId => ({ selfId, level: 1 }));
const group = ids => ids.map(classId => ({ profile: { classId }, vitals: { hp: 1 } }));
const repertoire = (skills, ids, mob = {}) => Policy.music(skillList(skills), group(ids), mob).map(s => s.selfId);
const dances = [271, 272, 273, 274, 275, 276, 277, 311, 366];
assert.deepEqual(repertoire(dances, [34, 12, 27, 30]), [276, 273]);
assert.deepEqual(repertoire(dances, [34, 2, 5, 9]), [275, 271]);
assert.deepEqual(repertoire(dances, [34, 2, 5, 9], { undead: true }), [277, 275]);
const songs = [264, 265, 267, 269, 270, 304, 363];
assert.deepEqual(repertoire(songs, [21, 12, 27, 43]), [363, 264]);
assert.deepEqual(repertoire(songs, [21, 2, 5, 9]), [269, 264]);
const singer = member(21, 1, songs);
const fieldParty = fight([singer, member(5), member(2), member(9)]);
assert.equal(fieldParty.debug.musicUses, 2, 'do not add a third song on the next action');
assert.deepEqual(fieldParty.members[1].profile.effects.filter(e => songs.includes(e.id)).map(e => e.id).sort(), [264, 269]);
const monitor = bot('Population/PopulationMetrics');
monitor.snapshot();
const round = bot('Population/BackgroundPartyResolver').resolve({
    party: { partyId: 'mana', stats: {}, cohesion: 1, risk: 0 },
    members: [member(43, 1, [1013]), member(12, 0.15)], spot,
    timestamp: now, elapsedMs: 12000, rng: () => 0.5
});
assert(round.debug.recharges > 0);
round.memberResults.forEach(({ result }) => monitor.recordCombat(result.debug));
assert.equal(monitor.snapshot().delta.partyRecharges, round.debug.recharges, 'count a shared cast only once');
console.log('PASS party recovery by role, EE/SE Recharge, party composition and music');
