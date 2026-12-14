const assert = require('assert');

require('../src/Global');

const Attack = invoke('GameServer/Actor/Attack');
const EffectStore = invoke('GameServer/Effects/EffectStore');
const Formulas = invoke('GameServer/Formulas');

function actor() {
    return {
        soulshotLoaded: false,
        spiritshotLoaded: false,
        fetchId: () => 2000001,
        fetchLocX: () => 1,
        fetchLocY: () => 2,
        fetchLocZ: () => 3,
        fetchHp: () => 1000,
        fetchMaxHp: () => 1000,
        fetchCollectivePAtk: () => 100,
        fetchCollectiveMAtk: () => 100,
        fetchCollectiveAtkSpd: () => 333,
        fetchCollectiveCastSpd: () => 666,
        backpack: {
            fetchTotalWeaponPAtkRnd: () => 0,
            isAutoShotEnabled: () => false,
            fetchAutoSpiritshotKind: () => null
        }
    };
}

function target() {
    return {
        effects: {},
        fetchCollectivePDef: () => 100,
        fetchCollectiveMDef: () => 50,
        fetchDex: () => 30,
        fetchLocX: () => 0,
        fetchLocY: () => 0,
        fetchLocZ: () => 0,
        fetchHead: () => 8192
    };
}

function skill({ spell, power, trait, skillType }) {
    return {
        fetchSpell: () => spell,
        fetchPower: () => power,
        fetchSemantic: () => ({
            ...(trait ? { trait } : {}),
            ...(skillType ? { skillType } : {})
        })
    };
}

const magicNoShot = Math.round(Formulas.calcMagicDamage(100, 10, 50));
const magicWithSpiritshot = Math.round(Formulas.calcMagicDamage(100, 10, 50, { spiritshot: true }));
assert.strictEqual(magicNoShot, 182, 'magic damage should use 91 * sqrt(MAtk) * power / MDef');
assert.strictEqual(magicWithSpiritshot, 257, 'spiritshot should multiply MAtk before sqrt, not final damage');

const physicalWithSoulshot = Math.round(Formulas.calcPhysicalDamage(100, 0, 100, 25, { soulshot: true }));
assert.strictEqual(physicalWithSoulshot, 158, 'physical skills should add skill power after soulshot boosts PAtk');
assert.strictEqual(Math.round(Formulas.calcMeleeAtkTime(1000)), 470, 'melee attack time should use the L2J 470000/rate constant');
assert.strictEqual(Formulas.calcMeleeAtkTime(1), 2700, 'melee attack time should keep the L2J low-rate guard');
assert.deepStrictEqual(
    Formulas.calcBowAttackTimes(345),
    { drawMs: 1500, reuseMs: 1500, cycleMs: 3000 },
    'a C4 bow should separate its sourced draw time from its weapon reuse delay'
);
assert.deepStrictEqual(
    Formulas.calcBowAttackTimes(690, 1500, 0.8),
    { drawMs: 750, reuseMs: 600, cycleMs: 1350 },
    'bow attack speed and reuse modifiers should scale the two phases independently'
);
assert.strictEqual(Math.round(Formulas.calcRemoteAtkTime(1500, 333)), 1500, 'skill hit time should scale with the 333/rate constant');

const castActor = actor();
const timingAttack = new Attack();
const castSkill = {
    fetchHitTime: () => 1500,
    fetchSemantic: () => ({})
};
assert.strictEqual(timingAttack.calculatedSkillHitTime(castActor, castSkill, true), 750,
    'magic hit time should first scale with cast speed');
castActor.spiritshotLoaded = true;
assert.strictEqual(timingAttack.calculatedSkillHitTime(castActor, castSkill, true), 525,
    'a loaded spiritshot should reduce magic hit time to the sourced 70 percent');
castActor.blessedSpiritshotLoaded = true;
assert.strictEqual(timingAttack.calculatedSkillHitTime(castActor, castSkill, true), 525,
    'a blessed spiritshot should use the same cast-time modifier as a regular spiritshot');
assert.strictEqual(timingAttack.calculatedSkillHitTime(castActor, {
    fetchHitTime: () => 1000,
    fetchSemantic: () => ({})
}, true), 500, 'spiritshot acceleration must preserve the sourced 500 ms minimum cast time');
assert.strictEqual(timingAttack.calculatedSkillHitTime(castActor, {
    fetchHitTime: () => 5000,
    fetchSemantic: () => ({ staticHitTime: true })
}, true), 5000, 'static hit times must ignore both cast speed and spiritshots');
assert.strictEqual(timingAttack.calculatedSkillHitTime(castActor, {
    fetchHitTime: () => 600,
    fetchSemantic: () => ({})
}, true), 500, 'a spiritshot cast of a 600 ms magic skill (300 ms scaled, 210 ms with the shot) stops at the 500 ms floor');
assert.strictEqual(timingAttack.calculatedSkillHitTime(castActor, {
    fetchHitTime: () => 400,
    fetchSemantic: () => ({})
}, true), 140, 'a magic skill with a base cast time under 500 ms has no floor');
const fastFighter = { ...actor(), fetchCollectiveAtkSpd: () => 999, spiritshotLoaded: true };
assert.strictEqual(timingAttack.calculatedSkillHitTime(fastFighter, {
    fetchHitTime: () => 1080,
    fetchSemantic: () => ({})
}, false), 500, 'C4: a physical skill with a base of at least 500 ms has the same 500 ms floor (360 ms scaled)');
assert.strictEqual(Math.round(timingAttack.calculatedSkillHitTime(fastFighter, {
    fetchHitTime: () => 1800,
    fetchSemantic: () => ({})
}, false)), 600, 'a physical skill scales with attack speed and ignores a loaded spiritshot');
assert.strictEqual(Math.round(timingAttack.calculatedSkillHitTime(fastFighter, {
    fetchHitTime: () => 300,
    fetchSemantic: () => ({})
}, false)), 100, 'a physical skill with a base cast time under 500 ms has no floor');

