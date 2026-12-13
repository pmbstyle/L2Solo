'use strict';

const assert = require('assert');

require('../src/Global');

const DataCache = invoke('GameServer/DataCache');
const NpcTraits = invoke('GameServer/Npc/NpcTraits');
const C4ArmorSets = invoke('GameServer/Items/C4ArmorSets');
const C4ExtractableItems = invoke('GameServer/Items/C4ExtractableItems');
const NpcShopBuyLists = invoke('GameServer/World/Generics/NpcShopBuyLists');

DataCache.init();

const npcById = new Map(DataCache.npcs.map((n) => [Number(n.selfId), n]));
const rawNpcs = require('../data/Npcs/npcs.json');
const rawNpcById = new Map(rawNpcs.map((n) => [Number(n.selfId), n]));
const itemById = new Map(DataCache.items.map((i) => [Number(i.selfId), i]));
const rewardById = new Map(DataCache.npcRewards.map((r) => [Number(r.selfId), r]));

function effectiveDropChance(reward, itemId) {
    let total = 0;
    for (const group of reward.rewards || []) {
        const overall = Number(group.overall ?? 100);
        for (const item of group.items || []) {
            if (Number(item.selfId) === itemId) {
                total += (overall * Number(item.chance)) / 100;
            }
        }
    }
    return total;
}

function hasSpoil(reward, itemId) {
    return (reward.spoils || []).some((group) =>
        (group.items || []).some((item) => Number(item.selfId) === itemId));
}

// 1. Mismatched C4 NPC levels in data/Npcs/npcs.json
for (const [id, expectedLevel] of [
    [135, 40], [314, 42], [332, 29], [339, 22], [344, 25],
    [306, 40], [79, 30], [355, 15], [356, 25], [357, 22]
]) {
    assert.strictEqual(rawNpcById.get(id).template.level, expectedLevel,
        `npcs.json NPC ${id} must have C4 level ${expectedLevel}`);
    assert.strictEqual(npcById.get(id).template.level, expectedLevel,
        `loaded NPC ${id} must have C4 level ${expectedLevel}`);
}

// 2. Active legacy NPC combat stats, EXP, SP, and speeds
{
    const aracne = npcById.get(122);
    assert.strictEqual(aracne.vitals.maxHp, 2245.18);
    assert.strictEqual(aracne.stats.pAtk, 560.62);
    assert.strictEqual(aracne.stats.atkSpd, 278);
    assert.strictEqual(aracne.speed.run, 132);
    assert.strictEqual(aracne.rewards.exp, 1.212);
    assert.strictEqual(aracne.rewards.sp, 228);

    const skelKnight = npcById.get(178);
    assert.ok(skelKnight.vitals.maxHp > 60 && skelKnight.stats.pAtk > 9,
        'legacy Lv1 Skeleton Knight (178) must use C4 scaled stats');
    assert.ok(npcById.get(306).rewards.exp > 5.4, 'Gargoyle Lord Sirocco (306) must use C4 exp rate');
    assert.ok(npcById.get(315).rewards.exp > 5.4, 'Giant Wasteland Basilisk (315) must use C4 exp rate');
    assert.strictEqual(npcById.get(12056).base.int, 41, 'Core guard Dicor (12056) must use C4 INT=41');
}

// 3. C4 NPC templates (Heathen Camp, Imperial Tomb, Bloody Queen, Santa Trainee)
for (const [id, hp, sp] of [[1438, 866, 139], [1439, 887, 145], [1440, 907, 160], [1441, 927, 158], [1442, 946, 164]]) {
    const npc = npcById.get(id);
    assert.strictEqual(npc.vitals.maxHp, hp, `Heathen Camp ${id} maxHp must match 1/4x C4 value`);
    assert.strictEqual(npc.rewards.sp, sp, `Heathen Camp ${id} sp must match 1/4x C4 value`);
    assert.ok(npc.rewards.exp < 0.4, `Heathen Camp ${id} exp must not be 4x inflated`);
}
for (const id of [1798, 1799, 1800]) {
    assert.strictEqual(npcById.get(id).speed.run, 181, `Imperial Tomb ghost ${id} run speed must be 181`);
}
for (const id of [12079, 12080]) {
    assert.strictEqual(npcById.get(id).speed.run, 176, `Bloody Queen ${id} run speed must be 176`);
}
assert.strictEqual(npcById.get(12617).template.level, 70, 'Santa Trainee (12617) must be level 70');

