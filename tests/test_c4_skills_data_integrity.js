const assert = require('assert');
const fs = require('node:fs');
const path = require('node:path');

require('../src/Global');

const DataCache = invoke('GameServer/DataCache');
const C4SkillRules = invoke('GameServer/Skills/C4SkillRules');
const EffectStore = invoke('GameServer/Effects/EffectStore');
const SkillBookCatalog = invoke('GameServer/Skills/SkillBookCatalog');
const NpcSkills = invoke('GameServer/Npc/NpcSkills');
const SkillModel = invoke('GameServer/Model/Skill');
const RaidRosterPriority = invoke('GameServer/Bot/Population/RaidRosterPriority');

DataCache.init();

const loadJson = (rel) => JSON.parse(fs.readFileSync(path.join(__dirname, '..', rel), 'utf8'));
const activeSkills = loadJson('data/Skills/Active/active.json');
const switchSkills = loadJson('data/Skills/Switch/switch.json');
const skillTrees = loadJson('data/Skills/Tree/tree.json');
const activeById = new Map(activeSkills.map((entry) => [Number(entry.selfId), entry]));

function makeSkill(selfId, level = 1) {
    const entry = activeById.get(Number(selfId));
    assert(entry, `active skill ${selfId} must exist`);
    const levelRow = entry.levels.find((row) => Number(row.level) === Number(level));
    assert(levelRow, `active skill ${selfId} level ${level} must exist`);
    return new SkillModel({
        selfId: entry.selfId,
        ...entry.template,
        ...entry.time,
        ...levelRow
    });
}

// 1. Core buffs: Focus (1077), CoV (1363), PoW (1357), Mental Shield (1035), Berserker Spirit (1062)
{
    for (const [level, expectedMul] of [[1, 1.2], [2, 1.25], [3, 1.3]]) {
        const sem = C4SkillRules.resolve({ selfId: 1077, level });
        assert.strictEqual(sem.stats.pCritRateMul, expectedMul, `Focus L${level} must multiply crit rate`);
        assert.strictEqual(sem.stats.pCritRateAdd, undefined, `Focus L${level} must not add flat crit rate`);
    }

    // RaidRosterPriority must credit multiplicative Focus (1077 L3 -> +0.30)
    const focusSupport = RaidRosterPriority.facts({
        characterId: 910001,
        level: 58,
        classId: 17,
        vitals: { maxHp: 1800, maxMp: 1600 },
        inventory: {},
        stats: {
            classId: 17,
            coldCombat: { skills: [{ selfId: 1077, level: 3, name: 'Focus', passive: false }] }
        }
    }, 'healer');
    const focusBenefit = focusSupport.buffs.get('focus');
    assert(Math.abs(focusBenefit - 0.3) < 1e-9, `Focus L3 should score +0.30 in RaidRosterPriority (got ${focusBenefit})`);
    const noFocusSupport = RaidRosterPriority.facts({
        characterId: 910002,
        level: 58,
        classId: 17,
        vitals: { maxHp: 1800, maxMp: 1600 },
        inventory: {},
        stats: { classId: 17, coldCombat: { skills: [] } }
    }, 'healer');
    assert.strictEqual(noFocusSupport.buffs.get('focus'), undefined, 'Unlearned Focus must not score in RaidRosterPriority');

    const cov = C4SkillRules.resolve({ selfId: 1363, level: 1 });
    assert.strictEqual(cov.stats.pAtkSpdMul, 1.2);
    assert.strictEqual(cov.stats.pCritRateMul, 1.2);
    assert.strictEqual(cov.stats.pCritDamageMul, 1.2);
    assert.strictEqual(cov.stats.pCritRateAdd, undefined, 'CoV must multiply crit rate rather than add flat crit');
    assert.strictEqual(cov.stats.maxHpMul, 1.2);
    assert.strictEqual(cov.stats.debuffVuln, 0.8);
    assert.strictEqual(cov.stats.runSpdMul, 0.8);

    const pow = C4SkillRules.resolve({ selfId: 1357, level: 1 });
    assert.strictEqual(pow.stats.pAtkSpdMul, 1.2);
    assert.strictEqual(pow.stats.pAccuracyCombatAdd, 4);
    assert.strictEqual(pow.stats.pEvasionRateAdd, 4);
    assert.strictEqual(pow.stats.absorbDam, 5);
    assert.strictEqual(pow.stats.debuffVuln, 0.9);
    assert.strictEqual(pow.stats.runSpdMul, undefined, 'Prophecy of Wind has no C4 run speed penalty');
    assert.strictEqual(pow.stats.pAtkMul, undefined, 'Prophecy of Wind must not grant blanket pAtkMul');
    assert.strictEqual(pow.stats.pDefMul, undefined, 'Prophecy of Wind must not grant blanket pDefMul');
    assert.deepStrictEqual(pow.situationalStats, [{ position: 'behind', requires: null, stats: { pCritDamageMul: 1.2, pCritRateMul: 1.2 } }]);

    for (const [level, expected] of [[1, 50], [2, 60], [3, 70], [4, 80]]) {
        const ms = C4SkillRules.resolve({ selfId: 1035, level });
        assert.strictEqual(ms.stats.rootResist, expected, `Mental Shield L${level} rootResist`);
        assert.strictEqual(ms.stats.sleepResist, expected, `Mental Shield L${level} sleepResist`);
        assert.strictEqual(ms.stats.mentalResist, expected, `Mental Shield L${level} mentalResist`);
    }

    for (const [level, pAtk, mAtk] of [[1, 1.05, 1.1], [2, 1.08, 1.16]]) {
        const zerk = C4SkillRules.resolve({ selfId: 1062, level });
        assert.strictEqual(zerk.stats.pAtkMul, pAtk);
        assert.strictEqual(zerk.stats.mAtkMul, mAtk);
        assert.strictEqual(zerk.stats.pEvasionRateAdd, undefined, `Berserker Spirit L${level} must not reduce evasion in C4`);
    }
}

