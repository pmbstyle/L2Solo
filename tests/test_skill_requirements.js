// One passive-skill requirement rule (SkillRequirements) for hot EffectStats
// and the cold combat profile: C4 worn armour sets, excluded armour kinds,
// conditional stats, and the HP / night conditions a cold fight judges once
// at its start.
const assert = require('assert');
require('../src/Global');
const DataCache = invoke('GameServer/DataCache');
DataCache.init();
const Requirements = invoke('GameServer/Skills/SkillRequirements');
const ColdCombatProfile = invoke('GameServer/Bot/Population/ColdCombatProfile');
const EffectStats = invoke('GameServer/Effects/EffectStats');
const C4SkillRules = invoke('GameServer/Skills/C4SkillRules');
const GameTime = invoke('GameServer/World/GameTime');

// ---------- the rule itself ----------
assert.strictEqual(Requirements.wornSetKind('Armor.Fabric', '', ''), 'Armor.Fabric', 'a full-body robe is a robe set');
assert.strictEqual(Requirements.wornSetKind('', 'Armor.Leather', 'Armor.Leather'), 'Armor.Leather', 'a leather chest and legs are a set');
assert.strictEqual(Requirements.wornSetKind('', 'Armor.Chain', 'Armor.Leather'), '', 'a mixed chest and legs are no set');
assert.strictEqual(Requirements.wornSetKind('', 'Armor.Chain', ''), '', 'a chest alone is no set');
const gear = (setKind, armorKinds = [], extra = {}) => ({ weaponKind: 'Weapon.Sword', armorKinds, setKind, shield: false, ...extra });
const lightMastery = { armorSetKind: 'Armor.Leather', excludedArmorSetKinds: ['Armor.Chain', 'Armor.Fabric'] };
assert.strictEqual(Requirements.requirementsMet(lightMastery, gear('Armor.Leather', ['Armor.Leather', 'Armor.Leather'])), true);
assert.strictEqual(Requirements.requirementsMet(lightMastery, gear('', ['Armor.Chain', 'Armor.Leather'])), false, 'a chain piece breaks the leather set');
assert.strictEqual(Requirements.requirementsMet({ excludedArmorKinds: ['Armor.Fabric'] }, gear('', ['Armor.Fabric'])), false);
assert.strictEqual(Requirements.requirementsMet({ armorKinds: ['Armor.Leather', 'Armor.Chain'] }, gear('', ['Armor.Chain'])), true);
assert.strictEqual(Requirements.requirementsMet({ weaponKinds: ['Weapon.Bow'] }, gear('')), false);
assert.strictEqual(Requirements.requirementsMet({ shield: true }, gear('', [], { shield: true })), true);
const situation = { hp: 100, maxHp: 100, moving: false, walking: false, seated: false, night: false };
assert.strictEqual(Requirements.conditionMet({ actorHpPercentAtMost: 30 }, situation), false, 'full HP: an HP <= 30% passive is off');
assert.strictEqual(Requirements.conditionMet({ actorHpPercentAtMost: 30 }, { ...situation, hp: 30 }), true);
assert.strictEqual(Requirements.conditionMet({ night: true }, { ...situation, night: true }), true);
assert.strictEqual(Requirements.conditionMet({ moving: true, walking: false }, situation), false);
const armorMastery = C4SkillRules.resolve({ selfId: 142, level: 5 });
// (the skill's own stats block is empty: only the conditional blocks carry stats)
const blocks = (...args) => Requirements.passiveStats(...args).filter((stats) => Object.keys(stats).length);
assert.deepStrictEqual(blocks(armorMastery, gear('Armor.Leather', ['Armor.Leather', 'Armor.Leather']), situation),
    [{ pDefAdd: 14 }, { pEvasionRateAdd: 3 }], 'Armor Mastery in leather: P.Def and evasion blocks');
assert.deepStrictEqual(blocks(armorMastery, gear('Armor.Chain', ['Armor.Chain', 'Armor.Chain']), situation),
    [{ pDefAdd: 14 }], 'Armor Mastery in chain: only the P.Def block');

