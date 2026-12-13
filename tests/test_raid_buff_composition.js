'use strict';
const assert = require('node:assert/strict');
require('./helpers/databaseIsolation');
require('../src/Global');
invoke('GameServer/DataCache').init({ validate: false });
const Combat = invoke('GameServer/Bot/Population/ColdCombatProfile');
const Policy = require('../src/GameServer/Bot/Population/OpportunisticRaidPolicy');

const skills = ids => Combat.skillSnapshotsFromRecords(ids.map(selfId => ({ selfId, level: 1 })));
function member(characterId, classId, learned = []) {
    return { characterId, level: 49, clanId: 0,
        stats: { classId, coldCombat: { classId, skills: skills(learned) } } };
}
const party = [member(1, 20, [28]), member(2, 52, [1229, 1007, 1009]), member(3, 51, [1229]),
    ...Array.from({ length: 6 }, (_, i) => member(i + 4, 55))];
const before = JSON.stringify(party);
assert(Policy.composition(party).ready,
    'learned party chants supply physical attack and defense without the individual Might/Shield IDs');
assert.equal(JSON.stringify(party), before, 'composition does not cast buffs or change learned skills');

const individual = structuredClone(party);
individual[1].stats.coldCombat.skills = skills([1229, 1068, 1040]);
assert(Policy.composition(individual).ready, 'ordinary individual buffs still cover the whole party');
const mixed = structuredClone(party);
mixed[1].stats.coldCombat.skills = skills([1229, 1007]);
mixed[2].stats.coldCombat.skills = skills([1229, 1040]);
assert(Policy.composition(mixed).ready, 'different providers and native buff types can complete the package');

for (const missing of [1007, 1009]) {
    const unlearned = structuredClone(party);
    unlearned[1].stats.coldCombat.skills = unlearned[1].stats.coldCombat.skills.filter(s => s.selfId !== missing);
    assert(!Policy.composition(unlearned).ready, 'class eligibility and a warm cache cannot supply an unlearned chant');
}
const passive = structuredClone(individual);
passive[1].stats.coldCombat.skills.filter(s => [1068, 1040].includes(s.selfId)).forEach(s => { s.passive = true; });
assert(!Policy.composition(passive).ready, 'passive records cannot supply castable buffs');

const clan = structuredClone(party);
clan[1].stats.coldCombat.skills = skills([1229, 1003, 1005]);
assert(!Policy.composition(clan).ready, 'clanless characters cannot share Paagrio clan buffs');
clan.forEach(s => { s.clanId = 7; });
assert(Policy.composition(clan).ready, 'Paagrio buffs cover a complete same-clan roster');
clan[8].clanId = 8;
assert(!Policy.composition(clan).ready, 'buffing the tank alone does not cover a foreign-clan damage dealer');
clan[8].clanId = 7; clan[2].clanId = 8;
assert(!Policy.composition(clan).ready, 'foreign-clan support also needs access to the required buffs');
clan[2].stats.coldCombat.skills = skills([1229, 1003, 1005]);
assert(Policy.composition(clan).ready, 'complementary clan providers can cover their respective recipients');
clan.forEach(s => { s.stats.clanId = s.clanId; delete s.clanId; });
assert(Policy.composition(clan).ready, 'saved clan membership has the same recipient rules');

const noTank = structuredClone(party); noTank[0].stats.coldCombat.skills = [];
assert(!Policy.composition(noTank).ready, 'recognizing chants never bypasses learned tank aggression');
assert(!Policy.composition(party.slice(0, 8)).ready, 'the fixed nine-member composition is retained');

const fixture = require('./fixtures/raid_priority_world.json');
const byId = new Map(fixture.members.map(row => [row.characterId, { ...row,
    stats: { ...row.stats, coldCombat: { ...row.captured,
        skills: Combat.skillSnapshotsFromRecords(row.skills.map(([selfId, level]) => ({ selfId, level }))) } },
    inventory: Object.fromEntries(row.items.map(item => [item.selfId, item])) }]));
