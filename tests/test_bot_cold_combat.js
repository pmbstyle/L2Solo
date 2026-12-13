const assert = require('assert');

require('../src/Global');
// This file checks developer telemetry as well as combat.
options.default.BotPopulation.developerDiagnostics = true;

const DataCache = invoke('GameServer/DataCache');
const ColdCombatProfile = invoke('GameServer/Bot/Population/ColdCombatProfile');
// Combat fixtures explicitly own their authored ranks; eligibility alone is not learning.
const learnedKit = (classId, level) => ColdCombatProfile.legacySnapshot({ level, stats: { classId } },
    ColdCombatProfile.skillRecordsFromTree(classId, level));
const BackgroundResolver = invoke('GameServer/Bot/Population/BackgroundResolver');
const BackgroundPartyResolver = invoke('GameServer/Bot/Population/BackgroundPartyResolver');
const BackgroundDropResolver = invoke('GameServer/Bot/Population/BackgroundDropResolver');
const Npc = invoke('GameServer/Npc/Npc');
const ProgressionRates = invoke('GameServer/ProgressionRates');
const PartyRewardMath = invoke('GameServer/Actor/PartyRewardMath');
const PopulationMetrics = invoke('GameServer/Bot/Population/PopulationMetrics');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');

DataCache.init();

const necromancerSummonNpcIds = [
    12465, 12466, 12467, 12468, 12469,
    12470, 12471, 12472,
    13179, 13180, 13181, 13182, 13183, 13184, 13185
];
for (const npcId of necromancerSummonNpcIds) {
    const npc = DataCache.npcs.find((candidate) => Number(candidate.selfId) === npcId);
    assert(npc, `Necromancer summon NPC ${npcId} must be present in the datapack`);
    assert.strictEqual(npc.template.kind, 'Summon', `Necromancer summon NPC ${npcId} must be a summon template`);
    assert(npc.stats.pAtk > 0 && npc.vitals.maxHp > 0, `Necromancer summon NPC ${npcId} must have combat stats`);
}

const timestamp = 1_750_000_000_000;
const fighter = {
    characterId: 901,
    name: 'ColdFighter',
    level: 12,
    activity: 'hunting',
    vitals: { hp: 500, maxHp: 500, mp: 200, maxMp: 200 },
    stats: {
        classId: 0,
        coldCombat: {
            version: 1,
            classId: 0,
            base: { str: 40, dex: 30, con: 43, int: 21, wit: 11, men: 25 },
            equipment: { weaponKind: 'Weapon.Sword', pAtk: 80, pAtkRnd: 10, mAtk: 40, atkSpd: 379, critical: 80, accur: 0, pDef: 120, mDef: 50, evasion: 0, bonusMp: 0, shieldPDef: 0 },
            charges: 2,
            chargeExpiresAt: timestamp + 600000,
            effects: [{ key: 'might', id: 1, type: 'buff', expiresAt: timestamp + 60000, stats: { pAtkMul: 2 } }],
            skills: [{ selfId: 3, level: 4, passive: false, spell: false, power: 51, mp: 7, hitTime: 0, reuse: 2000 }]
        }
    },
    inventory: {},
    party: { role: 'dps' }
};

const buffed = ColdCombatProfile.fightProfile(fighter, timestamp);
const expired = ColdCombatProfile.fightProfile(fighter, timestamp + 60001);
assert(buffed.pAtk > expired.pAtk, 'an active persisted buff must affect cold combat and expire by its real deadline');
// The kit profile (profileFor) is the bot's unbuffed day numbers: a copy
// with other buffs or another time reads the same numbers; the fight profile
// applies the buffs; a change of the kit, even in place, gives new numbers;
// a what-if kit under the bot's id answers for itself only.
{
    const numbers = profile => [profile.maxHp, profile.maxMp, profile.maxCp, profile.pAtk, profile.pDef, profile.mAtk, profile.atkSpd];
    const unbuffed = structuredClone({ ...fighter, stats: { ...fighter.stats,
        coldCombat: { ...fighter.stats.coldCombat, effects: [] } } });
    const kit = numbers(ColdCombatProfile.profileFor(fighter, timestamp));
    assert.deepStrictEqual(numbers(ColdCombatProfile.profileFor(unbuffed, timestamp + 60001)), kit,
        'buffs and the clock do not change the kit profile');
    assert.deepStrictEqual(numbers(ColdCombatProfile.fightProfile(unbuffed, timestamp)), kit,
        'without buffs the fight reads the kit numbers');
    assert(ColdCombatProfile.fightProfile(fighter, timestamp).pAtk > kit[3], 'the fight applies the active buff');
    const whatIf = ColdCombatProfile.profileFor({ ...unbuffed, level: 40 }, timestamp, { store: false });
    assert(whatIf.maxHp > kit[0], 'a what-if state gets its own numbers');
    assert.deepStrictEqual(numbers(ColdCombatProfile.profileFor(unbuffed, timestamp)), kit,
        'the bot keeps its own numbers after a what-if');
    unbuffed.level = 13;
    assert(ColdCombatProfile.profileFor(unbuffed, timestamp).maxHp > kit[0], 'a level-up in place gives new numbers');
}
// Sources can be reused within one profile calculation, but never across
// changes to skill levels, equipment requirements or effect deadlines.
const SkillRules = invoke('GameServer/Skills/C4SkillRules');
const originalResolve = SkillRules.resolve;
let passiveResolves = 0;
SkillRules.resolve = skill => {
    if (skill.selfId === 900001 || skill.selfId === 900002) {
        passiveResolves++;
        return {
            requires: { weaponKinds: [skill.selfId === 900001 ? 'Weapon.Sword' : 'Weapon.Blunt'] },
            stats: { pAtkAdd: skill.selfId === 900001 ? skill.level * 7 : 500 }
        };
    }
    return originalResolve(skill);
};
try {
    const mutable = structuredClone(fighter);
    mutable.stats.coldCombat.skills.push(
        { selfId: 900001, level: 1, passive: true },
        { selfId: 900002, level: 1, passive: true }
    );
    const first = ColdCombatProfile.fightProfile(mutable, timestamp);
    assert.strictEqual(first.pAtk, buffed.pAtk + 7, 'only the sword passive may apply');
    assert.strictEqual(passiveResolves, 2, 'each passive must be resolved once per full profile, not once per stat');
    mutable.stats.coldCombat.skills[1].level = 2;
    const upgraded = ColdCombatProfile.fightProfile(mutable, timestamp);
    assert.strictEqual(upgraded.pAtk, first.pAtk + 7, 'an in-place skill upgrade must affect the next calculation');
    mutable.stats.coldCombat.equipment.weaponKind = 'Weapon.Blunt';
    const swapped = ColdCombatProfile.fightProfile(mutable, timestamp);
    assert.strictEqual(swapped.pAtk, buffed.pAtk + 500, 'equipment requirements must be re-evaluated');
    const elapsed = ColdCombatProfile.fightProfile(mutable, timestamp + 60001);
    assert.strictEqual(elapsed.pAtk, expired.pAtk + 500, 'effect expiration must be re-evaluated');
    mutable.stats.coldCombat.effects[0].stats.pAtkAdd = 11;
    const changedEffect = ColdCombatProfile.fightProfile(mutable, timestamp);
    assert.strictEqual(changedEffect.pAtk, swapped.pAtk + 11, 'in-place effect edits must remain observable');
    changedEffect.effects[0].stats.pAtkAdd = 19;
    assert.strictEqual(ColdCombatProfile.statAdd(changedEffect, 'pAtkAdd', timestamp), 519,
        'public stat queries must use current effects rather than retaining profile-build sources');
} finally {
    SkillRules.resolve = originalResolve;
}
assert.strictEqual(ColdCombatProfile.offensiveSkills(buffed).length, 1, 'the profile must retain compatible learned combat skills');
const legacyBuffed = ColdCombatProfile.fightProfile({
    ...fighter,
    stats: { ...fighter.stats, coldCombat: { ...fighter.stats.coldCombat, effects: [{ key: 'might', id: 1068, type: 'buff', expiresAt: timestamp + 60000, stats: {} }] } }
}, timestamp);
assert(legacyBuffed.pAtk > expired.pAtk, 'legacy catalog buffs with an empty effect payload must retain their C4 stat bonus');
const persistedSkills = ColdCombatProfile.skillSnapshotsFromRecords([
    { selfId: 3, level: 4, passive: false },
    { selfId: 999999, level: 1, passive: false }
]);
assert.deepStrictEqual(persistedSkills.map((skill) => [skill.selfId, skill.level]), [[3, 4]], 'legacy migration must use persisted skill rows and ignore only unknown datapack entries');
const migratedSnapshot = ColdCombatProfile.legacySnapshot(fighter, [{ selfId: 3, level: 4 }], timestamp);
assert.strictEqual(migratedSnapshot.skills[0].level, 4, 'legacy snapshot must preserve the stored skill level');
assert.strictEqual(migratedSnapshot.skillSource, 'database', 'legacy snapshot must prevent a later fallback from replacing persisted skills');
assert.strictEqual(migratedSnapshot.version, ColdCombatProfile.PROFILE_VERSION, 'a database snapshot must record the current completeness contract');