// ---------- fighters: class, level, worn gear of the level's grade ----------
const RANKS = ['none', 'd', 'c', 'b', 'a', 's'];
const rankFor = (level) => level >= 76 ? 's' : level >= 61 ? 'a' : level >= 52 ? 'b' : level >= 40 ? 'c' : level >= 20 ? 'd' : 'none';
const byPrice = (a, b) => Number(b.template?.price || 0) - Number(a.template?.price || 0);
function itemFor(kind, slot, rank) {
    for (let r = RANKS.indexOf(rank); r >= 0; r--) {
        const all = DataCache.items.filter((i) => i.template?.kind === kind && (slot === null || Number(i.etc?.slot) === slot)
            && (i.etc?.rank || 'none') === RANKS[r]);
        if (all.length) return all.sort(byPrice)[0];
    }
    return null;
}
// gear: { weapon, chest, legs, full, shield }
function fighter(classId, level, worn) {
    const rank = rankFor(level);
    const inventory = {};
    const pieces = [];
    let n = 1;
    const put = (item, slot) => {
        if (!item) return;
        inventory[n++] = { selfId: item.selfId, amount: 1, equipped: true, slot, equippedSlots: [slot] };
        pieces.push({ kind: item.template.kind, slot });
    };
    put(itemFor(worn.weapon, null, rank), 7);
    if (worn.chest) put(itemFor(worn.chest, 10, rank), 10);
    if (worn.legs) put(itemFor(worn.legs, 11, rank), 11);
    if (worn.full) put(itemFor(worn.full, 15, rank), 15);
    if (worn.shield) put(itemFor('Armor.Shield', 8, rank), 8);
    const state = { characterId: 1, name: 'F', level, classId, stats: { classId }, inventory, vitals: {} };
    // Cold combat reads only the learned kit (113e1791); carry the kit a character of this class and level has learned.
    state.stats.coldCombat = ColdCombatProfile.legacySnapshot(state, ColdCombatProfile.skillRecordsFromTree(classId, level));
    return { state, pieces };
}

// The first day and the first night moment from a fixed time, by the game clock.
const TS = 1_791_060_000_000;
let DAY = TS;
while (GameTime.isNight(DAY)) DAY += GameTime.GAME_MINUTE_MS * 30;
let NIGHT = TS;
while (!GameTime.isNight(NIGHT)) NIGHT += GameTime.GAME_MINUTE_MS * 30;

const passiveOnly = (profile) => ({ ...profile, effects: [] });
const coldAdd = (f, stat, at = DAY) => ColdCombatProfile.statAdd(passiveOnly(ColdCombatProfile.profileFor(f.state, at)), stat, at);
const coldMul = (f, stat, at = DAY) => ColdCombatProfile.statMultiplier(passiveOnly(ColdCombatProfile.profileFor(f.state, at)), stat, at);

const sorcererRobe = fighter(12, 60, { weapon: 'Weapon.Blunt', chest: 'Armor.Fabric', legs: 'Armor.Fabric' });
const sorcererFull = fighter(12, 60, { weapon: 'Weapon.Blunt', full: 'Armor.Fabric' });
const sorcererMixed = fighter(12, 60, { weapon: 'Weapon.Blunt', chest: 'Armor.Fabric', legs: 'Armor.Leather' });
const bishopLeather = fighter(16, 60, { weapon: 'Weapon.Blunt', chest: 'Armor.Leather', legs: 'Armor.Leather' });
const warcryerMixed = fighter(52, 60, { weapon: 'Weapon.Blunt', chest: 'Armor.Chain', legs: 'Armor.Leather' });
const elderChain = fighter(30, 52, { weapon: 'Weapon.Blunt', chest: 'Armor.Chain', legs: 'Armor.Chain' });
const gladiatorChain = fighter(2, 60, { weapon: 'Weapon.Dual', chest: 'Armor.Chain', legs: 'Armor.Chain' });
const gladiatorMixed = fighter(2, 60, { weapon: 'Weapon.Dual', chest: 'Armor.Chain', legs: 'Armor.Leather' });
const gladiatorLeather = fighter(2, 60, { weapon: 'Weapon.Dual', chest: 'Armor.Leather', legs: 'Armor.Leather' });
const paladin = fighter(5, 60, { weapon: 'Weapon.Sword', chest: 'Armor.Chain', legs: 'Armor.Chain', shield: true });
const treasureHunter = fighter(8, 60, { weapon: 'Weapon.Knife', chest: 'Armor.Leather', legs: 'Armor.Leather' });
const abyssWalker = fighter(36, 40, { weapon: 'Weapon.Knife', chest: 'Armor.Leather', legs: 'Armor.Leather' });