const forecastParty = fixture.expected.map(id => byId.get(id));
const [overlord, warcryer] = forecastParty.slice(1, 3);
for (const [state, classId, records] of [[overlord, 51, [[1229, 4], [1003, 3], [1005, 3]]],
    [warcryer, 52, [[1229, 4], [1007, 1], [1009, 1]]]]) {
    state.stats.classId = state.stats.coldCombat.classId = classId;
    delete state.stats.coldCombat.base;
    state.stats.coldCombat.skills = Combat.skillSnapshotsFromRecords(records.map(([selfId, level]) => ({ selfId, level })));
}
forecastParty.forEach(s => { s.clanId = 0; });
overlord.clanId = forecastParty[0].clanId = 7;
assert(Policy.composition(forecastParty).ready, 'party chants cover the recipients outside the Overlord clan');
const physicalBefore = JSON.stringify(forecastParty);
const preparation = Policy.prepared(forecastParty, fixture.at);
assert(preparation.ready);
for (const state of preparation.states) {
    const effects = state.stats.coldCombat.effects;
    const sameClan = state.clanId === 7;
    assert.equal(effects.some(e => e.id === 1003), sameClan,
        'forecast Paagrio attack buffs must reach exactly the native clan recipients');
    assert.equal(effects.some(e => e.id === 1005), sameClan,
        'forecast Paagrio defense buffs must not inflate a foreign-clan fighter');
}
assert.equal(JSON.stringify(forecastParty), physicalBefore, 'recipient planning preserves the physical roster');
const partyOnly = structuredClone(forecastParty);
partyOnly[1].stats.coldCombat.skills = skills([1229]);
const partyPreparation = Policy.prepared(partyOnly, fixture.at);
assert(partyPreparation.ready && partyPreparation.states.every(state =>
    state.stats.coldCombat.effects.some(e => e.id === 1007)
    && state.stats.coldCombat.effects.some(e => e.id === 1009)),
    'party chants still reach the complete mixed-clan roster during actual preparation');

// Scattered world coordinates must not strip Songs & Dances during forecast
// preparation, and ready prepared states must return with rested full HP/MP
// while preserving physical member coordinates.
const Data = invoke('GameServer/DataCache');
const Resolver = invoke('GameServer/Bot/Population/BackgroundResolver');
const Healing = require('../src/GameServer/Bot/Population/RaidHealingEstimate');
const dualSword = Data.items.find(item => item.template?.kind === 'Weapon.Dual' && item.etc?.rank === 'c');
assert(dualSword, 'C-grade dual sword template exists for Bladedancer test');
const scattered = structuredClone(partyOnly);
scattered.forEach((state, index) => {
    state.loc = { locX: index * 5000, locY: index * 4000, locZ: -3000 };
});
// Give the Warcryer a realistic Lv 50 chant kit so buffing drains most of its MP bar,
// matching live Warcryer pre-pull mana exhaustion before resting.
scattered[2].stats.coldCombat.skills = Combat.skillSnapshotsFromRecords(
    [[1229, 4], [1007, 3], [1009, 3], [1002, 3], [1006, 3], [1251, 2], [1252, 2], [1253, 2]]
        .map(([selfId, level]) => ({ selfId, level })));
// Turn DD[0] into a Swordsinger (21) with Song of Earth (264), Song of Hunter (269), Song of Vitality (304)
// and DD[1] into a Bladedancer (34) holding duals with Dance of Warrior (271), Dance of Fire (274), Dance of Fury (275).
scattered[3].stats.classId = scattered[3].stats.coldCombat.classId = 21;
delete scattered[3].stats.coldCombat.base;
scattered[3].stats.coldCombat.skills = Combat.skillSnapshotsFromRecords([264, 269, 304].map(selfId => ({ selfId, level: 1 })));
scattered[4].stats.classId = scattered[4].stats.coldCombat.classId = 34;
delete scattered[4].stats.coldCombat.base;
for (const [key, row] of Object.entries(scattered[4].inventory)) {
    if (row.equipped && [7, 8, 14].includes(Number(row.slot))) delete scattered[4].inventory[key];
}
scattered[4].inventory[dualSword.selfId] = { selfId: dualSword.selfId, amount: 1, equipped: true,
    equippedCount: 1, equippedSlots: [14], slot: 14 };
scattered[4].stats.coldCombat.skills = Combat.skillSnapshotsFromRecords([271, 274, 275].map(selfId => ({ selfId, level: 1 })));