// 2. Stack families and stackOrder priorities
{
    assert.strictEqual(C4SkillRules.resolve({ selfId: 81, level: 1 }).stackFamily, 'Stun');
    assert.strictEqual(C4SkillRules.resolve({ selfId: 2077, level: 1 }).stackFamily, 'DmgShield');
    assert.strictEqual(C4SkillRules.resolve({ selfId: 2010, level: 1 }).stackFamily, 'accuracyUp');
    assert.strictEqual(C4SkillRules.resolve({ selfId: 4099, level: 1 }).stackFamily, 'berserk');
    assert.strictEqual(C4SkillRules.resolve({ selfId: 4097, level: 1 }).stackFamily, 'life_force_orc');
    assert.strictEqual(C4SkillRules.resolve({ selfId: 4111, level: 1 }).stackFamily, 'turn_stone');
    assert.notStrictEqual(C4SkillRules.resolve({ selfId: 4111, level: 1 }).stackFamily, 'paralyze');

    // Positive + negative stacking controls via EffectStore using actual resolved effect keys
    const anchor = C4SkillRules.resolve({ selfId: 1170, level: 1 });
    const fossil = C4SkillRules.resolve({ selfId: 4111, level: 1 });
    assert.strictEqual(fossil.effect, 'petrification', 'Fossilization must use distinct petrification effect key');
    assert.strictEqual(anchor.effect, 'paralyze', 'Anchor must keep paralyze effect key');
    for (const order of [[4111, 1170], [1170, 4111]]) {
        const target = { effects: {} };
        for (const id of order) {
            const sem = id === 4111 ? fossil : anchor;
            EffectStore.apply(target, {
                id,
                key: sem.effect,
                category: sem.trait,
                type: 'debuff',
                stackFamily: sem.stackFamily,
                stackOrder: sem.stackOrder,
                durationMs: id === 4111 ? 120000 : 30000
            });
        }
        const ids = EffectStore.list(target).map((e) => e.id).sort((a, b) => a - b);
        assert.deepStrictEqual(ids, [1170, 4111], `Fossilization and Anchor must coexist regardless of order (${order.join('->')})`);
        assert.strictEqual(EffectStore.impairments(target).disabled, true, 'Petrification + Paralyze must disable target');
        assert.strictEqual((EffectStore.abnormalMask(target) & 0x0800) !== 0, true, 'Fossilization must set petrification abnormal mask');
    }

    const shackleL1 = C4SkillRules.resolve({ selfId: 1206, level: 1 });
    const sealWinterL1 = C4SkillRules.resolve({ selfId: 1104, level: 1 });
    assert(sealWinterL1.stackOrder > shackleL1.stackOrder, 'Seal of Winter must outrank Wind Shackle L1');
    const atkSpdTarget = { effects: {} };
    EffectStore.apply(atkSpdTarget, { id: 1104, key: 'seal_of_winter', type: 'debuff', stackFamily: sealWinterL1.stackFamily, stackOrder: sealWinterL1.stackOrder, durationMs: 15000 });
    EffectStore.apply(atkSpdTarget, { id: 1206, key: 'wind_shackle', type: 'debuff', stackFamily: shackleL1.stackFamily, stackOrder: shackleL1.stackOrder, durationMs: 5000 });
    assert.strictEqual(EffectStore.list(atkSpdTarget)[0].id, 1104, 'Lower-tier Wind Shackle L1 must not overwrite Seal of Winter');

    assert(C4SkillRules.resolve({ selfId: 1363, level: 1 }).stackOrder > C4SkillRules.resolve({ selfId: 1355, level: 1 }).stackOrder);
    assert(C4SkillRules.resolve({ selfId: 1349, level: 1 }).stackOrder > C4SkillRules.resolve({ selfId: 1346, level: 1 }).stackOrder);
    assert(C4SkillRules.resolve({ selfId: 2056, level: 1 }).stackOrder > C4SkillRules.resolve({ selfId: 1365, level: 1 }).stackOrder);
    assert(C4SkillRules.resolve({ selfId: 2051, level: 1 }).stackOrder > C4SkillRules.resolve({ selfId: 1364, level: 1 }).stackOrder);
}