// ---------- cold: decided cases ----------
// Mystic cast speed passives: 228 Fast Spell Casting x1.1 always, 163 Spellcraft x0.5 out of a robe set,
// 236 Light Armor Mastery x1.91 in a leather set; 118 Magician's Movement attack speed x0.8 out of a robe set.
const near = (actual, expected, message) => assert.ok(Math.abs(actual - expected) < 1e-9, `${message}: ${actual} != ${expected}`);
near(coldMul(sorcererRobe, 'castSpdMul'), 1.1, 'a robe-set sorcerer has no Spellcraft (163) cast speed penalty');
near(coldMul(sorcererRobe, 'pAtkSpdMul'), 1, 'a robe-set sorcerer has no Magician\'s Movement (118) attack speed penalty');
near(coldMul(sorcererRobe, 'regMp'), 1.2, 'a robe-set sorcerer gets Mana Recovery (214)');
near(coldMul(sorcererFull, 'castSpdMul'), 1.1, 'a full-body robe counts as a robe set');
near(coldMul(sorcererMixed, 'castSpdMul'), 0.55, 'a robe chest with leather legs is no robe set: the penalty applies');
near(coldMul(sorcererMixed, 'pAtkSpdMul'), 0.8, 'and the attack speed penalty');
near(coldMul(sorcererMixed, 'regMp'), 1, 'and no robe-set Mana Recovery (214)');
near(coldMul(warcryerMixed, 'castSpdMul'), 0.55, 'mixed chain/leather: no set mastery (252/253), the robe penalty applies');
near(coldMul(bishopLeather, 'castSpdMul'), 1.1 * 0.5 * 1.91, 'a leather-set bishop: Light Armor Mastery (236) and the robe penalty');
assert.strictEqual(coldAdd(gladiatorMixed, 'pEvasionRateAdd'), 0, 'a chain piece turns Light Armor Mastery (227) off');
assert.ok(coldAdd(gladiatorLeather, 'pEvasionRateAdd') > 0, 'a full leather set turns Light Armor Mastery (227) on');
assert.strictEqual(coldAdd(gladiatorMixed, 'pDefAdd'), 14, 'mixed chain/leather: no 227/231 P.Def, only Armor Mastery (142)');
assert.ok(Math.abs(coldAdd(gladiatorChain, 'pDefAdd') - 14 - C4SkillRules.resolve({ selfId: 231, level:
    ColdCombatProfile.profileFor(gladiatorChain.state, DAY).skills.find((s) => s.selfId === 231).level }).stats.pDefAdd) < 1e-9,
'a chain set: Heavy Armor Mastery (231) plus the Armor Mastery (142) conditional P.Def');
// HP <= 30% passives: off at the full-HP cold fight start, on for a hot actor at 20% HP.
function hotFor(f, weaponKind, options = {}) {
    const skills = ColdCombatProfile.profileFor(f.state, DAY).skills.filter((s) => s.passive);
    return hotActor(skills, f.pieces, { weaponKind, ...options });
}
const finalFrenzy = C4SkillRules.resolve(ColdCombatProfile.profileFor(gladiatorChain.state, DAY).skills.find((s) => s.selfId === 290));
assert.ok(Math.abs(coldAdd(gladiatorChain, 'pAtkAdd') - EffectStats.add(hotFor(gladiatorChain, 'Weapon.Dual'), 'pAtkAdd')) < 1e-9
    && Math.abs(EffectStats.add(hotFor(gladiatorChain, 'Weapon.Dual', { hpRatio: 0.2 }), 'pAtkAdd')
        - coldAdd(gladiatorChain, 'pAtkAdd') - finalFrenzy.stats.pAtkAdd) < 1e-9,
'Final Frenzy (290) is off at the full-HP cold fight start');
const finalFortress = C4SkillRules.resolve(ColdCombatProfile.profileFor(paladin.state, DAY).skills.find((s) => s.selfId === 291));
assert.ok(Math.abs(EffectStats.add(hotFor(paladin, 'Weapon.Sword', { shield: true, hpRatio: 0.2 }), 'pDefAdd')
    - coldAdd(paladin, 'pDefAdd') - finalFortress.stats.pDefAdd) < 1e-9,
'Final Fortress (291) is off at the full-HP cold fight start');
const walkerSkills = ColdCombatProfile.profileFor(abyssWalker.state, DAY).skills;
assert.ok(walkerSkills.some((s) => s.selfId === 294), 'the abyss walker knows Shadow Sense (294)');
assert.strictEqual(coldAdd(abyssWalker, 'pAccuracyCombatAdd', NIGHT) - coldAdd(abyssWalker, 'pAccuracyCombatAdd', DAY), 3,
    'Shadow Sense (294): +3 accuracy by night on the game clock, not by day');

// ---------- hot: 227/231/233 need the full set (C4), not any piece ----------
function hotActor(skills, pieces, { weaponKind = '', shield = false, hpRatio = 1, night = false } = {}) {
    const armors = pieces.filter((p) => p.kind.startsWith('Armor.'))
        .map((p) => ({ fetchKind: () => p.kind, fetchSlot: () => p.slot }));
    return {
        effects: {},
        skillset: { fetchSkills: () => skills.map((s) => ({ fetchPassive: () => true, fetchSelfId: () => s.selfId,
            fetchLevel: () => s.level, fetchName: () => '' })) },
        fetchPassiveSkills: () => [],
        backpack: {
            fetchEquippedArmors: () => armors,
            fetchTotalWeaponKind: () => weaponKind,
            fetchTotalShieldPDef: () => shield ? 100 : 0
        },
        fetchHp: () => 1000 * hpRatio,
        fetchMaxHp: () => 1000,
        isNight: () => night,
        state: { inMotion: () => false, fetchWalkin: () => false, fetchSeated: () => false }
    };
}
const lightArmorMastery = [{ selfId: 227, level: 50 }];
const leatherSet = [{ kind: 'Armor.Leather', slot: 10 }, { kind: 'Armor.Leather', slot: 11 }];
assert.ok(EffectStats.add(hotActor(lightArmorMastery, leatherSet), 'pDefAdd') > 0, 'hot 227 with a leather set');
assert.strictEqual(EffectStats.add(hotActor(lightArmorMastery, [{ kind: 'Armor.Leather', slot: 10 }]), 'pDefAdd'), 0,
    'hot 227 needs the full set: a leather chest alone is not enough');