function musicSkill(selfId) {
    return { selfId, level: 1, passive: false, spell: false, power: 0, mp: 60, hp: 0, hitTime: 1000, reuse: 0, buffTime: 120000 };
}

const singer = {
    ...fighter,
    characterId: 904,
    name: 'ColdSinger',
    level: 75,
    vitals: { hp: 1000, maxHp: 1000, mp: 1000, maxMp: 1000 },
    party: { role: 'buffer' },
    stats: {
        ...fighter.stats,
        classId: 21,
        coldCombat: {
            ...fighter.stats.coldCombat,
            classId: 21,
            effects: [],
            skills: [musicSkill(264), musicSkill(265)]
        }
    }
};
const singerProfile = ColdCombatProfile.profileFor(singer, timestamp);
assert.deepStrictEqual(ColdCombatProfile.partyMusicSkills(singerProfile).map((skill) => skill.selfId), [264, 265],
    'a cold Swordsinger must retain learned songs as party music skills');
assert.strictEqual(ColdCombatProfile.partyMusicMpCost(singerProfile, musicSkill(264), timestamp), 60,
    'the first cold song must use its base MP cost');
const firstSong = ColdCombatProfile.partyMusicEffect(musicSkill(264), timestamp);
assert.strictEqual(ColdCombatProfile.partyMusicMpCost({ ...singerProfile, effects: [firstSong] }, musicSkill(265), timestamp), 90,
    'cold song MP cost must include the native next-dance surcharge');

const dancer = {
    ...singer,
    characterId: 905,
    name: 'ColdDancer',
    stats: {
        ...singer.stats,
        classId: 34,
        coldCombat: {
            ...singer.stats.coldCombat,
            classId: 34,
            equipment: { ...singer.stats.coldCombat.equipment, weaponKind: 'Weapon.Dual' },
            effects: [],
            skills: [musicSkill(271), musicSkill(272)]
        }
    }
};
const dancerProfile = ColdCombatProfile.profileFor(dancer, timestamp);
assert.deepStrictEqual(ColdCombatProfile.partyMusicSkills(dancerProfile).map((skill) => skill.selfId), [271, 272],
    'a cold Bladedancer with dual swords must retain learned dances');
assert.strictEqual(ColdCombatProfile.partyMusicSkills(ColdCombatProfile.profileFor({
    ...dancer,
    stats: {
        ...dancer.stats,
        coldCombat: { ...dancer.stats.coldCombat, equipment: { ...dancer.stats.coldCombat.equipment, weaponKind: 'Weapon.Sword' } }
    }
}, timestamp)).length, 0, 'cold dances must preserve the dual-sword requirement');

const coldFatalProfile = { ...buffed, maxHp: 1000 };
const coldFatal = { selfId: 314, level: 1, power: 2908 };
assert.strictEqual(BackgroundResolver.effectiveSkillPower(coldFatalProfile, coldFatal, 1000), 0,
    'cold combat should score Fatal Counter with zero skill power at full HP');
assert.strictEqual(BackgroundResolver.effectiveSkillPower(coldFatalProfile, coldFatal, 500), 5089,
    'cold combat should scale Fatal Counter from the current missing-HP ratio');

const changedGear = ColdCombatProfile.profileFor({
    ...fighter,
    inventory: { '1': { selfId: 1, equipped: true } },
    stats: { ...fighter.stats, coldCombat: { ...fighter.stats.coldCombat, equipment: { ...fighter.stats.coldCombat.equipment, pAtk: 1 } } }
}, timestamp);
assert.strictEqual(changedGear.equipment.pAtk, 8, 'cold inventory equipment must override a stale hot snapshot after a market or craft upgrade');
const staleUnequippedSlots = ColdCombatProfile.profileFor({
    ...fighter,
    inventory: { '1': { selfId: 1, amount: 1, equipped: false, equippedSlots: [7] } },
    stats: { ...fighter.stats, coldCombat: { ...fighter.stats.coldCombat, equipment: { ...fighter.stats.coldCombat.equipment, pAtk: 777 } } }
}, timestamp);
assert.strictEqual(staleUnequippedSlots.equipment.pAtk, 777,
    'stale equippedSlots on an unequipped row must not override the authoritative combat snapshot');

const spot = {
    id: 'gremlin_field',
    name: 'Gremlin field',
    avgLevel: 1,
    // Dense enough that the walk to a mob (T106) fits a short round.
    density: 30,
    npcSelfIds: [1],
    rewards: { exp: 10, sp: 2, adenaMin: 1, adenaMax: 1 },
    // Deliberately contradictory placeholders: the resolver must take the
    // real NPC profile from the datapack when npcSelfIds are available.
    mob: { hp: 1, damage: 9999 }
};
const mixedSpot = {
    ...spot,
    npcEntries: [{ selfId: 1, count: 1 }, { selfId: 12, count: 1 }],
    npcSelfIds: [1, 12]
};

const strongTypeSamples = new Map([
    [646, 2], [653, 3], [623, 4], [629, 5], [5165, 9], [377, 0.5]
]);
for (const [npcId, expectedMultiplier] of strongTypeSamples) {
    const template = DataCache.npcs.find((candidate) => Number(candidate.selfId) === npcId);
    const hotNpc = new Npc(8800000 + npcId, {
        ...utils.crushOb(template), locX: 0, locY: 0, locZ: 0, head: 0
    });
    const coldNpc = ColdCombatProfile.npcCombatStats(template);
    assert.strictEqual(coldNpc.maxHp, hotNpc.fetchMaxHp(),
        `cold NPC ${npcId} must retain its x${expectedMultiplier} hot-runtime HP`);
    assert.strictEqual(coldNpc.maxHp, Math.round(template.vitals.maxHp * expectedMultiplier));
}

const gigantTemplate = DataCache.npcs.find((candidate) => Number(candidate.selfId) === 1187);
const hotGigant = new Npc(8811187, {
    ...utils.crushOb(gigantTemplate), locX: -47000, locY: 215000, locZ: -5080, head: 0
});
const coldGigant = ColdCombatProfile.npcCombatStats(gigantTemplate);
assert.strictEqual(coldGigant.maxHp, 2300, 'Gigant Slave must enter cold combat with its full x4 HP');
assert.strictEqual(coldGigant.accur, hotGigant.fetchCollectiveAccur(), 'cold NPC accuracy must use the hot DEX/level formula');
assert.strictEqual(coldGigant.evasion, hotGigant.fetchCollectiveEvasion(), 'cold NPC evasion must use the hot DEX/level formula');
assert.strictEqual(coldGigant.vulnerabilities.darkVuln, 1.2, 'cold combat must retain NPC passive vulnerabilities');