// 3. Debuff durations
{
    assert.strictEqual(C4SkillRules.resolve({ selfId: 1263, level: 13 }).durationMs, 15000);
    for (const id of [1339, 1340, 1341, 1342, 1343]) {
        const v = C4SkillRules.resolve({ selfId: id, level: 1 });
        assert.strictEqual(v.durationMs, 30000, `Vortex ${id} durationMs`);
        assert.deepStrictEqual(v.manaDot, { count: 6, intervalMs: 5000, damage: 12 }, `Vortex ${id} manaDot`);
    }
    const inferno = C4SkillRules.resolve({ selfId: 1289, level: 1 });
    assert.strictEqual(inferno.durationMs, 15000);
    assert.strictEqual(inferno.dot.count, 15);
    assert.strictEqual(C4SkillRules.resolve({ selfId: 115, level: 1 }).durationMs, 10000);
    assert.strictEqual(C4SkillRules.resolve({ selfId: 115, level: 2 }).durationMs, 10000);
    assert.strictEqual(C4SkillRules.resolve({ selfId: 115, level: 3 }).durationMs, 15000);
    assert.strictEqual(C4SkillRules.resolve({ selfId: 1206, level: 1 }).durationMs, 5000);
    assert.strictEqual(C4SkillRules.resolve({ selfId: 1206, level: 2 }).durationMs, 10000);
    assert.strictEqual(C4SkillRules.resolve({ selfId: 1206, level: 6 }).durationMs, 15000);
}

// 4. Base land rates
{
    const expectedRates = [
        [342, 1, 40], [354, 1, 40], [358, 1, 40], [1360, 1, 40], [1361, 1, 40],
        [279, 1, 20], [1209, 1, 35], [1210, 1, 40], [1210, 4, 40],
        [1102, 1, 80], [1102, 6, 80], [96, 1, 100], [96, 6, 100], [3005, 1, 50], [81, 1, 80]
    ];
    for (const [id, level, rate] of expectedRates) {
        assert.strictEqual(C4SkillRules.resolve({ selfId: id, level }).baseLandRate, rate, `skill ${id} L${level} baseLandRate`);
    }
}

