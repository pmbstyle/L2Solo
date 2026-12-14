const assert = require('assert');

require('../src/Global');
const DataCache = invoke('GameServer/DataCache');
DataCache.init();
const C4SkillRules = invoke('GameServer/Skills/C4SkillRules');
const HuntCycle = invoke('GameServer/Bot/AI/HuntCycle');
const BotCombatUtility = invoke('GameServer/Bot/AI/BotCombatUtility');
const ColdCombatProfile = invoke('GameServer/Bot/Population/ColdCombatProfile');
const ColdClassPolicy = invoke('GameServer/Bot/Population/ColdClassPolicy');
const BotTargetMatchup = invoke('GameServer/Bot/AI/BotTargetMatchup');

// MP is priced in rest time (our choice).
const TS = 1_791_060_000_000;
const mob = { maxHp: 5000, pDef: 400, mDef: 300, undead: false, vulnerabilities: {} };
const profileOf = (classId, level) => ColdCombatProfile.fightProfile(HuntCycle.referenceState(classId, level), TS);
const pick = (profile, mpShare, extra = {}) => ColdClassPolicy.select(profile, { hp: profile.maxHp, mp: profile.maxMp * mpShare,
    cooldowns: {}, time: 0, mob, mobHp: mob.maxHp, ...extra })?.skill.selfId ?? null;

const hawkeye = profileOf(9, 55), sorcerer = profileOf(12, 55), gladiator = profileOf(2, 55), bishop = profileOf(16, 55);

// A bot that sits for MP (an archer) fires a costly shot only while its MP
// would overflow anyway; with the bar part spent the normal attack wins.
assert.strictEqual(pick(hawkeye, 1), 19, 'a full-MP Hawkeye fires Double Shot');
assert.strictEqual(pick(hawkeye, 0.3), null, 'a Hawkeye at 30% MP keeps shooting normal arrows');

// Among the paying skills the best damage per ms of cast plus rest is cast:
// the fast Aura Flare at full MP, the cheap Aura Bolt once rest is dear
// (T117: Prominence pays its C4 initial MP too).
assert.strictEqual(pick(sorcerer, 1), 1231, 'a full-MP Sorcerer casts the fastest paying nuke');
assert.strictEqual(pick(sorcerer, 0.3), 1275, 'a Sorcerer low on MP casts the nuke with the best damage per rest');
assert.strictEqual(pick(sorcerer, 0.8, { party: true, hunt: true }), 1275,
    'a mage switches to the cheaper nuke sooner when the party shares its rest');
assert.strictEqual(pick(sorcerer, 0.8, { party: true }), 1231, 'non-hunting casts keep their old price');
const spellsinger = profileOf(27, 55);
assert.strictEqual(pick(spellsinger, 1, { party: true, hunt: true }), 1231);
assert.strictEqual(pick(spellsinger, 0.8, { party: true, hunt: true }), 1265);
assert.strictEqual(pick(spellsinger, 1, { party: true, hunt: true, mob: { ...mob, pull: 3 } }), 1174,
    'the same MP buys three hits on a pack');
// A staff caster's weapon only finishes (BotRoles.usesCasterWeaponCombat):
// its alternative to a nuke is nothing, so it keeps casting as MP falls.
assert.strictEqual(pick(bishop, 0.3), 1177, 'a Bishop at 30% MP still casts Wind Strike');

// A bot that never sits for MP (it rests for HP, its MP refills meanwhile)
// pays no rest: a skill that out-damages the normal attack is cast.
assert.strictEqual(pick(gladiator, 0.5), 1, 'a Gladiator at half MP still uses Triple Slash');
// Damage beyond the mob's HP is not counted: one normal hit kills sooner.
assert.strictEqual(pick(gladiator, 1, { mobHp: 1 }), null, 'a skill that only overkills a nearly dead mob is not cast');

// PvP and raid fights keep the old picks: no rest pays their MP back.
assert.notStrictEqual(pick(hawkeye, 0.3, { pvp: true }), null, 'a PvP pick is not priced');
assert.notStrictEqual(pick(hawkeye, 0.3, { mob: { ...mob, raidBossMaxHp: 5000 } }), null, 'a raid pick is not priced');