const scatteredBefore = JSON.stringify(scattered);
// Verify raw prepareRaidParty with scattered coordinates actually misses non-providers and drains buffer MP
// (proving the regression check below is non-vacuous).
const rawScattered = Resolver.prepareRaidParty(scattered.map(s => {
    const p = Combat.profileFor(s);
    return { ...structuredClone(s), vitals: { hp: p.maxHp, maxHp: p.maxHp, mp: p.maxMp, maxMp: p.maxMp } };
}), fixture.at);
assert(!rawScattered.memberResults[0].result.patch.stats.coldCombat.effects.some(e => e.id === 264),
    'control: scattered raw prepareRaidParty misses out-of-radius Song of Earth on the tank');
const rawChanter = rawScattered.memberResults[2].result.patch;
assert(rawChanter.vitals.mp < rawChanter.vitals.maxMp,
    'control: raw prepareRaidParty leaves the buffer with depleted post-buff MP');

const musicPrep = Policy.prepared(scattered, fixture.at);
assert.equal(musicPrep.ready, true, 'co-located preparation succeeds with Songs & Dances');
assert.equal(JSON.stringify(scattered), scatteredBefore, 'prepared() preserves physical scattered coordinates');

const nullFirst = structuredClone(scattered);
nullFirst[0].loc = { locX: null, locY: null, locZ: null };
const nullFirstPrep = Policy.prepared(nullFirst, fixture.at);
assert.deepEqual(nullFirstPrep.states[0].loc, scattered[1].loc,
    'stagingLocation skips null coordinates instead of coercing them to 0 ahead of real member coords');
for (const state of musicPrep.states) {
    const ids = new Set(state.stats.coldCombat.effects.map(e => Number(e.id)));
    for (const musicId of [264, 269, 304, 271, 274, 275]) {
        assert(ids.has(musicId), `member ${state.characterId} received music skill ${musicId} despite scattered world coords`);
    }
    const fight = Combat.fightProfile(state, musicPrep.at);
    assert.equal(state.vitals.hp, fight.maxHp, `member ${state.characterId} starts combat at full buffed HP`);
    assert.equal(state.vitals.mp, fight.maxMp, `member ${state.characterId} starts combat at full buffed MP after resting`);
}
const noMusic = structuredClone(scattered);
noMusic[3].stats.coldCombat.skills = [];
noMusic[4].stats.coldCombat.skills = [];
const noMusicPrep = Policy.prepared(noMusic, fixture.at);
const tankWithMusic = Combat.fightProfile(musicPrep.states[0], musicPrep.at);
const tankNoMusic = Combat.fightProfile(noMusicPrep.states[0], noMusicPrep.at);
assert(tankWithMusic.pDef > tankNoMusic.pDef && tankWithMusic.maxHp > tankNoMusic.maxHp,
    'positive control: Song of Earth and Song of Vitality measurably raise tank P.Def and Max HP');

const restedChanter = { state: musicPrep.states[2], profile: Combat.fightProfile(musicPrep.states[2], musicPrep.at) };
const depletedChanter = { state: { ...musicPrep.states[2], vitals: { ...rawChanter.vitals } }, profile: restedChanter.profile };
const tankTarget = { ...musicPrep.states[0], vitals: { ...musicPrep.states[0].vitals, maxHp: tankWithMusic.maxHp } };
assert(Healing.capacity([restedChanter], tankTarget, 120, musicPrep.at)
    > Healing.capacity([depletedChanter], tankTarget, 120, musicPrep.at),
    'positive control: post-buff rested MP restores healer mana capacity for raid healing forecast');

// Negative control: an unaffordable buff still fails preparation mana check instead of falsely passing.
const impossibleBuff = structuredClone(scattered).map(state => ({ ...state, characterId: state.characterId + 100000 }));
impossibleBuff[2].stats.coldCombat.skills = impossibleBuff[2].stats.coldCombat.skills.map(skill =>
    skill.selfId === 1007 ? { ...skill, mp: 999999 } : skill);
assert.equal(Policy.prepared(impossibleBuff, fixture.at).ready, false,
    'negative control: unaffordable buff still reports ready: false');
console.log('Raid buff families, learned chants and complete native recipient coverage passed');