assert(ColdCombatProfile.summonSkills(ColdCombatProfile.profileFor({
    ...fighter,
    level: 40,
    stats: { classId: 14, coldCombat: learnedKit(14, 40) },
    inventory: { 1459: { selfId: 1459, amount: 100 } }
}, timestamp)).some((skill) => skill.selfId === 1276), 'cold profiles must retain a learned servitor summon');
const class14SkillIds = new Set(ColdCombatProfile.skillRecordsFromTree(14, 40).map((skill) => skill.selfId));
for (const ancestorClassId of [10, 11]) {
    for (const skill of ColdCombatProfile.skillRecordsFromTree(ancestorClassId, 40)) {
        assert(class14SkillIds.has(skill.selfId),
            `a second-class cold profile must inherit skill ${skill.selfId} from class ${ancestorClassId}`);
    }
}

const coldSummoner = {
    ...fighter,
    characterId: 905,
    name: 'ColdSummoner',
    level: 40,
    vitals: { hp: 3000, maxHp: 3000, mp: 2500, maxMp: 2500 },
    inventory: {},
    stats: { ...fighter.stats, classId: 14, role: 'mage', coldCombat: learnedKit(14, 40) },
    party: { role: 'mage' }
};
const coldSummonerResult = BackgroundResolver.resolveSolo({
    state: coldSummoner,
    spot: { ...spot, npcSelfIds: [], mob: { hp: 100000, damage: 1 } },
    // T106: the shortest hunt cycle; the Warlock buffs itself and walks first.
    elapsedMs: 30000,
    timestamp,
    rng: () => 0.1
});
assert(coldSummonerResult.debug.summonUses > 0, 'cold summoner combat must cast its servitor before attacking');
assert(!coldSummonerResult.patch.inventory?.[1459], 'cold bot summoning must not require or consume crystals');
assert(coldSummonerResult.patch.stats.coldCombat.summon?.active, 'the cold summon must survive in the persisted combat state');
const coldSummonerRound = invoke('GameServer/Bot/AI/BotHuntEfficiency').recordRound(coldSummoner, coldSummonerResult,
    { exp: coldSummonerResult.materialize.exp, timestamp });
assert(coldSummonerRound.huntEfficiency.some(sample => sample.cycleMs === coldSummonerResult.nextResolveAt - timestamp
    && sample.source === 'cold_round'), 'actual cold resolution records the time until its next round for later hunt planning');
assert(coldSummonerResult.patch.stats.coldCombat.summon.pAtk >= 342,
    'cold Kai the Cat must use the sourced NPC attack instead of the owner-scaled fallback');

const coldNecromancerProfile = ColdCombatProfile.profileFor({
    classId: 13,
    level: 40,
    stats: { classId: 13 }
}, timestamp);
assert.strictEqual(BotRoles.isNecromancer(13), true, 'Necromancer must be recognized as a corpse-summoning class');
assert.strictEqual(BotRoles.isNecromancer(95), true, 'Soultaker must inherit the Necromancer corpse-summoning role');
const coldGladiatorProfile = ColdCombatProfile.profileFor({ classId: 2, level: 40, stats: { classId: 2 } }, timestamp);
assert(coldNecromancerProfile.maxMp > 1.3 * coldGladiatorProfile.maxMp, 'cold Necromancer profiles must read the mystic class template MP');
assert(ColdCombatProfile.corpseSummonSkills(coldNecromancerProfile).some((skill) => skill.selfId === 1154),
    'cold Necromancer profiles must retain corpse-target servitor skills');
const coldNecromancer = {
    ...coldSummoner,
    characterId: 907,
    name: 'ColdNecromancer',
    level: 40,
    vitals: { hp: 3000, maxHp: 3000, mp: 2500, maxMp: 2500 },
    stats: { ...coldSummoner.stats, classId: 13, role: 'mage', coldCombat: learnedKit(13, 40) },
    party: { role: 'mage' }
};
const coldNecromancerResult = BackgroundResolver.resolveSolo({
    state: coldNecromancer,
    spot: { ...spot, npcSelfIds: [], mob: { hp: 1, damage: 1 } },
    // T106: the shortest hunt cycle; the Necromancer buffs itself and walks first.
    elapsedMs: 30000,
    timestamp,
    rng: () => 0.1
});
assert(coldNecromancerResult.debug.summonUses > 0,
    'cold Necromancer combat must summon after its first mob leaves a corpse');
assert(coldNecromancerResult.patch.stats.coldCombat.summon?.active,
    'cold Necromancer combat must persist the raised servitor');
assert(!coldNecromancerResult.patch.inventory?.[1459],
    'cold Necromancer summoning must not require or consume crystals');

const highLevelNecromancer = {
    ...coldNecromancer,
    characterId: 908,
    level: 64,
    vitals: { hp: 4000, maxHp: 4000, mp: 3500, maxMp: 3500 },
    stats: { ...coldNecromancer.stats, coldCombat: learnedKit(13, 64) }
};
const highLevelNecromancerResult = BackgroundResolver.resolveSolo({
    state: highLevelNecromancer,
    spot: { ...spot, npcSelfIds: [], mob: { hp: 1, damage: 1 } },
    elapsedMs: 12000,
    timestamp,
    rng: () => 0.1
});
assert.strictEqual(highLevelNecromancerResult.patch.stats.coldCombat.summon?.npcId, 13181,
    'a level 64 Necromancer must resolve Summon Cursed Man to its level 3 NPC template');
assert.strictEqual(highLevelNecromancerResult.patch.stats.coldCombat.summon?.pAtk, 1459,
    'cold Necromancer summons must use the sourced NPC attack value');

// Without its pet heal: the summoner would heal the pet between fights
// (PetHealRule), and this checks the refresh alone keeps the pet's HP.
const PetHealRule = invoke('GameServer/Bot/AI/PetHealRule');
const persistedWeakKai = {
    ...coldSummoner,
    characterId: 906,
    stats: {
        ...coldSummoner.stats,
        coldCombat: {
            ...coldSummoner.stats.coldCombat,
            skills: (coldSummoner.stats.coldCombat.skills || []).filter(skill => !PetHealRule.isPetHeal(skill)),
            summon: {
                active: true,
                skillId: 1276,
                npcId: 12477,
                pAtk: 61,
                maxHp: 84,
                hp: 42,
                expiresAt: timestamp + 600000
            }
        }
    }
};
const persistedWeakKaiResult = BackgroundResolver.resolveSolo({
    state: persistedWeakKai,
    spot: { ...spot, npcSelfIds: [], mob: { hp: 100000, damage: 1 } },
    elapsedMs: 12000,
    timestamp,
    rng: () => 0.1
});
assert(persistedWeakKaiResult.patch.stats.coldCombat.summon.pAtk >= 342,
    'an already active persisted Kai must refresh stale fallback combat stats');