// 5. Skill tree SP costs across the 7 fixed classes (+ positive control on untouched class)
{
    const findTreeSp = (classId, skillId, level) => {
        const cls = skillTrees.find((row) => Number(row.classId) === classId);
        const sk = cls.skills.find((row) => Number(row.selfId) === skillId);
        return sk.levels.find((row) => Number(row.level) === level).sp;
    };
    assert.strictEqual(findTreeSp(14, 146, 32), 150000, 'Warlock Anti Magic L32 SP');
    assert.strictEqual(findTreeSp(13, 146, 25), 28000, 'Necromancer Anti Magic L25 SP');
    assert.strictEqual(findTreeSp(13, 146, 44), 460000, 'Necromancer Anti Magic L44 SP');
    assert.strictEqual(findTreeSp(2, 1, 1), 11000, 'Gladiator Triple Slash L1 positive control');
}

// 6. Active skill reuse delays, MP, hitTime, castRange, itemCount, Sting power, Resurrection scroll & summon itemCountOT
{
    const expectedReuse = [
        [1300, 15000], [4, 600000], [65, 20000], [1163, 40000], [115, 8000],
        [1164, 8000], [1169, 20000], [1170, 180000], [1172, 2500], [292, 120000], [297, 180000]
    ];
    for (const [id, reuse] of expectedReuse) {
        assert.strictEqual(makeSkill(id, 1).fetchReuseTime(), reuse, `skill ${id} reuse`);
    }

    assert.strictEqual(makeSkill(102, 2).fetchConsumedMp(), 18);
    assert.strictEqual(makeSkill(102, 3).fetchConsumedMp(), 19);
    assert.strictEqual(makeSkill(115, 2).fetchConsumedMp(), 9);
    assert.strictEqual(makeSkill(116, 12).fetchConsumedMp(), 53);
    assert.strictEqual(makeSkill(116, 13).fetchConsumedMp(), 50);
    assert.strictEqual(makeSkill(116, 14).fetchConsumedMp(), 51);
    assert.strictEqual(makeSkill(122, 1).fetchConsumedMp(), 18);
    assert.strictEqual(makeSkill(122, 2).fetchConsumedMp(), 19);
    assert.strictEqual(makeSkill(263, 1).fetchConsumedMp(), 36);
    assert.strictEqual(makeSkill(263, 21).fetchConsumedMp(), 58);

    for (const [id, hitTime] of [[115, 1200], [122, 1200], [345, 1000], [346, 1000]]) {
        assert.strictEqual(activeById.get(id).time.hitTime, hitTime, `active.json ${id} hitTime`);
        assert.strictEqual(makeSkill(id, 1).fetchHitTime(), hitTime, `SkillModel ${id} hitTime`);
    }

    assert.strictEqual(makeSkill(1083, 1).fetchDistance(), 750);
    assert.strictEqual(makeSkill(1083, 3).fetchDistance(), 750);
    assert.strictEqual(makeSkill(1083, 4).fetchDistance(), 900);
    assert.strictEqual(makeSkill(1223, 1).fetchDistance(), 750);
    assert.strictEqual(makeSkill(1223, 2).fetchDistance(), 900);
    assert.strictEqual(makeSkill(1224, 3).fetchDistance(), 750);
    assert.strictEqual(makeSkill(1224, 4).fetchDistance(), 900);
    assert.strictEqual(makeSkill(28, 12).fetchDistance(), 400);
    assert.strictEqual(makeSkill(28, 13).fetchDistance(), 600);

    assert.strictEqual(makeSkill(1328, 7).fetchItemConsumeCount(), 52);
    assert.strictEqual(makeSkill(1328, 8).fetchItemConsumeCount(), 56);
    assert.strictEqual(makeSkill(223, 1).fetchPower(), 82);
    assert.strictEqual(makeSkill(223, 49).fetchPower(), 1218);

    // Data portions of resurrection scroll (2014) and summon itemCountOT (25, 283, 13, 299)
    assert.strictEqual(makeSkill(2014, 1).fetchPower(), 0, 'Normal Scroll of Resurrection restores 0% EXP');
    assert.strictEqual(makeSkill(2014, 1).fetchDistance(), 400, 'Scroll of Resurrection positive range control');
    assert.strictEqual(makeSkill(25, 2).fetchOngoingItemConsumeCount(), 1);
    assert.strictEqual(makeSkill(25, 3).fetchOngoingItemConsumeCount(), 1);
    assert.strictEqual(makeSkill(25, 4).fetchOngoingItemConsumeCount(), 2, 'Mechanic Golem L4 positive control');
    assert.strictEqual(makeSkill(283, 5).fetchOngoingItemConsumeCount(), 3);
    assert.strictEqual(makeSkill(283, 6).fetchOngoingItemConsumeCount(), 4, 'Dark Panther L6 positive control');
    assert.strictEqual(makeSkill(13, 1).fetchOngoingItemConsumeCount(), 70, 'Siege Golem preserves C4 70 Gemstone C/min upkeep');
    assert.strictEqual(makeSkill(299, 1).fetchOngoingItemConsumeCount(), 30, 'Wild Hog Cannon preserves C4 30/min upkeep');
}