assert.strictEqual(EffectStats.add(hotActor(lightArmorMastery, [{ kind: 'Armor.Leather', slot: 10 }, { kind: 'Armor.Chain', slot: 11 }]), 'pDefAdd'), 0,
    'hot 227 is off with a chain piece');
assert.strictEqual(EffectStats.add(hotActor([{ selfId: 231, level: 50 }], [{ kind: 'Armor.Chain', slot: 15 }]), 'pDefAdd'), 79.3,
    'hot 231 with a full-body chain armour');
assert.strictEqual(EffectStats.add(hotActor([{ selfId: 233, level: 47 }], [{ kind: 'Armor.Leather', slot: 11 }]), 'pDefAdd'), 0,
    'hot 233 needs the full set');

// ---------- parity: cold and hot give the same passive stats for the same gear ----------
const STATS = ['castSpdMul', 'pAtkSpdMul', 'regMp', 'pDefAdd', 'pAtkAdd', 'pEvasionRateAdd', 'pAccuracyCombatAdd', 'maxMpAdd', 'mAtkAdd', 'rShldMul'];
const MULTIPLIERS = new Set(['castSpdMul', 'pAtkSpdMul', 'regMp', 'rShldMul']);
for (const [name, f, weaponKind, shield] of [
    ['sorcerer robe set', sorcererRobe, 'Weapon.Blunt'], ['sorcerer full robe', sorcererFull, 'Weapon.Blunt'],
    ['sorcerer mixed', sorcererMixed, 'Weapon.Blunt'], ['bishop leather', bishopLeather, 'Weapon.Blunt'],
    ['elder chain', elderChain, 'Weapon.Blunt'], ['warcryer mixed', warcryerMixed, 'Weapon.Blunt'],
    ['gladiator chain', gladiatorChain, 'Weapon.Dual'], ['gladiator mixed', gladiatorMixed, 'Weapon.Dual'],
    ['paladin chain + shield', paladin, 'Weapon.Sword', true], ['treasure hunter leather', treasureHunter, 'Weapon.Knife'],
    ['abyss walker leather', abyssWalker, 'Weapon.Knife']
]) {
    for (const [at, night] of [[DAY, false], [NIGHT, true]]) {
        const profile = passiveOnly(ColdCombatProfile.profileFor(f.state, at));
        const actor = hotActor(profile.skills.filter((s) => s.passive), f.pieces, { weaponKind, shield, night });
        for (const stat of STATS) {
            const cold = MULTIPLIERS.has(stat) ? ColdCombatProfile.statMultiplier(profile, stat, at) : ColdCombatProfile.statAdd(profile, stat, at);
            const hot = MULTIPLIERS.has(stat) ? EffectStats.multiplier(actor, stat) : EffectStats.add(actor, stat);
            assert.ok(Math.abs(cold - hot) < 1e-9, `${name} ${night ? 'night' : 'day'} ${stat}: cold ${cold} = hot ${hot}`);
        }
    }
}