// The round's regeneration aside (petRegen): the refresh does not fill the pet.
const refreshedKai = persistedWeakKaiResult.patch.stats.coldCombat.summon;
assert(refreshedKai.hp >= 42 && refreshedKai.hp < refreshedKai.maxHp, 'refreshing persisted summon stats must preserve current summon HP');
const raidMixedSpot = {
    ...spot,
    npcEntries: [
        { selfId: 10001, count: 100 },
        { selfId: 10002, count: 100 },
        { selfId: 1, count: 1 }
    ],
    npcSelfIds: [10001, 10002, 1]
};
assert.strictEqual(
    ColdCombatProfile.npcForSpot(raidMixedSpot, () => 0).selfId,
    1,
    'cold combat must exclude both raid bosses and their minion templates from encounters'
);
assert.strictEqual(
    ColdCombatProfile.npcForSpot({ ...spot, npcEntries: [{ selfId: 10001, count: 1 }, { selfId: 10002, count: 1 }] }),
    null,
    'a raid-only cold spot must not produce a simulated fight'
);
const siegeMixedSpot = {
    ...spot,
    npcEntries: [{ selfId: 12114, count: 100 }, { selfId: 1, count: 1 }],
    npcSelfIds: [12114, 1]
};
assert.strictEqual(
    ColdCombatProfile.npcForSpot(siegeMixedSpot, () => 0).selfId,
    1,
    'cold combat must exclude castle guards even when they dominate the sector'
);
assert.strictEqual(
    ColdCombatProfile.npcForSpot({ ...spot, npcEntries: [{ selfId: 12114, count: 1 }] }),
    null,
    'a castle-guard-only cold spot must not produce a simulated fight'
);
assert.strictEqual(
    ColdCombatProfile.npcForSpot({ ...spot, npcEntries: [{ selfId: 12161, count: 1 }] }),
    null,
    'a misclassified castle gatekeeper must not produce a simulated fight'
);
assert.strictEqual(
    ColdCombatProfile.npcForSpot(mixedSpot, () => 0.9, { preferredNpcId: 1 }).selfId,
    1,
    'a direct-drop plan must prefer its intended NPC when the encounter is not interrupted'
);
assert.strictEqual(
    ColdCombatProfile.npcForSpot(mixedSpot, () => 0, { preferredNpcId: 1 }).selfId,
    12,
    'a hostile NPC in the same spot must still be able to interrupt focused farming'
);
// T123: a kill draw weighs the mobs an entry gives per hour (its production:
// a night spawn only by night), not its spawn count.
{
    const entries = [{ selfId: 1, count: 10, production: 1 }, { selfId: 12, count: 10, production: 3 }];
    assert.strictEqual(ColdCombatProfile.npcForSpot({ ...spot, npcEntries: entries }, () => 0.3).selfId, 12,
        'a draw past the first quarter takes the entry that gives three of four mobs');
    assert.deepStrictEqual(ColdCombatProfile.killChances(ColdCombatProfile.killDraw(entries, entries)).map(row => row.chance), [0.25, 0.75]);
}
const focusedLoot = BackgroundDropResolver.rollForFight({
    spot: mixedSpot,
    killerLevel: fighter.level,
    npcSelfId: 1,
    maxItems: 4,
    rng: () => 0
});
assert(focusedLoot.length > 0 && focusedLoot.every((item) => item.sourceMobLevel === 1), 'focused farming must roll the killed target NPC loot table');
const interruptedLoot = BackgroundDropResolver.rollForFight({
    spot: mixedSpot,
    killerLevel: fighter.level,
    npcSelfId: 12,
    maxItems: 4,
    rng: () => 0
});
assert(interruptedLoot.length > 0 && interruptedLoot.every((item) => item.sourceMobLevel === 16), 'an aggressive interruption must roll the interrupting NPC loot table');

const gigantSpot = {
    ...spot,
    id: 'necropolis_gigant_slave',
    name: 'Gigant Slave chamber',
    avgLevel: 21,
    density: 1,
    npcEntries: [{ selfId: 1187, count: 1 }],
    npcSelfIds: [1187],
    npcNames: ['Gigant Slave'],
    rewards: { exp: 1, sp: 1, adenaMin: 9999, adenaMax: 9999 }
};
const gigantProgression = BackgroundDropResolver.progressionForFight({ spot: gigantSpot, npcSelfId: 1187, rng: () => 0 });
assert.deepStrictEqual(
    { exact: gigantProgression.exact, exp: Math.round(gigantProgression.exp), sp: gigantProgression.sp },
    { exact: true, exp: 2376, sp: 108 },
    'cold rewards must use the defeated NPC progression instead of the synthetic spot average'
);
assert.strictEqual(
    BackgroundDropResolver.rollAdenaForFight({ spot: gigantSpot, killerLevel: 21, npcSelfId: 1187, rng: () => 0 }),
    0,
    'a monster without an Adena group must not create synthetic cold Adena'
);
const gigantLoot = BackgroundDropResolver.rollForFight({
    spot: gigantSpot, killerLevel: 21, npcSelfId: 1187, rng: () => 0
});
assert(gigantLoot.some((item) => item.selfId === 6360), 'cold loot must retain the later Blue Seal Stone group');
assert(gigantLoot.some((item) => item.selfId === 6362), 'cold loot must retain the later Red Seal Stone group');

const strongColdHunter = {
    ...fighter,
    characterId: 919,
    name: 'StrongColdHunter',
    level: 30,
    vitals: { hp: 10000, maxHp: 10000, mp: 1000, maxMp: 1000 },
    stats: {
        ...fighter.stats,
        coldCombat: {
            ...fighter.stats.coldCombat,
            effects: [],
            skills: [],
            equipment: {
                ...fighter.stats.coldCombat.equipment,
                pAtk: 5000,
                pDef: 2000,
                mDef: 2000,
                critical: 0
            }
        }
    }
};
const strongSoloResult = BackgroundResolver.resolveSolo({
    state: strongColdHunter,
    spot: gigantSpot,
    targetNpcId: 1187,
    elapsedMs: 12000,
    timestamp,
    rng: () => 0.1
});
assert.deepStrictEqual(strongSoloResult.debug.foughtNpcIds, [1187]);
// ARCH-NOTE: Keep the delivered shared C4 level-gap reward rule; this L30
// hunter kills an L21 mob, so four levels beyond the five-level allowance apply.
const expectedGapFactor = (5 / 6) ** 4;
assert.strictEqual(strongSoloResult.materialize.exp, Math.round(2376 * expectedGapFactor * ProgressionRates.profile().exp));
assert.strictEqual(strongSoloResult.materialize.sp, Math.round(108 * expectedGapFactor * ProgressionRates.profile().sp));
assert.strictEqual(strongSoloResult.materialize.adena, 0);

// T126: with no walk between mobs (a crowded spot) each kill still costs its
// killing action: the one-shot kills of a round fit in its time.
{
    const crowded = { ...gigantSpot, id: 'crowded_gigant_slave', spawnArea: 1, npcEntries: [{ selfId: 1187, count: 500 }] };
    const dense = BackgroundResolver.resolveSolo({ state: strongColdHunter, spot: crowded, targetNpcId: 1187, elapsedMs: 12000, timestamp,
        rng: () => 0.1 });
    const swingMs = ColdCombatProfile.normalAttackMs(ColdCombatProfile.fightProfile(strongColdHunter, timestamp));
    assert(dense.debug.wins >= 1 && dense.debug.wins <= Math.ceil(12000 / swingMs) + 1,
        `one-shot kills cost their swing: ${dense.debug.wins} kills of ${swingMs} ms in 12 s`);
}

// T126: with a walk between mobs a one-shot kill still costs its killing action on top.
{
    const sparse = { ...gigantSpot, id: 'sparse_gigant_slave', npcEntries: [{ selfId: 1187, count: 20 }] };
    const round = BackgroundResolver.resolveSolo({ state: strongColdHunter, spot: sparse, targetNpcId: 1187, elapsedMs: 60000, timestamp,
        rng: () => 0.1 });
    const swingMs = ColdCombatProfile.normalAttackMs(ColdCombatProfile.fightProfile(strongColdHunter, timestamp));
    assert(round.debug.wins >= 1 && round.debug.walkedMs > 0, `the round walks and kills (${round.debug.wins}, ${round.debug.walkedMs} ms)`);
    assert(round.debug.combatMs >= round.debug.walkedMs + round.debug.wins * swingMs,
        `each kill costs its walk and its swing: ${round.debug.combatMs} ms for ${round.debug.wins} kills, ${round.debug.walkedMs} ms walked`);
}