// 7. Skill book mappings (Party Recall + Fishing expansion)
{
    assert.strictEqual(SkillBookCatalog.bookFor(1255), 3942);
    assert.strictEqual(SkillBookCatalog.isBook(3942), true);
    for (const id of [1368, 1369, 1370, 1371, 1372]) {
        assert.strictEqual(SkillBookCatalog.bookFor(id), 7609, `skill ${id} requires Proof of Catching a Fish (7609)`);
    }
    assert.strictEqual(SkillBookCatalog.isBook(7609), true);
    assert.strictEqual(SkillBookCatalog.bookFor(999999), null, 'unmapped skill returns null');
}

// 8. Toggle skills activation MP
{
    for (const entry of switchSkills) {
        for (const row of entry.levels) {
            assert(row.mp > 0, `Toggle ${entry.selfId} L${row.level} must have positive C4 activation MP`);
            const sem = C4SkillRules.resolve({ selfId: entry.selfId, level: row.level });
            assert.strictEqual(row.mp, sem.mpInitialConsume, `Toggle ${entry.selfId} L${row.level} switch.json MP must match C4SkillRules`);
        }
    }
    assert.strictEqual(C4SkillRules.resolve({ selfId: 1262, level: 4 }).mpInitialConsume, 11);
}

// 9. NPC combat skills
{
    assert.strictEqual(NpcSkills.forId(4711, 1).fetchReuseTime(), 1200000);
    assert.strictEqual(NpcSkills.forId(4261, 1).fetchReuseTime(), 8000);
    assert.strictEqual(NpcSkills.forId(4026, 1).fetchConsumedMp(), 83);
    assert.strictEqual(NpcSkills.forId(4027, 1).fetchConsumedMp(), 98);
    assert.strictEqual(NpcSkills.forId(4607, 1).fetchPower(), 0);
    assert.strictEqual(NpcSkills.forId(4607, 1).fetchHitTime(), 1500);
    for (const id of [4551, 4552, 4553, 4554]) {
        assert.strictEqual(NpcSkills.forId(id, 1).fetchConsumedMp(), 69);
        assert.strictEqual(NpcSkills.forId(id, 10).fetchConsumedMp(), 69);
    }
    assert.strictEqual(NpcSkills.forId(4560, 1).fetchReuseTime(), 8000);
    assert.strictEqual(NpcSkills.forId(4560, 12).fetchPower(), 104);
    assert.strictEqual(NpcSkills.forId(4565, 1).fetchReuseTime(), 20000);
    assert.strictEqual(NpcSkills.forId(4565, 12).fetchPower(), 65);
    assert.strictEqual(NpcSkills.forId(4567, 1).fetchHitTime(), 2500);
    assert.strictEqual(NpcSkills.forId(4567, 12).fetchPower(), 33);
    assert.strictEqual(NpcSkills.forId(4210, 2).fetchConsumedMp(), 69);
    assert.strictEqual(NpcSkills.forId(4210, 7).fetchConsumedMp(), 239);
    assert.strictEqual(NpcSkills.forId(4178, 6).fetchConsumedMp(), 89);
    assert.strictEqual(NpcSkills.forId(4561, 12).fetchPower(), 33);
    assert.strictEqual(NpcSkills.forId(4566, 12).fetchPower(), 65);
    assert.strictEqual(NpcSkills.forId(4571, 12).fetchPower(), 65);
}