// ---------- unified Rust l2-stat-core cache invalidation, mutation, posture & lazy-getter checks ----------
{
    const EffectStore = invoke('GameServer/Effects/EffectStore');
    const StatNative = require('../src/GameServer/Bot/Population/ColdCombatProfileNative');
    const SkillModel = invoke('GameServer/Model/Skill');

    // 1. Hot EffectStats: in-place effect.stats value & key mutations, expiry, and posture overrides.
    let hp = 1000;
    let maxHp = 1000;
    let moving = false;
    let walking = false;
    let seated = false;
    let night = false;
    let weapon = 'Weapon.Sword';
    let shieldOn = true;
    const armors = [{ fetchKind: () => 'Armor.Chain', fetchSlot: () => 10 }, { fetchKind: () => 'Armor.Chain', fetchSlot: () => 11 }];
    const dynamicSkills = [
        new SkillModel({ selfId: 231, level: 50, name: 'Heavy Armor Mastery', passive: true }),
        new SkillModel({ selfId: 290, level: 14, name: 'Final Frenzy', passive: true })
    ];
    const liveActor = {
        effects: {},
        skillset: { fetchSkills: () => dynamicSkills },
        fetchPassiveSkills: () => [],
        backpack: {
            fetchEquippedArmors: () => armors,
            fetchTotalWeaponKind: () => weapon,
            fetchEquippedWeapon: () => ({ fetchSlot: () => 7 }),
            fetchTotalShieldPDef: () => (shieldOn ? 200 : 0)
        },
        fetchHp: () => hp,
        fetchMaxHp: () => maxHp,
        fetchStr: () => 40,
        isNight: () => night,
        state: { inMotion: () => moving, fetchWalkin: () => walking, fetchSeated: () => seated }
    };
    const applied = EffectStore.apply(liveActor, {
        key: 'mut_buff', id: 9901, type: 'buff',
        stats: { pAtkAdd: 10, pAtkMul: 1.1, STR: 2 },
        durationMs: 60000
    });
    const basePDef = EffectStats.add(liveActor, 'pDefAdd');
    assert.ok(basePDef > 0, 'positive control: Heavy Armor Mastery applies with chain set');
    assert.strictEqual(EffectStats.add(liveActor, 'pAtkAdd'), 10);
    assert.strictEqual(EffectStats.multiplier(liveActor, 'pAtkMul'), 1.1);
    assert.strictEqual(EffectStats.baseStat(liveActor, 'STR'), 42);
    assert.strictEqual(EffectStats.add(liveActor, 'untouchedStat', 7), 7, 'untouched stat returns fallback');

    // In-place mutation of effect.stats value & new key addition must invalidate cached snapshot.
    applied.stats.pAtkAdd = 27;
    applied.stats.mAtkAdd = 33;
    assert.strictEqual(EffectStats.add(liveActor, 'pAtkAdd'), 27, 'in-place value mutation invalidates EffectStats cache');
    assert.strictEqual(EffectStats.add(liveActor, 'mAtkAdd'), 33, 'in-place key addition invalidates EffectStats cache');

    // Dropping HP across actorHpPercentAtMost (Final Frenzy <= 30%) activates bonus; maxHp=0 disables it.
    hp = 300;
    assert.ok(EffectStats.add(liveActor, 'pAtkAdd') > 27, 'Final Frenzy activates at 30% HP');
    hp = 301;
    assert.strictEqual(EffectStats.add(liveActor, 'pAtkAdd'), 27, 'Final Frenzy turns off above 30% HP');
    hp = 0;
    maxHp = 0;
    assert.strictEqual(EffectStats.add(liveActor, 'pAtkAdd'), 27, 'maxHp=0 fails actorHpPercentAtMost guard');
    hp = 1000;
    maxHp = 1000;

    // Switching armor in place invalidates gear-dependent passive cache.
    armors[1] = { fetchKind: () => 'Armor.Leather', fetchSlot: () => 11 };
    assert.strictEqual(EffectStats.add(liveActor, 'pDefAdd'), 0, 'mixed armor turns off Heavy Armor Mastery');
    armors[1] = { fetchKind: () => 'Armor.Chain', fetchSlot: () => 11 };
    assert.strictEqual(EffectStats.add(liveActor, 'pDefAdd'), basePDef, 'restoring chain set re-enables Heavy Armor Mastery');

    // Expired effect is pruned and stops applying immediately.
    applied.expiresAt = Date.now() - 1;
    assert.strictEqual(EffectStats.add(liveActor, 'pAtkAdd'), 0, 'expired effect stops applying');
    assert.strictEqual(liveActor.effects.mut_buff, undefined, 'expired effect is pruned from actor.effects');

    // 2. EffectStore.list monkey-patch must be respected (never bypassed by cache).
    const origList = EffectStore.list;
    try {
        EffectStore.list = () => [{ key: 'patched', stats: { pAtkAdd: 123 } }];
        assert.strictEqual(EffectStats.add(liveActor, 'pAtkAdd'), 123, 'monkey-patched EffectStore.list is honored');
    } finally {
        EffectStore.list = origList;
    }
    assert.strictEqual(EffectStats.add(liveActor, 'pAtkAdd'), 0, 'restored EffectStore.list returns to normal');

    // 3. Lazy-getter guarantee: unconditional passives must NOT invoke fetchMaxHp() or backpack getters.
    let hpReads = 0;
    let backpackReads = 0;
    const uncondActor = {
        effects: {},
        skillset: { fetchSkills: () => [] },
        fetchPassiveSkills: () => [new SkillModel({ selfId: 211, level: 10, name: 'Boost HP', passive: true })],
        get backpack() { backpackReads += 1; return null; },
        fetchHp: () => { hpReads += 1; return 500; },
        fetchMaxHp: () => { hpReads += 1; return 500; }
    };
    assert.strictEqual(EffectStats.add(uncondActor, 'maxHpAdd'), 480, 'unconditional Boost HP passive applies');
    assert.strictEqual(EffectStats.multiplier(uncondActor, 'maxHpMul'), 1);
    assert.strictEqual(hpReads, 0, 'unconditional passive must not invoke fetchHp/fetchMaxHp');
    assert.strictEqual(backpackReads, 0, 'unconditional passive must not read backpack');

    // 4. Custom inline fetchSemantic() mock with situational stats & moving/walking/seated posture.
    const customActor = {
        effects: {
            sit_eff: {
                key: 'sit_eff',
                stats: { pAtkAdd: 5 },
                situationalStats: [
                    { position: 'behind', requires: { weaponKinds: ['Weapon.Knife'] }, stats: { pCritRateMul: 1.6 } },
                    { position: 'front', requires: { weaponKinds: ['Weapon.Knife'] }, stats: { pCritRateMul: 0.7 } }
                ]
            }
        },
        skillset: {
            fetchSkills: () => [{
                fetchPassive: () => true,
                fetchSelfId: () => 999991,
                fetchLevel: () => 1,
                fetchName: () => 'CustomMockPassive',
                fetchSemantic: () => ({
                    condition: { moving: false, seated: true },
                    stats: { regMp: 1.5 }
                })
            }]
        },
        fetchPassiveSkills: () => [],
        backpack: {
            fetchEquippedArmors: () => [],
            fetchTotalWeaponKind: () => weapon,
            fetchEquippedWeapon: () => ({ fetchSlot: () => 7 }),
            fetchTotalShieldPDef: () => 0
        },
        state: { inMotion: () => false, fetchWalkin: () => false, fetchSeated: () => false }
    };
    assert.strictEqual(EffectStats.multiplier(customActor, 'regMp'), 1, 'custom seated passive off while standing');
    assert.strictEqual(EffectStats.multiplier(customActor, 'regMp', 1, { seated: true }), 1.5, 'custom seated passive on with seated posture');
    weapon = 'Weapon.Knife';
    assert.strictEqual(EffectStats.situationalMultiplier(customActor, 'pCritRateMul', { behind: true }), 1.6);
    assert.strictEqual(EffectStats.situationalMultiplier(customActor, 'pCritRateMul', { front: true }), 0.7);
    assert.strictEqual(EffectStats.situationalMultiplier(customActor, 'pCritRateMul', {}), 1);
    weapon = 'Weapon.Sword';
    assert.strictEqual(EffectStats.situationalMultiplier(customActor, 'pCritRateMul', { behind: true }), 1, 'weapon switch clears dagger situational bonus');

    // 5. Cold statSnapshot: in-place effect.stats mutation, expiry boundary, and catalog reset.
    const coldProf = ColdCombatProfile.profileFor(paladin.state, DAY, { store: false });
    const mutCold = {
        ...coldProf,
        effects: [{ key: 'cold_mut', id: 8801, type: 'buff', stats: { pAtkAdd: 14 }, expiresAt: DAY + 5000 }]
    };
    const baseColdAdd = ColdCombatProfile.statAdd(coldProf, 'pAtkAdd', DAY);
    assert.strictEqual(ColdCombatProfile.statAdd(mutCold, 'pAtkAdd', DAY), baseColdAdd + 14);
    mutCold.effects[0].stats.pAtkAdd = 41;
    assert.strictEqual(ColdCombatProfile.statAdd(mutCold, 'pAtkAdd', DAY), baseColdAdd + 41, 'in-place cold effect mutation invalidates snapshot');
    assert.strictEqual(ColdCombatProfile.statAdd(mutCold, 'pAtkAdd', DAY + 5000), baseColdAdd, 'expired cold effect excluded at boundary');

    // 6. Catalog reset invalidates epochs cleanly and preserves exact results.
    StatNative.resetCatalogState();
    assert.strictEqual(EffectStats.add(uncondActor, 'maxHpAdd'), 480, 'catalog reset preserves hot EffectStats parity');
    assert.strictEqual(ColdCombatProfile.statAdd(mutCold, 'pAtkAdd', DAY), baseColdAdd + 41, 'catalog reset preserves cold statSnapshot parity');

    // 7. Monkey-patching C4SkillRules.resolve / resolveCached invalidates both hot and cold caches.
    //    Use a stable hoisted skill array so the unpatched call genuinely hits actorCache first.
    const patchedHotSkills = [{
        fetchPassive: () => true,
        fetchSelfId: () => 211,
        fetchLevel: () => 1,
        fetchName: () => 'Boost HP'
    }];
    const patchedHotActor = {
        effects: {},
        skillset: {
            fetchSkills: () => patchedHotSkills
        }
    };
    const patchedColdProf = {
        equipment: {},
        skills: [{ selfId: 211, level: 1, passive: true }],
        effects: []
    };
    assert.strictEqual(EffectStats.add(patchedHotActor, 'maxHpAdd'), 60, 'baseline hot passive cached');
    assert.strictEqual(EffectStats.add(patchedHotActor, 'maxHpAdd'), 60, 'positive control: second call hits hot cache');
    assert.strictEqual(ColdCombatProfile.statAdd(patchedColdProf, 'maxHpAdd', DAY), 60, 'baseline cold passive cached');
    const origResolve = C4SkillRules.resolve;
    const origResolveCached = C4SkillRules.resolveCached;
    try {
        C4SkillRules.resolve = () => ({ stats: { maxHpAdd: 9999 } });
        C4SkillRules.resolveCached = () => ({ stats: { maxHpAdd: 9999 } });
        assert.strictEqual(EffectStats.add(patchedHotActor, 'maxHpAdd'), 9999, 'hot cache invalidates on C4SkillRules patch');
        assert.strictEqual(ColdCombatProfile.statAdd(patchedColdProf, 'maxHpAdd', DAY), 9999, 'cold cache invalidates on C4SkillRules patch');
        // Patching resolveCached alone also invalidates cached entries.
        C4SkillRules.resolveCached = () => ({ stats: { maxHpAdd: 8888 } });
        assert.strictEqual(EffectStats.add(patchedHotActor, 'maxHpAdd'), 8888, 'hot cache invalidates on resolveCached-only patch');
        assert.strictEqual(ColdCombatProfile.statAdd(patchedColdProf, 'maxHpAdd', DAY), 8888, 'cold cache invalidates on resolveCached-only patch');
    } finally {
        C4SkillRules.resolve = origResolve;
        C4SkillRules.resolveCached = origResolveCached;
    }
    assert.strictEqual(EffectStats.add(patchedHotActor, 'maxHpAdd'), 60, 'hot cache restores after C4SkillRules unpatch');

    // 8. Cold effects cache handles NaN timestamps and null -> '0' expiresAt mutation.
    const nanColdProf = {
        equipment: {},
        skills: [],
        effects: [{ key: 'b1', type: 'buff', stats: { pAtkAdd: 50 }, expiresAt: 1000 }]
    };
    assert.strictEqual(ColdCombatProfile.statAdd(nanColdProf, 'pAtkAdd', 500), 50);
    assert.strictEqual(ColdCombatProfile.statAdd(nanColdProf, 'pAtkAdd', Number.NaN), 0, 'NaN timestamp does not hit cached timed effect');
    nanColdProf.effects[0].expiresAt = null;
    assert.strictEqual(ColdCombatProfile.statAdd(nanColdProf, 'pAtkAdd', 500), 50, 'null expiresAt is active');
    nanColdProf.effects[0].expiresAt = '0';
    assert.strictEqual(ColdCombatProfile.statAdd(nanColdProf, 'pAtkAdd', 500), 0, 'truthy-zero expiresAt invalidates permanent cache');

    // 9. SkillModel cache invalidates on semantic replacement and model.passive flip.
    const skModel = new SkillModel({ selfId: 211, level: 1, name: 'Boost HP', passive: true });
    const modelActor = { effects: {}, skillset: { fetchSkills: () => [skModel] } };
    assert.strictEqual(EffectStats.add(modelActor, 'maxHpAdd'), 60);
    const origSem = skModel.semantic;
    skModel.semantic = { stats: { maxHpAdd: 777 } };
    assert.strictEqual(EffectStats.add(modelActor, 'maxHpAdd'), 777, 'SkillModel semantic replacement invalidates cache');
    skModel.semantic = origSem;
    assert.strictEqual(EffectStats.add(modelActor, 'maxHpAdd'), 60);
    skModel.model.passive = false;
    assert.strictEqual(EffectStats.add(modelActor, 'maxHpAdd'), 0, 'SkillModel model.passive flip invalidates cache');

    // 10. Lazy gear/situation short-circuiting & situationalMultiplier isolation.
    let customBpReads = 0;
    const customNoReqActor = {
        effects: {},
        get backpack() {
            customBpReads++;
            return null;
        },
        skillset: {
            fetchSkills: () => [{
                fetchPassive: () => true,
                fetchSelfId: () => 999902,
                fetchLevel: () => 1,
                fetchName: () => 'Inline Flat',
                fetchSemantic: () => ({ stats: { pAtkAdd: 10 } })
            }]
        }
    };
    assert.strictEqual(EffectStats.add(customNoReqActor, 'pAtkAdd'), 10);
    assert.strictEqual(customBpReads, 0, 'unconditional custom passive must not read actor.backpack');

    let reentrantMaxHpCalls = 0;
    const shortCircuitNpc = {
        effects: {},
        backpack: {
            fetchEquippedArmors: () => [],
            fetchTotalWeaponKind: () => 'Weapon.Sword',
            fetchEquippedWeapon: () => ({ fetchSlot: () => 7 }),
            fetchTotalShieldPDef: () => 0
        },
        fetchHp: () => 50,
        fetchMaxHp() {
            reentrantMaxHpCalls++;
            return 100 + EffectStats.add(this, 'maxHpAdd');
        },
        skillset: {
            fetchSkills: () => [{
                fetchPassive: () => true,
                fetchSelfId: () => 999903,
                fetchLevel: () => 1,
                fetchName: () => 'Shielded Low HP',
                fetchSemantic: () => ({
                    requires: { shield: true },
                    conditionalStats: [{ condition: { actorHpPercentAtMost: 30 }, stats: { pAtkAdd: 99 } }]
                })
            }]
        }
    };
    assert.strictEqual(EffectStats.add(shortCircuitNpc, 'pAtkAdd'), 0);
    assert.strictEqual(reentrantMaxHpCalls, 0, 'failing top_guard short-circuits without invoking fetchMaxHp');

    let sitHpReads = 0;
    let sitSkillReads = 0;
    const sitIsolatedActor = {
        effects: {
            sit_only: {
                key: 'sit_only',
                sequence: 1,
                stats: { pAtkAdd: 5 },
                situationalStats: [{ position: 'behind', stats: { pCritDamageMul: 1.25 } }]
            }
        },
        get skillset() {
            sitSkillReads++;
            return { fetchSkills: () => [] };
        },
        fetchHp: () => { sitHpReads++; return 100; },
        fetchMaxHp: () => { sitHpReads++; return 100; }
    };
    assert.strictEqual(EffectStats.situationalMultiplier(sitIsolatedActor, 'pCritDamageMul', { behind: true }), 1.25);
    assert.strictEqual(EffectStats.situationalMultiplier(sitIsolatedActor, 'pCritDamageMul', { front: true }), 1);
    assert.strictEqual(sitHpReads, 0, 'situationalMultiplier must not inspect HP');
    assert.strictEqual(sitSkillReads, 0, 'situationalMultiplier must not inspect skillset');

    // 11. Duplicate armor slot: first slot-15 item with undefined kind preserves find() first-match semantics.
    const dupSlotActor = {
        effects: {},
        backpack: {
            fetchEquippedArmors: () => [
                { fetchSlot: () => 15, fetchKind: () => undefined },
                { fetchSlot: () => 15, fetchKind: () => 'Armor.Heavy' }
            ],
            fetchTotalWeaponKind: () => 'Weapon.Sword',
            fetchEquippedWeapon: () => ({ fetchSlot: () => 7 }),
            fetchTotalShieldPDef: () => 0
        },
        skillset: {
            fetchSkills: () => [{
                fetchPassive: () => true,
                fetchSelfId: () => 999904,
                fetchLevel: () => 1,
                fetchName: () => 'Heavy Set Only',
                fetchSemantic: () => ({ requires: { armorSetKind: 'Armor.Heavy' }, stats: { pDefAdd: 79.3 } })
            }]
        }
    };
    assert.strictEqual(EffectStats.add(dupSlotActor, 'pDefAdd'), 0, 'first slot-15 undefined kind does not fall through to second slot-15 item');

    // 12. Held NativeStatSnapshot survives resetCatalogState() + reversed dynamic stat re-interning.
    const heldDynProf = {
        equipment: {},
        skills: [],
        effects: [{ key: 'dyn_hold', type: 'buff', stats: { dynRegTestA: 1.5, dynAbsorbTestB: 8 }, expiresAt: null }]
    };
    const heldSources = ColdCombatProfile.fightSources(heldDynProf, DAY).sources;
    assert.strictEqual(ColdCombatProfile.statAdd(heldDynProf, 'dynRegTestA', DAY, heldSources), 1.5);
    assert.strictEqual(ColdCombatProfile.statAdd(heldDynProf, 'dynAbsorbTestB', DAY, heldSources), 8);
    StatNative.resetCatalogState();
    assert.strictEqual(ColdCombatProfile.statAdd(heldDynProf, 'dynAbsorbTestB', DAY, heldSources), 8, 'held dynamic stat survives reset before re-intern');
    // Re-intern the same two dynamic stat names in REVERSED order on another actor/profile.
    const reversedProf = {
        equipment: {},
        skills: [],
        effects: [{ key: 'dyn_rev', type: 'buff', stats: { dynAbsorbTestB: 1, dynRegTestA: 2 }, expiresAt: null }]
    };
    assert.strictEqual(ColdCombatProfile.statAdd(reversedProf, 'dynAbsorbTestB', DAY), 1);
    assert.strictEqual(ColdCombatProfile.statAdd(reversedProf, 'dynRegTestA', DAY), 2);
    assert.strictEqual(ColdCombatProfile.statAdd(heldDynProf, 'dynRegTestA', DAY, heldSources), 1.5, 'held snapshot does not swap dynRegTestA after reversed re-intern');
    assert.strictEqual(ColdCombatProfile.statAdd(heldDynProf, 'dynAbsorbTestB', DAY, heldSources), 8, 'held snapshot does not swap dynAbsorbTestB after reversed re-intern');
}

console.log('test_skill_requirements passed');