// Formulas.calcSkillHitTime is the one cast-time rule for hot, cold and the raid estimate
// (rounded: the speed ratio leaves float noise such as 999.9999999999999).
const hitTime = (base, speed, options) => Math.round(Formulas.calcSkillHitTime(base, speed, options) * 1000) / 1000;
assert.strictEqual(hitTime(1000, 333, { magic: true }), 1000, 'base cast time at speed 333');
assert.strictEqual(hitTime(1000, 333, { magic: true, spiritshot: true }), 699, 'spiritshot: 70% of a magic cast, whole ms');
assert.strictEqual(hitTime(1000, 333, { spiritshot: true }), 1000, 'spiritshot does not speed up a physical skill');
assert.strictEqual(hitTime(500, 1332, { magic: true }), 500, 'magic, base 500 ms: 500 ms floor');
assert.strictEqual(hitTime(498, 999, { magic: true }), 166, 'magic, base under 500 ms: no floor');
assert.strictEqual(hitTime(500, 1332), 500, 'physical, base 500 ms: 500 ms floor');
assert.strictEqual(hitTime(300, 999), 100, 'physical, base under 500 ms: no floor');
assert.strictEqual(hitTime(5000, 1332, { magic: true, spiritshot: true, staticHitTime: true }), 5000,
    'a static skill keeps its base cast time');

// Formulas.magicCriticalRate: C4 base 8 per mille, times the WIT bonus with a weapon, cap 300.
const mCrit = (options) => Math.round(Formulas.magicCriticalRate(options) * 10) / 10;
assert.strictEqual(mCrit({}), 8, 'C4 base magic critical rate is 8 per mille');
assert.strictEqual(Formulas.rollCritical(Formulas.magicCriticalRate({}), () => 0.0079), true, 'rng 0.0079 crits at 8 per mille');
assert.strictEqual(Formulas.rollCritical(Formulas.magicCriticalRate({}), () => 0.009), false, 'rng 0.009 does not crit at 8 per mille');
assert.strictEqual(mCrit({ wit: 30 }), 8, 'without a weapon WIT does not count');
assert.strictEqual(mCrit({ wit: 20, weapon: true }), 8, 'WIT 20 with a weapon: 8.0 per mille (WIT bonus 1.00)');
assert.strictEqual(mCrit({ wit: 30, weapon: true }), 13, 'WIT 30 with a weapon: 13.04 per mille (WIT bonus 1.63)');
assert.strictEqual(mCrit({ wit: 40, weapon: true }), 21.2, 'WIT 40 with a weapon: 21.2 per mille (WIT bonus 2.65)');
assert.strictEqual(mCrit({ multiplier: 4 }), 32, 'Wild Magic level 2 quadruples the rate');
assert.strictEqual(mCrit({ add: 10 }), 18, 'flat bonuses add after the multipliers');
assert.strictEqual(mCrit({ multiplier: 100, wit: 40, weapon: true }), 300, 'capped at 300 per mille');
assert.strictEqual(mCrit({ add: -50 }), 0, 'never below zero');

const attack = new Attack();
const magicActor = actor();
magicActor.spiritshotLoaded = true;
const castDamage = attack.prepareSkillDamage(magicActor, target(), skill({ spell: true, power: 10 }), true, () => 0.99);
assert.strictEqual(castDamage, 257, 'magic skill damage should follow C4 magic formula with spiritshot');
assert.strictEqual(magicActor.spiritshotLoaded, false, 'magic skill should clear used spiritshot charge');

const shieldedMagicTarget = target();
shieldedMagicTarget.fetchHead = () => 0;
shieldedMagicTarget.backpack = {
    fetchTotalShieldRate: () => 100,
    fetchTotalShieldPDef: () => 100
};
const shieldedMagicActor = actor();
shieldedMagicActor.fetchLocX = () => 1;
shieldedMagicActor.fetchLocY = () => 0;
const shieldedMagicDamage = attack.prepareSkillDamage(shieldedMagicActor, shieldedMagicTarget, skill({ spell: true, power: 10 }), true, () => 0.99);
assert.strictEqual(
    shieldedMagicDamage,
    magicNoShot,
    'magic skill damage should ignore shield P.Def and shield block rolls'
);

const blessedMagicActor = actor();
blessedMagicActor.spiritshotLoaded = true;
blessedMagicActor.blessedSpiritshotLoaded = true;
const blessedCastDamage = attack.prepareSkillDamage(blessedMagicActor, target(), skill({ spell: true, power: 10 }), true, () => 0.99);
assert.strictEqual(blessedCastDamage, Math.round(Formulas.calcMagicDamage(100, 10, 50, { blessedSpiritshot: true })), 'magic skill damage should use blessed spiritshot MAtk boost');
assert.strictEqual(blessedMagicActor.spiritshotLoaded, false, 'magic skill should clear used blessed spiritshot charge');
assert.strictEqual(blessedMagicActor.blessedSpiritshotLoaded, false, 'magic skill should clear blessed spiritshot marker');

const surrenderedTarget = target();
EffectStore.apply(surrenderedTarget, {
    key: 'surrender_to_earth',
    id: 1223,
    level: 15,
    type: 'debuff',
    stats: { earthVuln: 1.3 },
    durationMs: 15000
});
const earthDamage = attack.prepareSkillDamage(actor(), surrenderedTarget, skill({ spell: true, power: 10, trait: 'earth' }), true, () => 0.99);
assert.strictEqual(
    earthDamage,
    Math.round(Formulas.calcMagicDamage(100, 10, 50) * 1.3),
    'magic skill damage should apply sourced elemental vulnerability multipliers by trait'
);