// A cold bow draws and reloads (the hot Attack.js cycle): over twice a
// sword's swing at the same attack speed.
const swordHawkeye = { ...hawkeye, equipment: { ...hawkeye.equipment, weaponKind: 'Weapon.Sword' } };
assert(ColdCombatProfile.normalAttackMs(hawkeye) > 2 * ColdCombatProfile.normalAttackMs(swordHawkeye),
    'a cold bow shot takes its draw and reload');

// The solo gate counts the fight the price leaves: an archer's survival is
// its normal attack even beside a far stronger skill; a Gladiator's is not.
const npc = DataCache.npcs.find((row) => Number(row.template?.level) === 55 && ColdCombatProfile.npcCombatStats(row)?.pAtk > 0);
const mobStats = ColdCombatProfile.npcCombatStats(npc);
const strongSkill = (profile, view) => {
    const normal = { weight: BotTargetMatchup.attackRate(profile, view), modifier: 1, magic: false, normal: true };
    return [normal, { weight: 10 * normal.weight, modifier: 1, magic: false, damageBudget: Infinity }];
};
const ratio = (profile, attacksOf) => BotTargetMatchup.soloSurvival([profile], mobStats, 1.5, attacksOf).survivalRatio;
const normalOnly = (profile, view) => strongSkill(profile, view).slice(0, 1);
assert.strictEqual(ratio(hawkeye, strongSkill), ratio(hawkeye, normalOnly), 'an archer is admitted on its normal attack');
assert(ratio(gladiator, strongSkill) > ratio(gladiator, normalOnly), 'a Gladiator is admitted on its skills too');
// A mage's gate channel is the skill it keeps casting: a long reuse bounds a
// nuke's rate, so a Sorcerer is judged on Aura Flare, not on a one-off opener.
const sorcerer74 = ColdCombatProfile.profileFor(HuntCycle.referenceState(12, 74), TS);
const scores = BotTargetMatchup.coldProfiles({ ...sorcerer74, role: 'mage' }, {}, TS)[0].soloAttackScores;
const best = Object.entries(scores).sort((a, b) => b[1] - a[1])[0][0];
assert.strictEqual(Number(best), 1231, `a Sorcerer's solo channel is Aura Flare (scores ${JSON.stringify(scores)})`);

// The hot pick reads the same price from a live actor: the hot attack timing
// and the seated regeneration of its Automation.
function hotArcher(mp) {
    const shot = { selfId: 19, fetchSelfId: () => 19, fetchName: () => 'shot', fetchConsumedMp: () => 120, fetchPassive: () => false,
        fetchSemantic: () => ({}), fetchSkillType: () => C4SkillRules.DAMAGE, fetchTargetKind: () => 'enemy',
        fetchDistance: () => 900, fetchPower: () => 2400, fetchSpell: () => false, fetchHitTime: () => 3000 };
    const bow = { fetchKind: () => 'Weapon.Bow', fetchAttackReuseDelay: () => 1500, fetchSelfId: () => 0 };
    return {
        fetchClassId: () => 9, fetchLevel: () => 55, fetchHp: () => 2000, fetchMaxHp: () => 2000,
        fetchMp: () => mp, fetchMaxMp: () => 736, fetchCollectivePAtk: () => 900, fetchCollectiveMAtk: () => 300,
        fetchCollectiveAtkSpd: () => 290, fetchCollectiveCastSpd: () => 333, fetchLocX: () => 0, fetchLocY: () => 0,
        automation: { fetchRevMpAmount: () => 5, fetchRegenStateMultiplier: () => 1.1 },
        skillset: { skills: [shot], fetchSkill: () => shot },
        backpack: { fetchEquippedWeapon: () => bow, fetchTotalWeaponKind: () => 'Weapon.Bow', fetchEquippedArmors: () => [] }
    };
}
const target = { fetchId: () => 1, fetchHp: () => 5000, fetchCollectivePDef: () => 400, fetchCollectiveMDef: () => 300,
    fetchLocX: () => 500, fetchLocY: () => 0 };
assert.strictEqual(BotCombatUtility.select(hotArcher(736), target, 'archer')?.skill.fetchSelfId(), 19,
    'a full-MP hot archer fires its shot');
assert.strictEqual(BotCombatUtility.select(hotArcher(200), target, 'archer'), null,
    'a hot archer low on MP shoots normal arrows');