for (const restUntil of [timestamp - 600000, timestamp + 600000]) {
    const scheduled = BackgroundResolver.resolveSolo({
        state: { ...strongColdHunter, stats: { ...strongColdHunter.stats, restUntil } },
        spot: gigantSpot, targetNpcId: 1187, elapsedMs: 12000, timestamp, rng: () => 0.1
    });
    assert.strictEqual(scheduled.patch.activity, 'hunting');
    assert.strictEqual(scheduled.patch.stats.restUntil, null, 'a completed hunt must clear the previous recovery deadline');
    assert.strictEqual(scheduled.nextResolveAt, strongSoloResult.nextResolveAt, 'old recovery state must not cause a tight resolve loop');
    assert.deepStrictEqual(scheduled.materialize, strongSoloResult.materialize, 'scheduling must preserve XP/SP/Adena and drops');
    assert.deepStrictEqual(scheduled.debug, strongSoloResult.debug, 'scheduling must preserve combat actions');
    assert.deepStrictEqual(scheduled.patch.vitals, strongSoloResult.patch.vitals);
}
const injuredHunt = BackgroundResolver.resolveSolo({
    state: { ...strongColdHunter, vitals: { ...strongColdHunter.vitals, hp: 100 },
        stats: { ...strongColdHunter.stats, restUntil: timestamp - 1 } },
    spot: gigantSpot, targetNpcId: 1187, elapsedMs: 12000, timestamp, rng: () => 0.1
});
assert.strictEqual(injuredHunt.patch.activity, 'resting', 'an injured hunter still needs real recovery');
assert(injuredHunt.patch.stats.restUntil > timestamp, 'new recovery must replace an expired deadline');
assert.strictEqual(injuredHunt.nextResolveAt, injuredHunt.patch.stats.restUntil);
const fractionalStep = BackgroundResolver.resolveSolo({
    state: { ...strongColdHunter, vitals: { ...strongColdHunter.vitals, hp: 100 },
        stats: { ...strongColdHunter.stats, restUntil: timestamp - 1 } },
    spot: gigantSpot, targetNpcId: 1187, elapsedMs: 12000, timestamp: timestamp + 0.5, rng: () => 0.1
});
assert.strictEqual(fractionalStep.patch.activity, 'resting');
assert(Number.isSafeInteger(fractionalStep.patch.stats.restUntil), 'a post-fight rest deadline is whole milliseconds');

const strongPartyResult = BackgroundPartyResolver.resolve({
    party: { partyId: 'strong_type_party', cohesion: 1, risk: 0, roleCoverage: {}, stats: {} },
    members: [strongColdHunter, { ...strongColdHunter, characterId: 920, name: 'StrongColdHunterTwo' }],
    spot: gigantSpot,
    targetNpcId: 1187,
    elapsedMs: 12000,
    timestamp,
    rng: () => 0.1
});
const expectedPartyShares = PartyRewardMath.sharesForLevels([30, 30], 2376 * expectedGapFactor, 108 * expectedGapFactor);
assert.deepStrictEqual(
    strongPartyResult.memberResults.map((entry) => entry.result.materialize.exp),
    expectedPartyShares.map((share) => Math.round(share.exp * ProgressionRates.profile().exp)),
    'cold parties must use the same C4 bonus and squared-level reward split as hot parties'
);
assert(strongPartyResult.memberResults.every((entry) => entry.result.materialize.adena === 0));

// A party kills at its members' damage together (C4: why players party): over the
// same time on the same ground two damage dealers kill about twice what one kills
// alone, and a party round lives the time behind it as a solo round does.
{
    // Its clock two minutes back: the party round starts at its members' clocks.
    const hunter = { ...strongColdHunter, characterId: 930, timing: { ...(strongColdHunter.timing || {}), lastResolvedAt: timestamp - 120000 },
        stats: { ...strongColdHunter.stats, coldCombat: {
        ...strongColdHunter.stats.coldCombat, equipment: { ...strongColdHunter.stats.coldCombat.equipment, pAtk: 300 } } } };
    // Dense (a short walk), a mob of several blows that can hardly hurt them, no spawn production (no share).
    const ground = { ...gigantSpot, id: 'party_throughput', density: 5000 };
    const alone = BackgroundResolver.resolveSolo({ state: hunter, spot: ground, elapsedMs: 120000, timestamp, rng: () => 0.1 });
    const pair = BackgroundPartyResolver.resolve({ party: { partyId: 'throughput_pair', cohesion: 0.65, risk: 0, stats: {} },
        members: [hunter, { ...hunter, characterId: 931 }], spot: ground, elapsedMs: 120000, timestamp, rng: () => 0.1 });
    assert(alone.debug.wins >= 5, `the solo round kills several mobs (${alone.debug.wins})`);
    const ratio = pair.debug.wins / alone.debug.wins;
    assert(ratio > 1.6 && ratio < 2.4, `two damage dealers kill about twice one alone (${pair.debug.wins} vs ${alone.debug.wins})`);
}

// A party hunts the mobs it may fight, judged by its strength together: on ground that
// also spawns a level-80 monster two level-12 fighters do not take it, so they live
// and their kills, walk and share are those of the gremlins they can take.
{
    const ground = { ...spot, id: 'party_admitted', density: 30,
        npcEntries: [{ selfId: 1, count: 1, production: 3600 }, { selfId: 7917, count: 1, production: 3600 }], npcSelfIds: [1, 7917] };
    const pair = BackgroundPartyResolver.resolve({ party: { partyId: 'admitted_pair', cohesion: 0.65, risk: 0, stats: {} },
        members: [fighter, { ...fighter, characterId: 932 }], spot: ground, elapsedMs: 120000, timestamp, rng: () => 0.6 });
    assert(pair.debug.wins > 0, 'the pair hunts the gremlins');
    assert(pair.debug.defeatedNpcIds.every(id => id === 1), `the pair fights only what it may take (${pair.debug.defeatedNpcIds})`);
    assert.strictEqual(pair.debug.deaths, 0, 'no member meets the monster too strong for the party');
}

const result = BackgroundResolver.resolveSolo({ state: fighter, spot, elapsedMs: 12000, timestamp, rng: () => 0.1 });
assert(result.debug.combatActions > 0, 'cold combat must execute bounded combat actions');
const toughResult = BackgroundResolver.resolveSolo({ state: fighter, spot: { ...spot, npcSelfIds: [], mob: { hp: 100000, damage: 1 } },
    elapsedMs: 12000, timestamp, rng: () => 0.1 });
assert(toughResult.debug.skillUses > 0, 'a usable learned skill that pays its MP is cast during cold combat');
assert(toughResult.patch.stats.coldCombat.cooldowns[3] > timestamp, 'skill reuse must survive a cold resolve');
assert.strictEqual(result.patch.stats.coldCombat.charges, 2, 'unspent charges must survive a solo cold fight');
assert.strictEqual(result.patch.stats.coldCombat.chargeExpiresAt, timestamp + 600000, 'a cold fight must preserve the original charge deadline');
assert(result.patch.vitals.hp > 0, 'datapack Gremlin damage must be used instead of the synthetic spot damage');
const focusedResult = BackgroundResolver.resolveSolo({
    state: fighter,
    spot: mixedSpot,
    targetNpcId: 1,
    elapsedMs: 12000,
    timestamp,
    rng: () => 0.9
});
assert(focusedResult.debug.foughtNpcIds.length > 0 && focusedResult.debug.foughtNpcIds.every((selfId) => selfId === 1),
    'solo direct-drop farming must fight the requested NPC, not a random spot entry');