// 4. Missing drops/spoils, item templates, and 5 restored drop chances
for (const itemId of [5014, 5015, 5154, 5269, 5284, 6395, 6396, 6397, 6398]) {
    assert.ok(itemById.has(itemId), `drop item ${itemId} must exist in DataCache.items`);
}
assert.strictEqual(itemById.get(5284).stats.pAtk, 38, 'Zweihander (5284) pAtk must be 38');
assert.strictEqual(itemById.get(5284).stats.crit, 80, 'Zweihander (5284) crit must be 80 per-mille');
assert.ok(hasSpoil(rewardById.get(1553), 6329), 'Trampled Man (1553) must spoil Phoenix Necklace recipe 6329');
assert.ok(hasSpoil(rewardById.get(1555), 6333), 'Slaughter Executioner (1555) must spoil Phoenix Ring recipe 6333');
assert.ok(hasSpoil(rewardById.get(1556), 6333), 'Slaughter Executioner (1556) must spoil Phoenix Ring recipe 6333');
for (const [npcId, itemId] of [
    [587, 6397], [591, 6395], [592, 6396], [593, 6398], [651, 5014], [651, 5015],
    [556, 5154], [557, 5154], [559, 5154], [602, 5154],
    [214, 5269], [216, 5269], [601, 5269], [769, 5269], [770, 5269],
    [352, 5284], [357, 5284], [1132, 5284],
    [12082, 57], [12082, 112], [12082, 1871], [12082, 1868], [12082, 1095]
]) {
    assert.ok(effectiveDropChance(rewardById.get(npcId), itemId) > 0,
        `NPC ${npcId} must drop item ${itemId}`);
}
for (const [npcId, itemId, expected] of [
    [10434, 6572, 14.13389],
    [941, 3013, 0.30724],
    [845, 3017, 0.33828],
    [810, 4159, 0.09653],
    [920, 1060, 9.54848]
]) {
    const actual = effectiveDropChance(rewardById.get(npcId), itemId);
    assert.ok(Math.abs(actual - expected) < 0.002,
        `NPC ${npcId} item ${itemId} drop chance ${actual} must match C4 ${expected}`);
}
// Positive control: sibling drop in 10434 group stays preserved after doubling 6572
assert.ok(Math.abs(effectiveDropChance(rewardById.get(10434), 948) - 66.2527) < 0.01,
    'sibling drop 948 on Bandit Leader Barda (10434) must stay at 66.2527%');

// 5. Legacy NPCs with empty C4 tables cleared in rewards.json
for (const emptyId of [65, 69, 71, 73, 94, 258, 262, 272, 273, 274, 12080]) {
    const row = rewardById.get(emptyId);
    assert.strictEqual(row.rewards.length, 0, `NPC ${emptyId} must have empty C4 drops`);
    assert.strictEqual(row.spoils.length, 0, `NPC ${emptyId} must have empty C4 spoils`);
}
assert.ok(rewardById.get(207).rewards.length > 0 && rewardById.get(207).spoils.length > 0,
    'positive control: Ol Mahum Guerilla (207) retains active C4 drops and spoils');

// 6. Raid boss spawns 24h-48h (129600 +/- 43200)
const raidSpawns = [
    ...require('../data/Npcs/Spawns/c4_low_level_raid_bosses.json'),
    ...require('../data/Npcs/Spawns/c4_raid_bosses.json')
].flatMap((area) => area.spawns || []);
const standardRaids = raidSpawns.filter((s) => s.selfId !== 10328);
assert.strictEqual(standardRaids.length, 178, 'expected 178 standard raid boss spawns');
for (const spawn of standardRaids) {
    assert.strictEqual(spawn.respawn, 129600, `raid boss ${spawn.selfId} respawn must be 129600 s`);
    assert.strictEqual(spawn.bias, 43200, `raid boss ${spawn.selfId} bias must be 43200 s`);
}
const hellmann = raidSpawns.find((s) => s.selfId === 10328);
assert.strictEqual(hellmann.respawn, 9000, 'positive control: night raid boss 10328 keeps 9000 s cycle');

