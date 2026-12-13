const assert = require('assert');

require('../src/Global');

const PartyComposition = invoke('GameServer/Bot/Population/BackgroundPartyComposition');
const PartyRewards = invoke('GameServer/Actor/PartyRewardMath');

function bot(characterId, level, role) {
    return { characterId, level, party: { role } };
}

const candidates = [
    bot(1, 20, 'dps'),
    bot(2, 20, 'healer'),
    bot(3, 21, 'tank'),
    bot(4, 19, 'buffer'),
    bot(5, 20, 'mage'),
    bot(6, 28, 'dps')
];
const members = PartyComposition.selectMembers(candidates, { minSize: 2, maxSize: 5 });
const dungeon = PartyComposition.selectMembers([...candidates, bot(7, 20, 'buffer'), bot(8, 20, 'tank')],
    { minSize: 4, maxSize: 5, preferDamage: true, anchorIds: new Set([2]) });
assert.deepStrictEqual(PartyComposition.roleCoverage(dungeon), { tank: 1, healer: 1, buffer: 1, dps: 1, mage: 1 });
const beginners = [bot(101, 1, 'healer'), bot(102, 4, 'tank'), bot(103, 4, 'dps'), bot(104, 1, 'dps')];
const beginnerGroup = PartyComposition.selectMembers(beginners, { minSize: 2, maxSize: 5 });
assert(beginnerGroup.length >= 2);
assert.strictEqual(PartyRewards.validMemberIndexes(beginnerGroup.map(m => m.level)).length, beginnerGroup.length,
    'low-level formation must not create members excluded from XP despite a small numeric level gap');
assert.deepStrictEqual(PartyComposition.selectRecruits([beginners[0], beginners[3]], [beginners[1]], { maxSize: 5 }), [],
    'a recruit must not take existing beginners out of XP distribution');
const memberIds = members.map((state) => state.characterId);

assert.strictEqual(members.length, 5);
assert(memberIds.includes(2), 'a nearby healer should be preferred');
assert(memberIds.includes(3), 'a nearby tank should be preferred');
assert(memberIds.includes(4), 'a nearby buffer should be preferred');
assert(!memberIds.includes(6), 'a bot outside the party level band should not be grouped');
assert.strictEqual(PartyComposition.chooseLeader(members).characterId, 3, 'the tank should lead a balanced background party');
assert.deepStrictEqual(PartyComposition.roleCoverage(members), { tank: 1, healer: 1, buffer: 1, dps: 1, mage: 1 });

const spread = PartyComposition.selectMembers([
    bot(11, 10, 'dps'),
    bot(12, 12, 'mage'),
    bot(13, 17, 'healer')
], { minSize: 2, maxSize: 3 });
assert.strictEqual(spread.length, 2);
assert(Math.max(...spread.map((state) => state.level)) - Math.min(...spread.map((state) => state.level)) <= PartyComposition.DEFAULT_LEVEL_RANGE);

const recruits = PartyComposition.selectRecruits([
    bot(21, 15, 'tank'),
    bot(22, 15, 'healer')
], [
    bot(23, 15, 'dps'),
    bot(24, 15, 'buffer'),
    bot(25, 23, 'buffer')
], { maxSize: 5 });
assert.deepStrictEqual(recruits.map((state) => state.characterId), [24, 23]);
assert.strictEqual(PartyComposition.roleForState({ characterId: 30, level: 39, stats: { classId: 56, role: 'crafter' } }), 'spoiler',
    'a sub-40 dwarf must fill the spoiler role even on the future crafting branch');
assert.strictEqual(PartyComposition.roleForState({ characterId: 31, level: 40, stats: { classId: 57, role: 'crafter' } }), 'dps',
    'a post-40 non-spoiler dwarf must fill a DPS combat slot');

const Economy = invoke('GameServer/Bot/Economy/EconomyContext');
const Goals = invoke('GameServer/Bot/Population/PartyGoalPolicy');
const original = { forState: Economy.forState, forGroup: Economy.forGroup };
let builds = 0;
Economy.forState = Economy.forGroup = () => { builds += 1; throw new Error('party admission must not build a wish network'); };
try {
    const twelve = Array.from({ length: 12 }, (_, index) => ({ characterId: 1000 + index, level: 30,
        inventory: {}, stats: { role: ['dps', 'tank', 'healer', 'buffer'][index % 4] },
        persona: { primaryDrive: 'social', traits: { sociability: 0.8, empathy: 0.5, commitment: 0.5, caution: 0.7, ambition: 0.5 } } }));
    PartyComposition.selectMembers(twelve);
    PartyComposition.selectRecruits(twelve.slice(0, 2), twelve.slice(2));
    Goals.decide(twelve[0], twelve.slice(1, 3));
    assert(Goals.formingMembers(twelve, null).length > 0);
    // A party needs someone whose job is the kill: two clerics who would both join (their
    // seeded rolls accept) form none; the same cleric and a fighter do.
    const member = (id, classId) => ({ characterId: id, level: 30, inventory: {}, stats: { classId } });
    const accepts = roster => roster.every(state => Goals.decide(state, roster.filter(peer => peer !== state)).accept);
    const clerics = [member(1100, 15), member(1104, 15)], mixed = [member(1100, 15), member(1104, 1)];
    assert(accepts(clerics) && accepts(mixed), 'fixture: every member accepts its peers');
    assert.deepStrictEqual(Goals.formingMembers(clerics, null), [], 'a roster of healers only does not form');
    assert.strictEqual(Goals.formingMembers(mixed, null).length, 2, 'a healer and a fighter form');
    // A fighter that can buy its weapon bridge now leaves at its first stay (PartyStay): forming
    // does not take it, so no party is formed to dissolve.
    assert.deepStrictEqual(Goals.formingMembers(mixed, null,
        { bridgeReason: state => state.characterId === 1104 ? 'weapon_bridge' : null }), [],
    'a candidate leaving for its funded bridge is no join: the healer alone forms none');
    assert.strictEqual(builds, 0);
} finally { Object.assign(Economy, original); }

console.log('Bot background party composition checks passed');