const musicSpot = { ...spot, npcSelfIds: [], mob: { hp: 100000, damage: 1 } };
// Level-75 solo actors must start ready; the old 1000-HP fixture represents
// an injured singer who now correctly rests before pulling another target.
const readyMusician = (state, profile) => ({ ...state, vitals: {
    hp: profile.maxHp, maxHp: profile.maxHp, mp: profile.maxMp, maxMp: profile.maxMp
} });
const singerResult = BackgroundResolver.resolveSolo({ state: readyMusician(singer, singerProfile), spot: musicSpot, elapsedMs: 12000, timestamp, rng: () => 0.1 });
// T100 MP price: alone, a song is sung only when it raises the singer's own
// damage enough to pay its MP. Song of Earth (264) and Song of Life (265)
// only defend; Dance of Warrior (271) adds P.Atk, Dance of Inspiration (272)
// only accuracy.
assert.strictEqual(singerResult.debug.musicUses, 0, 'a solo Swordsinger does not sing songs that add no damage');
const dancerResult = BackgroundResolver.resolveSolo({ state: readyMusician(dancer, dancerProfile), spot: musicSpot, elapsedMs: 12000, timestamp, rng: () => 0.1 });
assert.strictEqual(dancerResult.debug.musicUses, 1, 'a solo Bladedancer dances only the dance that pays');
assert.deepStrictEqual(dancerResult.patch.stats.coldCombat.effects.filter((effect) => [271, 272].includes(effect.id))
    .map((effect) => effect.id), [271], 'the paying solo dance persists on the dancer after the fight');

const injuredTank = {
    ...fighter,
    characterId: 902,
    vitals: { hp: 10, maxHp: 500, mp: 200, maxMp: 200 },
    party: { role: 'tank' },
    stats: { ...fighter.stats, coldCombat: { ...fighter.stats.coldCombat, equipment: { ...fighter.stats.coldCombat.equipment, pAtk: 1, critical: 0 } } }
};
const healer = {
    ...fighter,
    characterId: 903,
    party: { role: 'healer' },
    stats: {
        ...fighter.stats,
        coldCombat: {
            ...fighter.stats.coldCombat,
            skills: [{ selfId: 69, level: 1, passive: false, spell: true, power: 120, mp: 1, hitTime: 1000, reuse: 1000 }]
        }
    }
};
const partyFight = BackgroundResolver.resolvePartyFight({
    members: [injuredTank, healer],
    spot: { ...spot, npcSelfIds: [], mob: { hp: 10000, damage: 1 } },
    timestamp,
    rng: () => 0.1
});
assert(partyFight.debug.actions > 0, 'party cold combat must execute one shared NPC encounter');
assert(partyFight.members[1].heals > 0, 'a learned friendly heal must be applied to an injured party member');
{
    // Without a tank the mob hits the member with the most hate (its damage),
    // as the live hate table does, not a member rolled per swing.
    const weak = { ...fighter, characterId: 905, stats: { ...fighter.stats, coldCombat: { ...fighter.stats.coldCombat,
        effects: [], skills: [], equipment: { ...fighter.stats.coldCombat.equipment, pAtk: 1, critical: 0 } } } };
    const strong = { ...fighter, characterId: 904 };
    const noTankSpot = { ...spot, npcSelfIds: [], mob: { hp: 10000000, damage: 5 } };
    const noTankFight = BackgroundResolver.resolvePartyFight({ members: [weak, strong], spot: noTankSpot, timestamp, rng: () => 0.1 });
    const [weakAfter, strongAfter] = noTankFight.members;
    assert(strongAfter.vitals.hp < strongAfter.vitals.maxHp, 'the top damage dealer must draw the mob');
    assert.strictEqual(weakAfter.vitals.hp, weakAfter.vitals.maxHp, 'a member with less hate must not be hit');
    // The next slice of the same fight reads the hate it carried: a large
    // carried hate on the weak member outweighs the strong member's new damage.
    const nextSlice = BackgroundResolver.resolvePartyFight({
        members: [weak, strong], spot: noTankSpot, timestamp, rng: () => 0.1,
        encounter: { ...noTankFight.encounter, hate: { 905: 1e9 } }
    });
    assert(nextSlice.members[0].vitals.hp < nextSlice.members[0].vitals.maxHp, 'carried hate must hold the mob in the next slice');
    assert.strictEqual(nextSlice.members[1].vitals.hp, nextSlice.members[1].vitals.maxHp,
        'new damage below the carried hate must not take the mob');
}
const summonerPartyFight = BackgroundResolver.resolvePartyFight({
    members: [coldSummoner, fighter],
    spot: { ...spot, npcSelfIds: [], mob: { hp: 100000, damage: 1 } },
    timestamp,
    rng: () => 0.1
});
assert(summonerPartyFight.members[0].summonUses > 0, 'a summoner in a cold party must cast its servitor');
assert(summonerPartyFight.members[0].state.stats.coldCombat.summon?.active, 'party combat must persist the summoner servitor');
const necromancerPartyFight = BackgroundResolver.resolvePartyFight({
    members: [fighter, coldNecromancer],
    spot: { ...spot, npcSelfIds: [], mob: { hp: 1, damage: 1 } },
    timestamp,
    rng: () => 0.1
});
const necromancerPartyMember = necromancerPartyFight.members.find((member) => member.state.characterId === coldNecromancer.characterId);
assert(necromancerPartyMember?.summonUses > 0,
    'a Necromancer in a cold party must raise a servitor from the shared corpse');
assert(necromancerPartyMember?.state.stats.coldCombat.summon?.active,
    'a party Necromancer must persist the raised servitor');
const focusedPartyFight = BackgroundResolver.resolvePartyFight({
    members: [injuredTank, healer],
    spot: mixedSpot,
    targetNpcId: 1,
    timestamp,
    rng: () => 0.9
});
assert.strictEqual(focusedPartyFight.debug.mobSelfId, 1, 'party direct-drop farming must use the party target NPC');
assert.strictEqual(focusedPartyFight.members[0].charges, 2, 'unspent charges must survive a party cold fight');

const musicPartyFight = BackgroundResolver.resolvePartyFight({
    members: [singer, fighter],
    spot: musicSpot,
    timestamp,
    rng: () => 0.1
});
assert(musicPartyFight.debug.musicUses >= 2, 'cold party combat must cast the provider songs');
assert(musicPartyFight.members[0].profile.effects.some((effect) => effect.id === 264),
    'the cold song provider must receive its own party aura');
assert(musicPartyFight.members[1].profile.effects.some((effect) => effect.id === 264),
    'cold party songs must reach another party member');

const expiredChargeFight = BackgroundResolver.resolvePartyFight({
    members: [{
        ...fighter,
        stats: {
            ...fighter.stats,
            coldCombat: { ...fighter.stats.coldCombat, charges: 3, chargeExpiresAt: timestamp - 1 }
        }
    }],
    spot,
    timestamp,
    rng: () => 0.1
});
assert.strictEqual(expiredChargeFight.members[0].charges, 0, 'expired persisted charges must not reappear in cold combat');

const deathRecovery = BackgroundResolver.resolveSolo({
    state: {
        ...fighter,
        activity: 'dead',
        vitals: { ...fighter.vitals, hp: 0 },
        stats: {
            ...fighter.stats,
            coldCombat: { ...fighter.stats.coldCombat, summon: { active: true, skillId: 1276 } }
        }
    },
    spot,
    timestamp
});
assert.strictEqual(deathRecovery.patch.stats.coldCombat.charges, 0, 'cold death recovery should clear all charges');
assert.strictEqual(deathRecovery.patch.stats.coldCombat.chargeExpiresAt, null, 'cold death recovery should clear the charge deadline');
assert.strictEqual(deathRecovery.patch.stats.coldCombat.summon, null, 'cold death recovery should recall the persisted servitor');