// 7. NPC race & undead traits
for (const id of [10162, 10179, 10244, 10245, 10470, 10123, 10124, 10142, 10180, 10246, 10247, 10471]) {
    assert.strictEqual(npcById.get(id).traits.race, 'giant', `Giant boss/minion ${id} must have race giant`);
}
for (const id of [
    12192, 12193, 12194, 12195, 12196,
    12465, 12466, 12467, 12468, 12469, 12470, 12471, 12472,
    13179, 13180, 13181, 13182, 13183, 13184, 13185
]) {
    assert.strictEqual(NpcTraits.isUndead(npcById.get(id).traits), true,
        `Necromancer summon ${id} must be undead`);
}
for (const id of [12009, 12024, 12081, 12161, 12301, 12310, 5173, 5174, 5175, 5176, 5177]) {
    assert.strictEqual(NpcTraits.isUndead(npcById.get(id).traits), false,
        `non-undead NPC ${id} must not be marked undead`);
}

// 8. NPC vitals revMp / revHp scaling
const rawLowRaids = require('../data/Npcs/c4_low_level_raid_bosses.json');
const rawRaids = require('../data/Npcs/c4_raid_bosses.json');
const rawGrandBosses = require('../data/RaidBoss/c4_grand_bosses.json').npcs;
assert.strictEqual(rawLowRaids.find((r) => r.selfId === 10019).vitals.revMp, 9.99);
assert.strictEqual(rawRaids.find((r) => r.selfId === 10162).vitals.revMp, 17.98);
assert.strictEqual(rawGrandBosses.find((r) => r.selfId === 12001).vitals.revMp, 4.66);
assert.strictEqual(rawGrandBosses.find((r) => r.selfId === 12052).vitals.revMp, 3.33);
assert.strictEqual(rawGrandBosses.find((r) => r.selfId === 12169).vitals.revMp, 4.66);
for (const id of [12083, 12085, 12086, 12088]) {
    assert.strictEqual(npcById.get(id).vitals.revMp, 4.66, `MEN=80 mob ${id} revMp must be 4.66`);
}
for (const id of [12079, 12080]) {
    assert.strictEqual(npcById.get(id).vitals.revHp, 10.27);
    assert.strictEqual(npcById.get(id).vitals.revMp, 2.66);
}
assert.strictEqual(npcById.get(122).vitals.revHp, 8.69, 'legacy Aracne (122) revHp must be CON-scaled');

// 9. Item base prices and NPC 7834 Cursed Bone price
for (const [id, price] of [
    [5339, 154600], [5353, 154600], [5383, 35200], [5407, 35200], [5423, 206000], [5433, 52800],
    [5435, 540000], [5467, 540000], [6336, 52000], [6338, 39000], [6340, 26000],
    [727, 1000], [1074, 2000], [1075, 2000], [1374, 3000], [1375, 6000],
    [1370, 800], [1377, 800], [731, 0], [962, 0], [6569, 15000000]
]) {
    assert.strictEqual(itemById.get(id).template.price, price,
        `item ${id} base price must be ${price}`);
}
const cemaOffers = NpcShopBuyLists.rowsForNpc(7834);
const cursedBoneOffer = cemaOffers.find((row) => Number(row.selfId) === 2508);
assert.strictEqual(cursedBoneOffer.price, 300, 'NPC 7834 Cursed Bone (2508) buy price must be 300 (+25% over 240)');

// 10. Armors, jewelry mDef, Sealed Major Arcana Robe maxMp, and 4 pet armors
for (const [id, mDef] of [
    [858, 71], [889, 48], [920, 95],
    [862, 63], [893, 42], [924, 85],
    [871, 60], [902, 40], [933, 80]
]) {
    assert.strictEqual(itemById.get(id).stats.mDef, mDef, `jewelry ${id} mDef must be ${mDef}`);
}
assert.strictEqual(itemById.get(6684).stats.maxMp, 866, 'Sealed Major Arcana Robe (6684) maxMp must be 866');
for (const [id, def] of [[5172, 46], [5175, 54], [5183, 46], [5186, 54]]) {
    assert.strictEqual(itemById.get(id).stats.pDef, def, `pet armor ${id} pDef must be ${def}`);
    assert.strictEqual(itemById.get(id).stats.mDef, def, `pet armor ${id} mDef must be ${def}`);
}

// 11. Dark Crystal Robe Set cancelAdd -50
assert.strictEqual(C4ArmorSets.SET_SKILLS[3535].stats.cancelAdd, -50,
    'Dark Crystal Robe Set (3535) cancelAdd must be -50');

// 12. All 180 Henna dye prices
const hennaSymbols = require('../data/Henna/c4-henna.json').symbols;
assert.strictEqual(hennaSymbols.length, 180);
const hennaById = new Map(hennaSymbols.map((s) => [s.id, s]));
assert.strictEqual(hennaById.get(1).price, 37000);
assert.strictEqual(hennaById.get(13).price, 87000);
assert.strictEqual(hennaById.get(169).price, 628000);
assert.ok(hennaSymbols.every((s) => s.price >= 37000), 'all 180 dye fees must use C4 wear_fee scale');