// 10. NPC combat passives, scaling fixes, and mob assignments
{
    assert.strictEqual(C4SkillRules.resolve({ selfId: 4010, level: 3 }).stats.waterVuln, 0.5);
    assert.strictEqual(C4SkillRules.resolve({ selfId: 4010, level: 6 }).stats.waterVuln, 0);
    assert.strictEqual(C4SkillRules.resolve({ selfId: 4093, level: 1 }).stats.pEvasionRateAdd, 4);
    assert.strictEqual(C4SkillRules.resolve({ selfId: 4095, level: 1 }).stats.reflectDam, 20);
    assert.deepStrictEqual(C4SkillRules.resolve({ selfId: 4121, level: 1 }).stats, { confusionVuln: 0, derangementVuln: 0 });
    assert.deepStrictEqual(C4SkillRules.resolve({ selfId: 4122, level: 1 }).stats, { windVuln: 1.5, earthVuln: 0.05, stunVuln: 0.2, debuffVuln: 0 });
    assert.strictEqual(C4SkillRules.resolve({ selfId: 4225, level: 1 }).stats.stunVuln, 0.85);
    assert.strictEqual(C4SkillRules.resolve({ selfId: 4225, level: 6 }).stats.stunVuln, 0);
    assert.deepStrictEqual(C4SkillRules.resolve({ selfId: 4332, level: 1 }).stats, { rootVuln: 0, sleepVuln: 0, confusionVuln: 0, derangementVuln: 0 });
    assert.strictEqual(C4SkillRules.resolve({ selfId: 4555, level: 1 }).skillType, C4SkillRules.PASSIVE);
    assert.deepStrictEqual(C4SkillRules.resolve({ selfId: 4555, level: 1 }).stats, {
        poisonVuln: 0.8, bleedVuln: 0.8, rootVuln: 0.8, stunVuln: 0.8, paralyzeVuln: 0.8
    });
    assert.strictEqual(C4SkillRules.resolve({ selfId: 4642, level: 3 }).stats.castSpdMul, 1.1);
    assert.strictEqual(C4SkillRules.resolve({ selfId: 4789, level: 4 }).stats.mDefMul, 1.12);
    assert.strictEqual(C4SkillRules.resolve({ selfId: 4789, level: 10 }).stats.mDefMul, 1.3);

    const passivesOf = (npcId, level = 75) => NpcSkills.passiveSkillsFor({ fetchSelfId: () => npcId, fetchLevel: () => level });
    for (let npcId = 1314; npcId <= 1323; npcId++) {
        assert(passivesOf(npcId).some((skill) => Number(skill.fetchSelfId()) === 4555), `Hot Springs NPC ${npcId} must have Mutant Resisting (4555)`);
    }
    assert(!passivesOf(924, 26).some((skill) => Number(skill.fetchSelfId()) === 4555), 'Non-Hot-Springs NPC must not receive 4555');
    assert(passivesOf(924, 26).some((skill) => Number(skill.fetchSelfId()) === 4071 && Number(skill.fetchLevel()) === 3), 'Maille Lizardman Matriarch (924) must have Resist Bow L3');
    assert(passivesOf(12251, 70).some((skill) => Number(skill.fetchSelfId()) === 4332 && Number(skill.fetchLevel()) === 1), 'Siege Golem (12251) must have Mental Aegis L1');
    const antharasPassives = passivesOf(12211, 79);
    assert(antharasPassives.some((skill) => Number(skill.fetchSelfId()) === 4122), 'Antharas (12211) must have Antharas Body (4122)');
    assert(antharasPassives.some((skill) => Number(skill.fetchSelfId()) === 4045), 'Antharas (12211) must have Full Magic Defence (4045)');
}

console.log('C4 skills, trees, books, toggles, buffs and NPC passives data integrity checks passed');