const partyResult = BackgroundPartyResolver.resolve({
    party: { partyId: 'cold_combat_party', cohesion: 1, risk: 0, roleCoverage: { tank: 1, healer: 1 }, stats: {} },
    members: [injuredTank, healer],
    spot: { ...spot, npcSelfIds: [], mob: { hp: 10000, damage: 1 } },
    elapsedMs: 12000,
    timestamp,
    rng: () => 0.1
});
assert(partyResult.debug.combatActions > 0, 'the party lifecycle must use the cold action simulation');
assert(partyResult.debug.heals > 0, 'party support casts must be reflected in the persisted combat telemetry');
const summonerPartyResult = BackgroundPartyResolver.resolve({
    party: { partyId: 'cold_summon_party', cohesion: 1, risk: 0, roleCoverage: {}, stats: {} },
    members: [coldSummoner, fighter],
    spot: { ...spot, npcSelfIds: [], mob: { hp: 100000, damage: 1 } },
    elapsedMs: 12000,
    timestamp,
    rng: () => 0.1
});
assert(summonerPartyResult.debug.summonUses > 0, 'the party lifecycle must report cold summoner casts');
assert(!summonerPartyResult.memberResults[0].result.patch.inventory?.[1459],
    'the party lifecycle must not create or consume summon crystals');

const partyDeathResult = BackgroundPartyResolver.resolve({
    party: { partyId: 'cold_summon_death_party', cohesion: 1, risk: 0, roleCoverage: {}, stats: {} },
    members: [{
        ...coldSummoner,
        vitals: { hp: 1, maxHp: 3000, mp: 2500, maxMp: 2500 },
        stats: { ...coldSummoner.stats, coldCombat: { summon: { active: true, skillId: 1276 } } }
    }, fighter],
    spot: { ...spot, npcSelfIds: [], mob: { hp: 100000, damage: 100000 } },
    elapsedMs: 12000,
    timestamp,
    rng: () => 0.1
});
assert.strictEqual(partyDeathResult.memberResults[0].result.patch.activity, 'dead', 'a fatal party fight must mark the summoner dead');
assert.strictEqual(partyDeathResult.memberResults[0].result.patch.stats.coldCombat.summon, null,
    'a party summoner death must recall the persisted servitor');
const musicPartyResult = BackgroundPartyResolver.resolve({
    party: { partyId: 'cold_music_party', leaderId: singer.characterId, cohesion: 1, risk: 0, roleCoverage: {}, stats: {} },
    members: [singer, fighter],
    spot: musicSpot,
    elapsedMs: 12000,
    timestamp,
    rng: () => 0.1
});
assert(musicPartyResult.debug.musicUses >= 2, 'the cold party lifecycle must report song casts');
assert(musicPartyResult.memberResults[1].result.patch.stats.coldCombat.effects.some((effect) => effect.id === 264),
    'the cold party lifecycle must persist a song on the buffed member');
const focusedPartyResult = BackgroundPartyResolver.resolve({
    party: {
        partyId: 'focused_cold_combat_party',
        leaderId: healer.characterId,
        cohesion: 1,
        risk: 0,
        roleCoverage: { tank: 1, healer: 1 },
        stats: {}
    },
    members: [injuredTank, healer],
    spot: mixedSpot,
    targetNpcId: 1,
    elapsedMs: 12000,
    timestamp,
    rng: () => 0.9
});
assert.strictEqual(focusedPartyResult.debug.targetNpcId, 1, 'party aggregate telemetry must retain its focused NPC');
assert.deepStrictEqual(focusedPartyResult.debug.defeatedNpcIds, [1], 'party aggregate telemetry must retain the NPC actually defeated');
assert.strictEqual(focusedPartyResult.memberResults[0].result.debug.targetNpcId, 1, 'each party member must persist the shared target telemetry');
assert.deepStrictEqual(focusedPartyResult.memberResults[0].result.debug.defeatedNpcIds, [1], 'each party member must persist the shared defeated NPC telemetry');
assert.strictEqual(focusedPartyResult.memberResults[0].result.debug.populationTelemetryOwner, true, 'one stable party result must contribute the shared encounter to population totals');
assert.strictEqual(focusedPartyResult.memberResults[1].result.debug.populationTelemetryOwner, false, 'other party members must retain personal telemetry without duplicating encounter totals');

const coldRaidMob = {
    maxHp: 1300,
    raidBossMaxHp: 1000,
    raidMinionHp: 300,
    raidMinionPAtk: 300,
    raidMinionCount: 3
};
const coldController = {
    profile: { skills: [{ selfId: 1201, level: 1, passive: false, mp: 20 }] },
    vitals: { mp: 100 }
};
// T124: a controller holds its land chance of a minion (HitRules.effectLandChance), not a whole one.
const controlCapacity = BackgroundResolver.combat.coldRaidControlCapacity([coldController], coldRaidMob);
assert(controlCapacity > 0 && controlCapacity < 1,
    `a cold raid party must recognize one available root/sleep/stun controller by its land chance (${controlCapacity})`);
assert.deepStrictEqual(
    BackgroundResolver.combat.coldRaidMinionPressure(coldRaidMob, 1300, 1),
    { activeMinions: 3, uncontrolledMinions: 2, pAtk: 200 },
    'cold adds must pressure non-tanks only beyond the party control capacity'
);
assert.deepStrictEqual(
    BackgroundResolver.combat.coldRaidMinionPressure(coldRaidMob, 1100, 1),
    { activeMinions: 1, uncontrolledMinions: 0, pAtk: 0 },
    'focused add kills must reduce the active minion count one by one while control holds the remainder'
);
assert.deepStrictEqual(
    BackgroundResolver.combat.coldRaidMinionPressure(coldRaidMob, 1000, 0),
    { activeMinions: 0, uncontrolledMinions: 0, pAtk: 0 },
    'minion pressure must disappear before damage proceeds through the boss HP pool'
);

const raidInventory = ids => Object.fromEntries(ids.map(selfId => {
    const slot = DataCache.items.find(item => item.selfId === selfId).etc.slot;
    return [selfId, { selfId, slot, amount: 1, equipped: true, equippedCount: 1, equippedSlots: [slot] }];
}));
const reflectRaidMembers = [
    { characterId: 811201, level: 76, stats: { classId: 5, role: 'tank' },
        inventory: raidInventory([356, 2414, 2497]), vitals: { hp: 10000, mp: 0 } },
    { characterId: 811202, level: 76, stats: { classId: 0, role: 'damage' },
        inventory: raidInventory([374, 2418, 5771, 5783, 2498]), vitals: { hp: 10000, mp: 0 } }
];
const reflectRaid = (meleeShare, hp = 20000, raidMinionPAtk = 1100) => {
    const mob = {
        level: 76, maxHp: 20000, raidBossMaxHp: 10000, raidBossPAtk: 1, pAtk: 1, raidMinionHp: 10000,
        raidMinionCount: 2, raidMinionPAtk, raidMinionMeleeShare: meleeShare,
        pDef: 900, mDef: 900, accur: 999, evasion: 0, critical: 0, atkSpd: 60, weaponKind: 'Weapon.Sword'
    };
    const key = 'raid:minion-reflection';
    return BackgroundResolver.resolvePartyFight({
        members: reflectRaidMembers, spot: { id: key }, timestamp, rng: () => 0.5, sharedEncounter: true, encounterKey: key,
        encounter: { version: 1, key, at: timestamp, slices: 1, hp, mob, readyAt: { 811201: 16000, 811202: 16000 } }
    });
};
const bowRaid = reflectRaid(0), mixedRaid = reflectRaid(0.5), meleeRaid = reflectRaid(1);
const minionDamageTaken = raid => raid.members[1].vitals.maxHp - raid.members[1].vitals.hp;
assert.equal(minionDamageTaken(bowRaid), 200);
assert.equal(minionDamageTaken(meleeRaid), 190);
assert.equal(meleeRaid.debug.remainingHp, 19990);
assert.equal(bowRaid.debug.remainingHp, 20000, 'bow pressure cannot reflect');
assert(minionDamageTaken(meleeRaid) < minionDamageTaken(mixedRaid) && minionDamageTaken(mixedRaid) < minionDamageTaken(bowRaid));
assert.equal(20000 - mixedRaid.debug.remainingHp, 200 - minionDamageTaken(mixedRaid));
const lastMinion = reflectRaid(1, 10003, 22000);
assert.equal(lastMinion.debug.remainingHp, 10000, 'reflected overkill stops at the remaining minion HP');
assert.equal(lastMinion.debug.raidMinionPressure.activeMinions, 0);