// 13. 9 Rogue/Dagger class CP arrays
const classVitals = require('../data/Templates/class-vitals.json').classes;
for (const [cid, l1, l80] of [
    ['7', 32, 967.8], ['22', 35.6, 1079.44], ['35', 37.6, 1156],
    ['8', 32, 1135.24], ['93', 32, 1135.24],
    ['23', 35.6, 1270.8], ['101', 35.6, 1270.8],
    ['36', 37.6, 1347.36], ['108', 37.6, 1347.36]
]) {
    assert.strictEqual(classVitals[cid].cp[0], l1, `class ${cid} L1 CP must be ${l1}`);
    assert.strictEqual(classVitals[cid].cp[79], l80, `class ${cid} L80 CP must be ${l80}`);
}
assert.strictEqual(classVitals['0'].cp[0], 32, 'positive control: Human Fighter L1 CP unchanged');

// 14. High-grade recipe quests
const hgQuests = new Map(require('../data/Recipes/c4_high_grade_recipe_quests.json').map((q) => [q.quest, q]));
assert.deepStrictEqual(hgQuests.get(358).drops[0].chanceByMonster, { 672: 68, 673: 66 });
assert.deepStrictEqual(hgQuests.get(376).drops[0].chanceByMonster, { 647: 2, 648: 2, 649: 2, 650: 2 });
assert.deepStrictEqual(hgQuests.get(377).drops[0].chanceByMonster, { 654: 1.8, 656: 1.8, 657: 1.4, 658: 1.2 });
assert.strictEqual(hgQuests.get(617).drops[0].chanceByMonster['1390'], 69);
assert.strictEqual(hgQuests.get(617).drops[0].chanceByMonster['1656'], 56);
const q619Rates = hgQuests.get(619).drops[0].chanceByMonster;
assert.strictEqual(Object.keys(q619Rates).length, 121);
assert.strictEqual(q619Rates['1396'], 36);
assert.strictEqual(q619Rates['1397'], 39);
assert.strictEqual(q619Rates['1398'], 48);
assert.strictEqual(q619Rates['1432'], 156);
assert.strictEqual(q619Rates['12955'], 138);
assert.strictEqual(q619Rates['12957'], 100);
for (const qid of [621, 622]) {
    const outcomes = hgQuests.get(qid).exchanges[0].outcomes;
    assert.strictEqual(outcomes.reduce((s, o) => s + o.chance, 0), 100);
    assert.strictEqual(outcomes.find((o) => o.items?.[0]?.selfId === 6849).chance, 8);
    assert.strictEqual(outcomes.find((o) => o.items?.[0]?.selfId === 6847).chance, 8);
    assert.strictEqual(outcomes.find((o) => o.items?.[0]?.selfId === 6851).chance, 4);
    assert.strictEqual(outcomes.find((o) => o.items?.[0]?.selfId === 734).chance, 80);
}

// 15. Non-fishing extractable containers
const box7631 = C4ExtractableItems.resolve(7631);
assert.deepStrictEqual(box7631.products.find((p) => p.selfId === 57), { selfId: 57, amount: 93000, chance: 20 });
const box7630 = C4ExtractableItems.resolve(7630);
assert.deepStrictEqual(box7630.products.find((p) => p.selfId === 57), { selfId: 57, amount: 292000, chance: 15 });
assert.strictEqual(box7630.products.find((p) => p.selfId === 6703).chance, 8.5);
const scroll5944 = C4ExtractableItems.resolve(5944);
assert.strictEqual(scroll5944.products.find((p) => p.selfId === 5942).chance, 25);
assert.strictEqual(scroll5944.products.find((p) => p.selfId === 5943).chance, 25);
assert.strictEqual(scroll5944.products.find((p) => p.selfId === 5922).chance, 2.5);
assert.strictEqual(C4ExtractableItems.resolve(5967).products.find((p) => p.selfId === 5984).chance, 6.6);
assert.strictEqual(C4ExtractableItems.resolve(5968).products.find((p) => p.selfId === 5990).chance, 14.33);
assert.strictEqual(C4ExtractableItems.resolve(5969).products.find((p) => p.selfId === 5989).chance, 21.6);
assert.strictEqual(Object.keys(C4ExtractableItems.loadExtractableItems()).length, 246);

console.log('C4 economy and NPC data integrity checks passed');