const fullHpDeathLinkPower = Formulas.calcDeathLinkPower(108, 1000, 1000);
const lowHpDeathLinkPower = Formulas.calcDeathLinkPower(108, 250, 1000);
assert(Math.abs(fullHpDeathLinkPower - (108 * Math.pow(1.7165 - 1, 2) * 0.577)) < 1e-9, 'Death Link power should follow sourced full-HP L2J formula');
assert(lowHpDeathLinkPower > fullHpDeathLinkPower, 'Death Link power should increase as caster HP drops');
const deathLinkActor = actor();
deathLinkActor.fetchHp = () => 250;
deathLinkActor.fetchMaxHp = () => 1000;
const deathLinkDamage = attack.prepareSkillDamage(deathLinkActor, target(), skill({ spell: true, power: 108, trait: 'dark', skillType: 'deathLink' }), true, () => 0.99);
assert.strictEqual(
    deathLinkDamage,
    Math.round(Formulas.calcMagicDamage(100, lowHpDeathLinkPower, 50)),
    'Curse Death Link should scale magic damage with sourced caster-HP power modifier'
);
assert.strictEqual(
    Formulas.calcDrainHeal({ damage: 300, targetHp: 100, absorbPart: 0.8 }),
    80,
    'Drain should absorb from actual HP damage instead of overkill damage'
);
assert.strictEqual(
    Formulas.calcDrainHeal({ damage: 0, targetHp: 0, absorbAbs: 243 }),
    243,
    'Corpse drain should restore sourced absolute HP without damage'
);

const poisonVulnerableTarget = target();
EffectStore.apply(poisonVulnerableTarget, {
    key: 'surrender_to_poison',
    id: 1224,
    level: 17,
    type: 'debuff',
    stats: { poisonVuln: 1.3 },
    durationMs: 15000
});
const poisonDirectDamage = attack.prepareSkillDamage(actor(), poisonVulnerableTarget, skill({ spell: true, power: 10, trait: 'poison' }), true, () => 0.99);
assert.strictEqual(
    poisonDirectDamage,
    Math.round(Formulas.calcMagicDamage(100, 10, 50)),
    'non-elemental poison vulnerability should not be applied as direct magic damage'
);

const physicalActor = actor();
physicalActor.soulshotLoaded = true;
const strikeDamage = attack.prepareSkillDamage(physicalActor, target(), skill({ spell: false, power: 25 }), false, () => 0.99);
assert.strictEqual(strikeDamage, 158, 'physical skill damage should follow C4 physical formula with soulshot');
assert.strictEqual(physicalActor.soulshotLoaded, false, 'physical skill should clear used soulshot charge');

const physicalChargeActor = actor();
let soulshotConsumed = false;
let spiritshotConsumed = false;
physicalChargeActor.backpack.consumeSoulshot = (session, callback) => {
    soulshotConsumed = true;
    callback(true);
};
physicalChargeActor.backpack.consumeSpiritshot = (session, callback) => {
    spiritshotConsumed = true;
    callback(true);
};
attack.chargeShotForSkill({
    actor: physicalChargeActor,
    dataSendToMeAndOthers() {}
}, physicalChargeActor, false);
assert.strictEqual(soulshotConsumed, false, 'physical skill should not charge soulshot before the hotbar toggle is enabled');
physicalChargeActor.backpack.isAutoShotEnabled = () => true;
attack.chargeShotForSkill({
    actor: physicalChargeActor,
    dataSendToMeAndOthers() {}
}, physicalChargeActor, false);
assert.strictEqual(soulshotConsumed, true, 'physical skill should try to charge soulshot');
assert.strictEqual(spiritshotConsumed, false, 'physical skill should not try to charge spiritshot');
assert.strictEqual(physicalChargeActor.soulshotLoaded, true, 'physical skill should load soulshot on successful consume');

const magicChargeActor = actor();
soulshotConsumed = false;
spiritshotConsumed = false;
const chargePackets = [];
magicChargeActor.backpack.consumeSoulshot = (session, callback) => {
    soulshotConsumed = true;
    callback(true);
};
magicChargeActor.backpack.consumeSpiritshot = (session, callback) => {
    spiritshotConsumed = true;
    callback(true, { skillId: 2157 });
};
magicChargeActor.backpack.fetchAutoSpiritshotKind = () => 'spiritshot';
attack.chargeShotForSkill({
    actor: magicChargeActor,
    dataSendToMeAndOthers(packet) { chargePackets.push(packet); }
}, magicChargeActor, true);
assert.strictEqual(soulshotConsumed, false, 'magic skill should not try to charge soulshot');
assert.strictEqual(spiritshotConsumed, true, 'magic skill should try to charge spiritshot');
assert.strictEqual(magicChargeActor.spiritshotLoaded, true, 'magic skill should load spiritshot on successful consume');
assert(chargePackets.some((packet) => packet[0] === 0x48 && packet.readInt32LE(9) === 2157), 'magic skill should broadcast the consumed spiritshot grade animation');

magicChargeActor.spiritshotLoaded = false;
spiritshotConsumed = false;
attack.chargeShotForSkill({
    actor: magicChargeActor,
    dataSendToMeAndOthers() {}
}, magicChargeActor, true, { fetchSsBoost: () => 0 });
assert.strictEqual(spiritshotConsumed, true,
    'a magic heal or buff should consume spiritshots even when it has no offensive ssBoost');