// A raid boss (BotRaidSafety) and a companion's player-set priorities keep
// the old pick.
assert.notStrictEqual(BotCombatUtility.select(hotArcher(200), { ...target, fetchIsRaidBoss: () => true }, 'archer'), null,
    'a hot raid pick is not priced');
assert.notStrictEqual(BotCombatUtility.select(hotArcher(200), target, 'archer', { skillPriorities: { 19: 10 } }), null,
    'a player-set skill priority is not overruled by the price');

// Native selector edge cases: SkillModel own-method override bypasses cache,
// NaN maxHp does not falsely trip actorHpPercentAtMost, and negative cold time
// blocks unset cooldowns consistently with skillReadyInMs.
{
    const Skill = invoke('GameServer/Model/Skill');
    const sLow = new Skill({ selfId: 3, name: 'Power Strike', level: 1, passive: false, spell: false,
        mp: 5, hp: 0, power: 25, distance: 40, hitTime: 1080, reuse: 3000, buff: 0 });
    const sHigh = new Skill({ selfId: 3, name: 'Power Strike', level: 9, passive: false, spell: false,
        mp: 5, hp: 0, power: 150, distance: 40, hitTime: 1080, reuse: 3000, buff: 0 });
    const skills = [sLow, sHigh];
    const fighter = {
        fetchClassId: () => 0, fetchLevel: () => 10, fetchHp: () => 500, fetchMaxHp: () => 500,
        fetchMp: () => 500, fetchMaxMp: () => 500, fetchLocX: () => 0, fetchLocY: () => 0,
        skillset: { skills, fetchSkills: () => skills, fetchSkill: id => skills.find(s => s.fetchSelfId() === id) },
        backpack: { fetchTotalWeaponKind: () => 'Weapon.Sword', fetchEquippedArmors: () => [] }
    };
    const dummyTarget = { fetchId: () => 99, fetchHp: () => 5000, fetchLocX: () => 30, fetchLocY: () => 0 };
    assert.strictEqual(BotCombatUtility.select(fighter, dummyTarget, 'dps', { pvp: true })?.skill, sHigh,
        'cached SkillModel set picks higher power skill');
    sLow.fetchPower = () => 9999;
    assert.strictEqual(BotCombatUtility.select(fighter, dummyTarget, 'dps', { pvp: true })?.skill, sLow,
        'own-method override on SkillModel must bypass compiled set cache');
    delete sLow.fetchPower;
    Object.defineProperty(sLow, 'fetchPower', { value: () => 9999, configurable: true, enumerable: false });
    assert.strictEqual(BotCombatUtility.select(fighter, dummyTarget, 'dps', { pvp: true })?.skill, sLow,
        'non-enumerable method override on SkillModel must bypass compiled set cache');
    delete sLow.fetchPower;
    // In-place model field mutation must invalidate compiled SkillModel array cache.
    assert.strictEqual(BotCombatUtility.select(fighter, dummyTarget, 'dps', { pvp: true })?.skill, sHigh);
    sHigh.model.mp = 9999;
    assert.strictEqual(BotCombatUtility.select(fighter, dummyTarget, 'dps', { pvp: true })?.skill, sLow,
        'in-place SkillModel.model.mp mutation must invalidate compiled cache');
    sHigh.model.mp = 5;

    // evaluate() with undefined/null skill must return null (never run full select()).
    assert.strictEqual(BotCombatUtility.evaluate(fighter, dummyTarget, undefined, 'dps', { pvp: true }), null,
        'evaluate with undefined skill must return null');
    assert.strictEqual(BotCombatUtility.evaluate(fighter, dummyTarget, null, 'dps', { pvp: true }), null,
        'evaluate with null skill must return null');

    // Null entries inside bot.skillset.skills must not crash dynamic flag collection.
    const sparseFighter = {
        ...fighter,
        canUseSkill: (sk) => sk.fetchSelfId() === 3,
        skillset: { skills: [null, sLow], fetchSkills: () => [null, sLow] }
    };
    assert.strictEqual(BotCombatUtility.select(sparseFighter, dummyTarget, 'dps', { pvp: true })?.skill, sLow,
        'null skill entries in skillset must be skipped cleanly');

    // manaPrice() with omitted optional numeric fields (e.g. mAtk omitted on physical skill) must not throw.
    const evalLow = BotCombatUtility.evaluate(fighter, dummyTarget, sLow, 'dps', { pvp: true });
    const mpVerdict = BotCombatUtility.manaPrice({
        pAtk: 500, pDef: 200, targetHp: 5000, attackRate: 0.1, atkSpd: 300, castSpd: 333, restMsPerMp: 0
    }, evalLow);
    assert(mpVerdict && Number.isFinite(mpVerdict.rate) && mpVerdict.rate > 0,
        'manaPrice must coerce omitted optional numeric fields cleanly');

    // selectChargePlan() preserves explicit policy.matchupTarget and records ready rejections.
    const focus = new Skill({ selfId: 50, name: 'Focus Force', level: 1, passive: false, spell: false,
        mp: 7, hp: 0, power: 1, distance: 0, hitTime: 1000, reuse: 0, buff: 0 });
    const blaster = new Skill({ selfId: 54, name: 'Force Blaster', level: 1, passive: false, spell: false,
        mp: 21, hp: 0, power: 200, distance: 600, hitTime: 1000, reuse: 0, buff: 0 });
    const monk = {
        fetchClassId: () => 47, fetchLevel: () => 50, fetchHp: () => 1000, fetchMaxHp: () => 1000,
        fetchMp: () => 200, fetchMaxMp: () => 200, fetchCharges: () => 0, fetchLocX: () => 0, fetchLocY: () => 0,
        skillset: { skills: [focus, blaster] },
        backpack: { fetchTotalWeaponKind: () => 'Weapon.DualFist', fetchEquippedArmors: () => [] }
    };
    const rej = [];
    const planWeak = BotCombatUtility.selectChargePlan(monk, 'dps',
        { pvp: true, rejectedAlternatives: rej, matchupTarget: { vulnerabilities: {}, basePDef: 100, pDef: 400 } }, dummyTarget);
    const planNorm = BotCombatUtility.selectChargePlan(monk, 'dps', { pvp: true }, dummyTarget);
    assert(planWeak && planNorm && planWeak.score < planNorm.score - 200,
        'selectChargePlan must honor explicit policy.matchupTarget defense ratio');
    assert(rej.some((entry) => entry.skillId === 54 && entry.reason === 'charges'),
        'selectChargePlan must populate rejectedAlternatives from ready selection');

    const hpGated = {
        selfId: 1159, fetchSelfId: () => 1159, fetchName: () => 'CDL', fetchConsumedMp: () => 20, fetchPassive: () => false,
        fetchSemantic: () => ({ condition: { actorHpPercentAtMost: 30 } }), fetchSkillType: () => C4SkillRules.DEATH_LINK,
        fetchTargetKind: () => 'enemy', fetchDistance: () => 600, fetchPower: () => 80, fetchSpell: () => true, fetchHitTime: () => 1500
    };
    const nanMaxActor = {
        fetchClassId: () => 12, fetchLevel: () => 55, fetchHp: () => 500, fetchMaxHp: () => undefined,
        fetchMp: () => 500, fetchMaxMp: () => 500, fetchLocX: () => 0, fetchLocY: () => 0,
        skillset: { skills: [hpGated] }, backpack: { fetchTotalWeaponKind: () => '', fetchEquippedArmors: () => [] }
    };
    assert.strictEqual(BotCombatUtility.evaluate(nanMaxActor, dummyTarget, hpGated, 'mage', { pvp: true })?.skill.fetchSelfId(), 1159,
        'undefined/NaN maxHp must not falsely reject actorHpPercentAtMost');

    assert.strictEqual(ColdClassPolicy.select(hawkeye, { hp: hawkeye.maxHp, mp: hawkeye.maxMp,
        cooldowns: {}, time: -500, mob, mobHp: mob.maxHp }), null,
        'negative cold timestamp treats unset cooldown 0 as still cooling down');
    assert.strictEqual(ColdClassPolicy.select(hawkeye, { hp: hawkeye.maxHp, mp: hawkeye.maxMp,
        cooldowns: {}, time: undefined, mob, mobHp: mob.maxHp }), null,
        'undefined/NaN cold timestamp blocks reuse consistently with skillReadyInMs');
}

console.log('test_bot_mana_price passed');