const originalNpcForSpot = ColdCombatProfile.npcForSpot;
ColdCombatProfile.npcForSpot = () => ({
    selfId: 9001,
    maxHp: 1600,
    pAtk: 500,
    raidBossMaxHp: 1000,
    raidBossPAtk: 300,
    raidMinionHp: 600,
    raidMinionPAtk: 200,
    raidMinionMeleeShare: 0.5,
    raidMinionCount: 3
});
const upgradedRaid = BackgroundResolver.combat.coldRaidEncounterProfile({
    mob: { selfId: 9001, maxHp: 1000, pAtk: 300, raidMinionCount: 3 },
    hp: 750
}, { raidBoss: true, raidBossTemplateId: 9001 }, 9001);
const resumedRaid = BackgroundResolver.combat.coldRaidEncounterProfile({
    mob: { ...upgradedRaid.mob, raidMinionMeleeShare: undefined },
    hp: 1150
}, { raidBoss: true, raidBossTemplateId: 9001 }, 9001);
ColdCombatProfile.npcForSpot = originalNpcForSpot;
assert.equal(resumedRaid.mob.raidMinionMeleeShare, 0.5, 'older encounters pick up the minions’ melee share');
assert.equal(resumedRaid.hp, 1150, 'restoring the melee share preserves the existing raid HP');
assert.strictEqual(upgradedRaid.upgraded, true,
    'persisted raid encounters from before the tactical profile must be upgraded on their next slice');
assert.strictEqual(upgradedRaid.mob.raidBossMaxHp, 1000,
    'the upgraded encounter must preserve a separate boss HP pool');
assert.strictEqual(upgradedRaid.hp, 1200,
    'the upgrade must preserve encounter progress as a percentage while adding represented minion HP');

const originalMetrics = {
    counters: PopulationMetrics.counters,
    lastSummaryCounters: PopulationMetrics.lastSummaryCounters
};
PopulationMetrics.counters = Object.fromEntries(Object.keys(PopulationMetrics.counters).map((key) => [key, 0]));
PopulationMetrics.lastSummaryCounters = { ...PopulationMetrics.counters };
PopulationMetrics.recordCombat(result.debug);
PopulationMetrics.recordCombat(partyResult.debug);
const combatMetrics = PopulationMetrics.snapshot().delta;
assert.strictEqual(combatMetrics.combatActions, result.debug.combatActions + partyResult.debug.combatActions, 'population telemetry must aggregate solo and party combat actions');
assert.strictEqual(combatMetrics.skillUses, result.debug.skillUses + partyResult.debug.skillUses, 'population telemetry must aggregate cold skill casts');
assert.strictEqual(combatMetrics.heals, partyResult.debug.heals, 'population telemetry must aggregate party healing casts');
PopulationMetrics.counters = originalMetrics.counters;
PopulationMetrics.lastSummaryCounters = originalMetrics.lastSummaryCounters;

// Rust-only ColdCombatProfileNative edge cases: numbersPass terms, unknown passives,
// unencodable conditional effect guards, and object-map revitalize.hp tables.
{
    const ColdNative = require('../src/GameServer/Bot/Population/ColdCombatProfileNative');
    const DataCache = invoke('GameServer/DataCache');
    const now = 1_750_000_000_000;
    const baseKit = {
        version: 1,
        capturedAt: now,
        classId: 0,
        characterId: null,
        level: 40,
        race: 0,
        base: { str: 40, dex: 30, con: 43, int: 21, wit: 11, men: 25, pAtk: 10, mAtk: 6, pDef: 80, mDef: 41, atkSpd: 300, accur: 33, evasion: 33, critical: 44 },
        equipment: { weaponKind: 'Weapon.Sword', armorKinds: ['Armor.Chain'], setKind: '', pAtk: 100, mAtk: 50, pDef: 120, mDef: 70, atkSpd: 379, accur: 35, evasion: 30, critical: 80, shieldPDef: 0, bonusMp: 0 },
        skills: [{ selfId: 999999, level: 1, passive: true }]
    };
    const buffEffects = [
        { stats: { STR: 2, pAtkMul: 1.15, pAtkAdd: 30 } },
        {
            conditionalStats: [
                { requires: { weaponKinds: ['Weapon.Sword'] }, stats: { pAtkAdd: 12 } },
                // Non-array `weaponKinds` forces `encodeGuardInto` to return false and
                // exercises the JS `SkillRequirements` guard path (positive + negative control).
                { requires: { weaponKinds: 'Weapon.Sword' }, stats: { pAtkAdd: 17 } },
                { requires: { weaponKinds: 'Weapon.Bow' }, stats: { pAtkAdd: 999 } }
            ]
        }
    ];
    const pass = ColdNative.numbersPass(baseKit, buffEffects, now, { night: false });
    assert.strictEqual(pass.terms.baseAdd.STR, 2, 'numbersPass terms must surface STR delta from Rust');
    assert.strictEqual(pass.terms.baseMul.STR, 1, 'numbersPass terms must surface STR multiplier');
    assert(Math.abs(pass.terms.pAtkMul - 1.15) < 1e-12, 'numbersPass terms must surface pAtkMul');
    assert.strictEqual(pass.terms.pAtkAdd, 59, 'native weaponKinds (+12) and met non-array guard (+17) apply while unmet non-array guard (+999) does not');
    assert.strictEqual(pass.terms.stats.int, 21, 'numbersPass terms must expose effective INT');
    assert.strictEqual(pass.terms.stats.wit, 11, 'numbersPass terms must expose effective WIT');
    const cleanKit = { ...baseKit, skills: [] };
    const cleanPass = ColdNative.numbersPass(cleanKit, buffEffects, now, { night: false });
    assert.strictEqual(pass.profile.pAtk, cleanPass.profile.pAtk, 'unknown passive selfId must be skipped cleanly');

    // Positive + negative control for object-map revitalize.hp conversion (drives cpRegen)
    // and automatic cache invalidation on in-place table mutation.
    const savedRev = DataCache.revitalize;
    try {
        assert(cleanPass.profile.cpRegen > 0, 'baseline cpRegen must be positive');
        const hpObj = Object.fromEntries((savedRev.hp || []).map((v, idx) => [String(idx), v]));
        DataCache.revitalize = { ...savedRev, hp: hpObj };
        ColdNative.resetCatalogState();
        const mapPass = ColdNative.numbersPass(cleanKit, buffEffects, now, { night: false });
        assert.strictEqual(mapPass.profile.cpRegen, cleanPass.profile.cpRegen, 'object-map revitalize.hp must match array cpRegen');
        hpObj['40'] = Number(hpObj['40']) * 2;
        const mutatedPass = ColdNative.numbersPass(cleanKit, buffEffects, now, { night: false });
        assert(mutatedPass.profile.cpRegen > mapPass.profile.cpRegen,
            'in-place mutation of object-map revitalize.hp must refresh NativeStatCatalog cpRegen');
    } finally {
        DataCache.revitalize = savedRev;
        ColdNative.resetCatalogState();
    }
}

console.log('Cold combat profile checks passed');