// Canonical C4 combat/stat/weight/enchant/resurrect/debuff/sell regression checks (Wave 6A).
{
    const CalculateStats = invoke('GameServer/Actor/Generics/CalculateStats');
    const EffectStore = invoke('GameServer/Effects/EffectStore');
    const EffectRestrictions = invoke('GameServer/Effects/EffectRestrictions');
    const C4WeightPenalty = invoke('GameServer/Items/C4WeightPenalty');
    const C4EnchantRules = invoke('GameServer/Items/C4EnchantRules');
    const C4SkillRules = invoke('GameServer/Skills/C4SkillRules');
    const C4SkillEffects = invoke('GameServer/Skills/C4SkillEffects');
    const NpcSellRules = invoke('GameServer/Items/NpcSellRules');
    const EtcStatusUpdate = invoke('GameServer/Network/Response/EtcStatusUpdate');

    // 1. Hard stat caps (500 crit, 1500 atkSpd, 1999 castSpd, 250 runSpd) + below-cap positive control.
    const makeActor = (loadVal = 0, isBot = false) => {
        let hp = 1000, maxHp = 1000, mp = 500, maxMp = 500, cp = 200, maxCp = 200;
        let load = loadVal, maxLoad = 1000, weightPenalty = 0, expertisePenalty = 0;
        let crit = 0, atkSpd = 0, castSpd = 0, runSpd = 0, walkSpd = 0, wit = 30;
        const sent = [];
        return {
            isBot,
            sent,
            session: { botSession: isBot, dataSendToMe: (pkt) => sent.push(pkt) },
            fetchId: () => 999100,
            fetchLevel: () => 75,
            fetchClassId: () => 2,
            fetchStr: () => 40, fetchDex: () => 35, fetchCon: () => 40,
            fetchInt: () => 21, fetchWit: () => 30, fetchMen: () => 25,
            fetchPAtk: () => 100, fetchMAtk: () => 100, fetchPDef: () => 100, fetchMDef: () => 100,
            fetchAccur: () => 0, fetchEvasion: () => 0, fetchCritical: () => 120,
            fetchAtkSpd: () => 400, fetchWalkSpd: () => 80, fetchRunSpd: () => 140,
            isSpellcaster: () => false,
            fetchHp: () => hp, setHp: (v) => { hp = v; }, fetchMaxHp: () => maxHp, setMaxHp: (v) => { maxHp = v; },
            fetchMp: () => mp, setMp: (v) => { mp = v; }, fetchMaxMp: () => maxMp, setMaxMp: (v) => { maxMp = v; },
            fetchCp: () => cp, setCp: (v) => { cp = v; }, fetchMaxCp: () => maxCp, setMaxCp: (v) => { maxCp = v; },
            fetchLoad: () => load, setLoad: (v) => { load = v; },
            fetchMaxLoad: () => maxLoad, setMaxLoad: (v) => { maxLoad = v; },
            fetchWeightPenalty: () => weightPenalty, setWeightPenalty: (v) => { weightPenalty = v; },
            fetchExpertisePenalty: () => expertisePenalty, setExpertisePenalty: (v) => { expertisePenalty = v; },
            setCollectivePAtk() {}, setCollectiveMAtk() {}, setCollectivePDef() {}, setCollectiveMDef() {},
            setCollectiveAccur() {}, setCollectiveEvasion() {},
            fetchCollectiveCritical: () => crit, setCollectiveCritical: (v) => { crit = v; },
            fetchCollectiveAtkSpd: () => atkSpd, setCollectiveAtkSpd: (v) => { atkSpd = v; },
            fetchCollectiveCastSpd: () => castSpd, setCollectiveCastSpd: (v) => { castSpd = v; },
            fetchCollectiveWit: () => wit, setCollectiveWit: (v) => { wit = v; },
            fetchCollectiveWalkSpd: () => walkSpd, setCollectiveWalkSpd: (v) => { walkSpd = v; },
            fetchCollectiveRunSpd: () => runSpd, setCollectiveRunSpd: (v) => { runSpd = v; },
            backpack: {
                fetchItems: () => [],
                fetchTotalArmorBonusMp: () => 0,
                fetchTotalLoad: () => load,
                fetchTotalWeaponPAtk: () => 200, fetchTotalWeaponMAtk: () => 100,
                fetchTotalArmorPDef: () => 200, fetchTotalArmorMDef: () => 100,
                fetchTotalWeaponAccur: () => 0, fetchTotalArmorEvasion: () => 0,
                fetchTotalWeaponCritical: () => 120, fetchTotalWeaponAtkSpd: () => 400
            }
        };
    };

    const capped = makeActor(0);
    CalculateStats({}, capped);
    assert(capped.fetchCollectiveCritical() < 500, 'positive control: unbuffed crit stays below cap');
    EffectStore.apply(capped, {
        key: 'cap_test', id: 99999, level: 1, type: 'buff',
        stats: { pCritRateAdd: 800, pAtkSpdMul: 8, castSpdMul: 8, runSpdAdd: 400 }
    });
    CalculateStats({}, capped);
    assert.strictEqual(capped.fetchCollectiveCritical(), 500, 'C4 Critical Rate hard cap is 500');
    assert.strictEqual(capped.fetchCollectiveAtkSpd(), 1500, 'C4 Atk.Spd hard cap is 1500');
    assert.strictEqual(capped.fetchCollectiveCastSpd(), 1999, 'C4 Cast.Spd hard cap is 1999');
    assert.strictEqual(capped.fetchCollectiveRunSpd(), 250, 'C4 RunSpd hard cap is 250');

    // 2. Weight Penalty (4270) grade 0..4, EtcStatusUpdate packet, combat/move restrictions, bot unload guard.
    const player = makeActor(0, false);
    CalculateStats({}, player);
    const maxLoad = player.fetchMaxLoad();
    assert.strictEqual(player.fetchWeightPenalty(), 0);
    assert.strictEqual(EffectRestrictions.canAttack(player), true);
    assert.strictEqual(EffectRestrictions.canMove(player), true);

    player.setLoad(Math.ceil(maxLoad * 0.85));
    CalculateStats.refresh({}, player);
    assert.strictEqual(player.fetchWeightPenalty(), 3, '85% load triggers Weight Penalty Lv 3');
    assert.strictEqual(EtcStatusUpdate(player).readInt32LE(5), 3, 'EtcStatusUpdate writes Weight Penalty grade');
    assert.strictEqual(EffectRestrictions.canAttack(player), false, 'Weight Penalty Lv 3 blocks attacks');
    assert.strictEqual(EffectRestrictions.canCast(player), false, 'Weight Penalty Lv 3 blocks skills');
    assert.strictEqual(EffectRestrictions.canMove(player), true, 'Weight Penalty Lv 3 still allows slow movement');

    player.setLoad(Math.ceil(maxLoad * 1.05));
    CalculateStats.refresh({}, player);
    assert.strictEqual(player.fetchWeightPenalty(), 4, '105% load triggers Weight Penalty Lv 4');
    assert.strictEqual(EffectRestrictions.canMove(player), false, 'Weight Penalty Lv 4 immobilizes players');

    const bot = makeActor(0, true);
    CalculateStats({}, bot);
    bot.setLoad(Math.ceil(bot.fetchMaxLoad() * 1.05));
    CalculateStats.refresh({}, bot);
    assert.strictEqual(bot.fetchWeightPenalty(), 4);
    assert.strictEqual(EffectRestrictions.canMove(bot), true, 'bot inventory safety guard prevents unload deadlock at 100% weight');
    assert.strictEqual(C4WeightPenalty.penalty(bot), 4);

    // 3. Shield perfect block default 5%, Chant of Life Lv 12 = 48, NpcSellRules 0-price = 0.
    assert.strictEqual(Formulas.DEFAULT_PERFECT_SHIELD_BLOCK_RATE, 5, 'C4 shield perfect block default is 5%');
    assert.strictEqual(Formulas.rollShieldUse({ shieldRate: 20, dex: 30, facing: true }, () => 0.96), Formulas.SHIELD_DEFENSE_PERFECT_BLOCK);
    assert.strictEqual(C4SkillRules.resolve({ selfId: 1229, level: 12 }).hot.healByLevel[11], 48, 'Chant of Life Lv 12 HoT is 48');
    assert.strictEqual(NpcSellRules.npcBuyPrice(0), 0, 'zero-price items sell for 0 Adena');
    assert.strictEqual(NpcSellRules.npcBuyPrice(100), 50, 'positive control: priced items sell for half price');

    // 4. Mage vs fighter weapon enchant chance + 2H/dual/fist/pole P.Atk scaling.
    const arcanaMace = { isWeapon: () => true, isArmor: () => false, fetchSelfId: () => 6579, fetchKind: () => 'Weapon.Blunt', fetchRank: () => 'S', fetchSlot: () => 7, fetchEnchantLevel: () => 10, fetchPAtk: () => 225, fetchMAtk: () => 175 };
    const forgottenBlade = { isWeapon: () => true, isArmor: () => false, fetchSelfId: () => 6364, fetchKind: () => 'Weapon.Sword', fetchRank: () => 'S', fetchSlot: () => 7, fetchEnchantLevel: () => 10, fetchPAtk: () => 281, fetchMAtk: () => 132 };
    const dragonHunterAxe = { isWeapon: () => true, isArmor: () => false, fetchSelfId: () => 6369, fetchKind: () => 'Weapon.Blunt', fetchRank: () => 'S', fetchSlot: () => 14, fetchEnchantLevel: () => 10, fetchPAtk: () => 342, fetchMAtk: () => 132 };
    assert.strictEqual(C4EnchantRules.chanceFor('weapon', 'normal', C4EnchantRules.DEFAULTS, arcanaMace), 40, 'mage weapons enchant at 40%');
    assert.strictEqual(C4EnchantRules.chanceFor('weapon', 'normal', C4EnchantRules.DEFAULTS, forgottenBlade), 66, 'fighter weapons enchant at 66%');
    assert.strictEqual(C4EnchantRules.statBonus(forgottenBlade, 'pAtk'), 85, '+10 S 1H sword gains +85 P.Atk');
    assert.strictEqual(C4EnchantRules.statBonus(dragonHunterAxe, 'pAtk'), 102, '+10 S 2H fighter blunt gains +102 P.Atk');

    // 5. CON debuff stat resistance + post-resist [1, 99] clamp + magic half-damage resist + WIT resurrection scaling.
    const stunVsCon43 = Formulas.calcSkillEffectSuccessRate({
        baseChance: 50, attackerLevel: 40, targetLevel: 40, magicLevel: 40, levelDepend: 2,
        resistModifier: 1, resistStat: 'CON', targetBaseStat: 43
    });
    assert(Math.abs(stunVsCon43 - 38.637) < 0.05, `CON 43 stun resistance expected ~38.6%, got ${stunVsCon43}`);
    assert.strictEqual(Formulas.calcSkillEffectSuccessRate({
        baseChance: 95, attackerLevel: 60, targetLevel: 40, magicLevel: 60, levelDepend: 2, resistModifier: 1.2
    }), 99, 'vulnerability modifier stays clamped at 99%');
    assert.strictEqual(Formulas.calcSkillEffectSuccessRate({
        baseChance: 80, attackerLevel: 60, targetLevel: 40, magicLevel: 60, levelDepend: 2, resistModifier: 0
    }), 0, 'full immunity stays 0%');

    const rollsHalf = [0.99, 0.05];
    let ri = 0;
    const halfDamageRes = C4SkillEffects.execute(
        { dataSendToMe() {}, dataSendToMeAndOthers() {} },
        { fetchId: () => 1, fetchLevel: () => 50, fetchCollectiveMAtk: () => 300, fetchHp: () => 1000, fetchMaxHp: () => 1000, fetchKind: () => undefined, state: { fetchDead: () => false } },
        { fetchId: () => 2, fetchLevel: () => 55, fetchCollectiveMDef: () => 100, fetchHp: () => 1000, fetchMaxHp: () => 1000, fetchAttackable: () => true, state: { fetchDead: () => false } },
        {
            fetchSelfId: () => 1230, fetchLevel: () => 1, fetchPower: () => 100, fetchSpell: () => true,
            fetchSemantic: () => ({ skillType: C4SkillRules.DAMAGE, target: 'enemy', magicLevel: 50, levelDepend: 0 })
        },
        {
            magicSkill: true,
            rng: () => rollsHalf[ri++] ?? 0.5,
            attack: { prepareSkillDamage: () => 200, clearLoadedShot() {} }
        }
    );
    assert.strictEqual(halfDamageRes.halfResisted, true, 'magic attack failing roll1 and passing roll2 within 9 levels half-resists');
    assert.strictEqual(halfDamageRes.resisted, false);
    assert.strictEqual(halfDamageRes.damage, 100, 'half-resisted magic attack deals half damage');

    assert.strictEqual(Formulas.calcResurrectRestorePercent(70, 20), 70);
    assert.strictEqual(Formulas.calcResurrectRestorePercent(70, 30), 90);
    assert.strictEqual(typeof attack.positionContext({}, {}).night, 'boolean', 'positionContext wires day/night flag');

    // 6. Missed melee swing discharges loaded soulshot (C4).
    const origCalcHit = Formulas.calcHitChance;
    const origSetTimeout = global.setTimeout;
    const queuedTimers = [];
    try {
        Formulas.calcHitChance = () => false;
        global.setTimeout = (fn) => { queuedTimers.push(fn); return { unref() {} }; };
        const missAttack = new Attack();
        const missActor = {
            soulshotLoaded: true,
            fetchId: () => 55501,
            fetchCollectiveAtkSpd: () => 400,
            fetchCollectivePAtk: () => 100,
            fetchAtkRadius: () => 40,
            fetchLocX: () => 0, fetchLocY: () => 0, fetchLocZ: () => 0, fetchHead: () => 0,
            state: { fetchDead: () => false, fetchHits: () => false, setHits() {}, setCombats() {} },
            backpack: {
                fetchEquippedWeapon: () => null,
                fetchTotalWeaponPAtkRnd: () => 0,
                fetchTotalWeaponKind: () => 'Weapon.Sword',
                isAutoShotEnabled: () => false
            },
            automation: { abortAll() {} }
        };
        const missTarget = {
            fetchId: () => 55502,
            fetchKind: () => 'Monster',
            fetchHp: () => 500, fetchMaxHp: () => 500, fetchLevel: () => 40,
            fetchCollectivePDef: () => 100, fetchCollectiveEvasion: () => 100,
            fetchLocX: () => 10, fetchLocY: () => 0, fetchLocZ: () => 0, fetchHead: () => 0,
            fetchAttackable: () => true,
            state: { fetchDead: () => false },
            isDead: () => false
        };
        const missSession = {
            actor: missActor,
            dataSendToMe() {},
            dataSendToMeAndOthers() {},
            dataSendToOthers() {}
        };
        missAttack.meleeHit(missSession, missTarget);
        const initialTimers = queuedTimers.splice(0);
        for (const fn of initialTimers) fn();
        assert.strictEqual(missActor.soulshotLoaded, false, 'missed melee swing must discharge loaded soulshot');
    } finally {
        Formulas.calcHitChance = origCalcHit;
        global.setTimeout = origSetTimeout;
    }

    // 7. Seven Signs Orator/Preacher applySigns sends canonical C4 level 2 effect.
    const SSQWorld = require('../src/GameServer/Events/SevenSigns/World');
    const SSQCatalog = require('../src/GameServer/Events/SevenSigns/Catalog');
    const SSQRules = require('../src/GameServer/Events/SevenSigns/Rules');
    const EffectTicker = invoke('GameServer/Effects/EffectTicker');
    const ssqPt = SSQCatalog.locations[8094][0];
    const ssqActor = {
        fetchId: () => 77701,
        fetchClassId: () => 0,
        fetchLocX: () => ssqPt[0],
        fetchLocY: () => ssqPt[1],
        fetchLocZ: () => ssqPt[2],
        fetchIsOnline: () => true,
        isDead: () => false
    };
    const ssqSession = { actor: ssqActor, dataSendToMe() {}, dataSendToMeAndOthers() {} };
    const origScheduleExpiry = EffectTicker.scheduleExpiry;
    const origRefreshStats = EffectTicker.refreshStats;
    const origRefreshEffects = EffectTicker.refreshEffects;
    try {
        EffectTicker.scheduleExpiry = () => {};
        EffectTicker.refreshStats = () => {};
        EffectTicker.refreshEffects = () => {};
        SSQWorld.sync({
            world: { user: { sessions: [ssqSession] } },
            state: {
                period: SSQRules.VALIDATE,
                winner: SSQRules.DAWN,
                owners: { [SSQRules.GNOSIS]: SSQRules.DAWN },
                players: { 77701: { side: SSQRules.DAWN } },
                start: 0
            },
            cfg: { rotation: 60000, restrictDungeons: false },
            phase: 'validation',
            population: 'validation/0',
            scanAt: 0
        }, 1000);
        const ssqEffects = EffectStore.list(ssqActor).filter((e) => e.key === 'seven_signs');
        assert.strictEqual(ssqEffects.length, 1, 'Orator buff applied near 8094');
        assert.strictEqual(ssqEffects[0].level, 2, 'C4 Orator/Preacher effect packet uses level 2');
    } finally {
        EffectTicker.scheduleExpiry = origScheduleExpiry;
        EffectTicker.refreshStats = origRefreshStats;
        EffectTicker.refreshEffects = origRefreshEffects;
    }

    // 8. Weight Penalty downward transitions (4 -> 2 -> 1 -> 0) and stable CalculateStats inputKey.
    {
        const C4WeightPenalty = require('../src/GameServer/Items/C4WeightPenalty');
        const EffectRestrictions = invoke('GameServer/Effects/EffectRestrictions');
        const calculateStats = invoke('GameServer/Actor/Generics/CalculateStats');
        let wpLoad = 10500;
        let wpGrade = 0;
        const wpActor = {
            effects: {},
            hennaStats: {},
            fetchLevel: () => 40,
            fetchClassId: () => 1,
            fetchStr: () => 40, fetchDex: () => 30, fetchCon: () => 43,
            fetchInt: () => 21, fetchWit: () => 11, fetchMen: () => 25,
            fetchHp: () => 1000, fetchMp: () => 500, fetchCp: () => 200,
            fetchMaxHp: () => 1000, fetchMaxMp: () => 500, fetchMaxCp: () => 200,
            fetchPAtk: () => 10, fetchMAtk: () => 10, fetchPDef: () => 80, fetchMDef: () => 40,
            fetchAccur: () => 0, fetchEvasion: () => 0, fetchCritical: () => 40,
            fetchAtkSpd: () => 300, fetchWalkSpd: () => 80, fetchRunSpd: () => 115,
            fetchMaxLoad: () => 10000,
            fetchLoad: () => wpLoad,
            fetchWeightPenalty: () => wpGrade,
            setWeightPenalty(v) { wpGrade = v; },
            isSpellcaster: () => 0,
            setMaxHp() {}, setHp() {}, setMaxMp() {}, setMp() {}, setMaxCp() {}, setCp() {},
            setMaxLoad() {}, setLoad() {},
            setCollectivePAtk() {}, setCollectiveMAtk() {}, setCollectivePDef() {}, setCollectiveMDef() {},
            setCollectiveAccur() {}, setCollectiveEvasion() {}, setCollectiveCritical() {},
            setCollectiveAtkSpd() {}, setCollectiveCastSpd() {}, setCollectiveWalkSpd() {}, setCollectiveRunSpd() {},
            backpack: {
                fetchItems: () => [],
                fetchTotalLoad: () => wpLoad,
                fetchTotalArmorBonusMp: () => 0,
                fetchTotalWeaponPAtk: () => null, fetchTotalWeaponMAtk: () => null,
                fetchTotalArmorPDef: () => null, fetchTotalArmorMDef: () => null,
                fetchTotalWeaponAccur: () => null, fetchTotalArmorEvasion: () => null,
                fetchTotalWeaponCritical: () => null, fetchTotalWeaponAtkSpd: () => null
            },
            session: { dataSendToMe() {} }
        };
        calculateStats({}, wpActor);
        assert.strictEqual(wpGrade, 4, '105% weight enters grade 4');
        assert.strictEqual(wpActor.effects.weight_penalty?.level, 4, 'grade 4 effect active');
        assert.strictEqual(EffectRestrictions.canMove(wpActor), false, 'grade 4 immobilizes player');
        assert.strictEqual(typeof wpActor.statsInputKey, 'string', 'CalculateStats keeps stable statsInputKey after weight sync');

        wpLoad = 7000;
        calculateStats({}, wpActor);
        assert.strictEqual(wpGrade, 2, '70% weight downgrades from grade 4 to grade 2');
        assert.strictEqual(wpActor.effects.weight_penalty?.level, 2, 'grade 4 effect must downgrade to grade 2');
        assert.strictEqual(EffectRestrictions.canMove(wpActor), true, 'downgrading to grade 2 restores movement');

        wpLoad = 5500;
        calculateStats({}, wpActor);
        assert.strictEqual(wpGrade, 1, '55% weight downgrades from grade 2 to grade 1');
        assert.strictEqual(wpActor.effects.weight_penalty?.level, 1, 'grade 2 effect must downgrade to grade 1');

        wpLoad = 4000;
        C4WeightPenalty.sync(wpActor);
        assert.strictEqual(wpGrade, 0, '40% weight clears penalty to grade 0');
        assert.strictEqual(wpActor.effects.weight_penalty, undefined, 'grade 0 removes weight_penalty effect');
    }

    // 9. default.ini [Enchant] reflects canonical C4 66% fighter / 40% mage rates.
    {
        const EnchantRules = invoke('GameServer/Items/C4EnchantRules');
        const cfg = EnchantRules.configWith(global.options?.default?.Enchant);
        const forgottenBlade = { selfId: 6364, template: { kind: 'Weapon.Sword' }, stats: { pAtk: 281, mAtk: 132 } };
        const arcanaMace = { selfId: 6579, template: { kind: 'Weapon.Blunt' }, stats: { pAtk: 225, mAtk: 175 } };
        assert.strictEqual(EnchantRules.chanceFor('weapon', 'normal', cfg, forgottenBlade), 66,
            'default.ini fighter weapon enchant chance must be 66%');
        assert.strictEqual(EnchantRules.chanceFor('weapon', 'normal', cfg, arcanaMace), 40,
            'default.ini mage weapon enchant chance must be 40%');
    }

    // 10. resolveMagicLevelOutcome draws only 1 rng() call when roll1 succeeds or diff > 9; 2 only on half-resist window.
    {
        let draws = 0;
        const fullOut = Formulas.resolveMagicLevelOutcome({ attackerLevel: 50, targetLevel: 50, magicLevel: 50, levelDepend: 0 }, () => { draws += 1; return 0.1; });
        assert.strictEqual(fullOut, 'full', 'equal-level spell succeeds on 0.1');
        assert.strictEqual(draws, 1, 'successful roll1 must consume exactly 1 rng() call');

        draws = 0;
        const farOut = Formulas.resolveMagicLevelOutcome({ attackerLevel: 40, targetLevel: 55, magicLevel: 40, levelDepend: 0 }, () => { draws += 1; return 0.99; });
        assert.strictEqual(farOut, 'resisted', 'diff > 9 spell resists on failed roll1');
        assert.strictEqual(draws, 1, 'diff > 9 failed roll1 must consume exactly 1 rng() call');

        const seq = [0.99, 0.1];
        draws = 0;
        const halfOut = Formulas.resolveMagicLevelOutcome({ attackerLevel: 45, targetLevel: 50, magicLevel: 45, levelDepend: 0 }, () => { draws += 1; return seq.shift(); });
        assert.strictEqual(halfOut, 'half', 'diff <= 9 failed roll1 + passing roll2 produces half damage');
        assert.strictEqual(draws, 2, 'diff <= 9 failed roll1 consumes 2 rng() calls');
    }

    // 11. Situational crit rate stays capped at 500, missed pet swings discharge Beast Soulshot, and day/night accuracy.
    {
        const attack = new Attack();
        const makeSituationalAttacker = (baseCrit) => ({
            effects: {
                focus_chance: {
                    key: 'focus_chance',
                    situationalStats: [{ position: 'behind', stats: { pCritRateMul: 2.0 } }]
                }
            },
            fetchCollectiveCritical: () => baseCrit,
            fetchLocX: () => -10, fetchLocY: () => 0, fetchLocZ: () => 0, fetchHead: () => 0,
            backpack: { fetchItems: () => [] }
        });
        const critTarget = { fetchLocX: () => 0, fetchLocY: () => 0, fetchLocZ: () => 0, fetchHead: () => 0 };
        assert.strictEqual(attack.fetchSituationalCriticalRate(makeSituationalAttacker(200), critTarget), 400,
            'positive control: behind-target situational pCritRateMul boosts 200 to 400');
        assert.strictEqual(attack.fetchSituationalCriticalRate(makeSituationalAttacker(450), critTarget), 500,
            'situational critical rate must respect C4 hard cap of 500');

        const petMiss = {
            soulshotLoaded: true,
            fetchIsPet: () => true,
            fetchCollectivePAtk: () => 50,
            fetchPAtkRnd: () => 10,
            fetchCollectiveCritical: () => 40,
            fetchLocX: () => 0, fetchLocY: () => 0, fetchLocZ: () => 0
        };
        const missRes = attack.prepareNpcMeleeHit(petMiss, critTarget, false);
        assert.strictEqual(missRes.damage, 0, 'missed pet swing deals 0 damage');
        assert.strictEqual(petMiss.soulshotLoaded, false, 'missed pet swing must discharge Beast Soulshot');

        assert.ok(Formulas.hitChance(100, 100, { night: true }) < Formulas.hitChance(100, 100, { night: false }),
            'night context must strictly reduce hitChance relative to daytime');
    }

    // 12. C4RulesNative boundary safety (NaN clamps, Infinity integer args, extreme/fractional weight ratios, null target stat).
    {
        const C4RulesNative = require('../src/GameServer/C4RulesNative');
        const HitRules = invoke('GameServer/Combat/HitRules');
        assert.strictEqual(C4RulesNative.clampCritRate(NaN), 0, 'clampCritRate(NaN) returns 0');
        assert.strictEqual(C4RulesNative.clampPatkSpd(NaN), 1, 'clampPatkSpd(NaN) returns 1');
        assert.strictEqual(C4RulesNative.clampCastSpd(NaN), 1, 'clampCastSpd(NaN) returns 1');
        assert.strictEqual(C4RulesNative.clampRunSpd(NaN), 0, 'clampRunSpd(NaN) returns 0');
        assert.strictEqual(C4RulesNative.calcResurrectRestorePct(70, Infinity), C4RulesNative.calcResurrectRestorePct(70, 99),
            'calcResurrectRestorePct(70, Infinity) saturates to WIT=99');
        assert.strictEqual(C4RulesNative.raidCurseApplies(Infinity, 40), true, 'raidCurseApplies(Infinity, 40) is true');
        assert.strictEqual(C4RulesNative.deathExpLossBps(Infinity, false), 400, 'deathExpLossBps(Infinity) uses high-level bracket');
        assert.strictEqual(C4RulesNative.weightPenaltyGrade(1e25, 2e25), 1, 'large 50% weight ratio returns grade 1, not 4');
        assert.strictEqual(C4RulesNative.weightPenaltyGrade(0.85, 1.0), 3, 'fractional 85% weight ratio returns grade 3');

        const sem = { baseLandRate: 50, trait: 'shock', levelDepend: 2, magicLevel: 40 };
        const atk = { level: 40, mAtk: 100 };
        const rateNull = HitRules.effectLandChance(sem, false, atk, { level: 40, mDef: 100, con: null }, 1);
        const rateOmitted = HitRules.effectLandChance(sem, false, atk, { level: 40, mDef: 100 }, 1);
        assert.strictEqual(rateNull, rateOmitted, 'null target CON must not coerce to CON=0/1');
    }
}

console.log('Skill damage formula checks passed');
