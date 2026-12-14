// Pins today's cold fight outcomes so the solo and party bot turns can share
// one implementation without changing any result: fixed-seed solo fights,
// fixed-seed party fights, a party of one against the solo fight, cold action
// delays. Clan raid casting is covered by test_clan_raid_mage_offense.js.
const assert = require('assert');
const fs = require('fs');
const path = require('path');
const Module = require('module');
require('../src/Global');
// U26: the cold start gate rolls once (TendencyRoll); a middle roll keeps this pin about the fight.
require('../src/GameServer/Bot/AI/TendencyRoll').roll = () => 0.49;
const DataCache = invoke('GameServer/DataCache');
DataCache.init();
const Resolver = invoke('GameServer/Bot/Population/BackgroundResolver');
const ColdCombatProfile = invoke('GameServer/Bot/Population/ColdCombatProfile');
const ShotStock = invoke('GameServer/Inventory/ShotStock');
const PveEncounter = require('../src/GameServer/Bot/Population/ColdPveEncounter');

// resolveFight is module-private: compile a second copy that exports it.
function loadWith(file, extra) {
    const full = path.join(__dirname, '../src', file);
    const copy = new Module(full, module);
    copy.filename = full;
    copy.paths = Module._nodeModulePaths(path.dirname(full));
    copy._compile(fs.readFileSync(full, 'utf8') + extra, full);
    return copy.exports;
}
const resolveFight = loadWith('GameServer/Bot/Population/BackgroundResolver.js',
    '\nmodule.exports.__resolveFight = resolveFight;').__resolveFight;


const TS = 1_791_060_000_000;
function seeded(seed) {
    return () => {
        seed |= 0; seed = seed + 0x6D2B79F5 | 0;
        let t = Math.imul(seed ^ seed >>> 15, 1 | seed);
        t = t + Math.imul(t ^ t >>> 7, 61 | t) ^ t;
        return ((t ^ t >>> 14) >>> 0) / 4294967296;
    };
}
// Math.random is seeded too, so a draw outside the fight rng would still be reproducible.
function withSeed(seed, fn) {
    const realRandom = Math.random;
    Math.random = seeded(seed + 1000);
    try { return fn(seeded(seed)); } finally { Math.random = realRandom; }
}

// Synthetic fighters: class, level and the most expensive worn gear of the level's grade.
const RANKS = ['none', 'd', 'c', 'b', 'a', 's'];
const rankFor = (level) => level >= 76 ? 's' : level >= 61 ? 'a' : level >= 52 ? 'b' : level >= 40 ? 'c' : level >= 20 ? 'd' : 'none';
const byPrice = (a, b) => Number(b.template?.price || 0) - Number(a.template?.price || 0);
function armorFor(kind, slot, rank) {
    for (let r = RANKS.indexOf(rank); r >= 0; r--) {
        const all = DataCache.items.filter((i) => i.template?.kind === kind && Number(i.etc?.slot) === slot && (i.etc?.rank || 'none') === RANKS[r]);
        if (all.length) return all.sort(byPrice)[0];
    }
    return null;
}
function weaponFor(kind, rank) {
    return DataCache.items.filter((i) => i.template?.kind === kind && (i.etc?.rank || 'none') === rank).sort(byPrice)[0] || null;
}
function fighter(id, classId, level, gear, extra = {}) {
    const rank = rankFor(level);
    const inventory = {};
    let n = 1;
    const put = (item, slot) => { if (item) inventory[n++] = { selfId: item.selfId, amount: 1, equipped: true, slot, equippedSlots: [slot] }; };
    put(weaponFor(gear.weapon, rank), 7);
    if (gear.chest) put(armorFor(gear.chest, 10, rank), 10);
    if (gear.legs) put(armorFor(gear.legs, 11, rank), 11);
    if (gear.full) put(armorFor(gear.full, 15, rank), 15);
    if (gear.shield) put(armorFor('Armor.Shield', 8, rank), 8);
    if (extra.potions) inventory[n++] = { selfId: 1061, amount: extra.potions };
    const state = { characterId: id, name: `Fighter${id}`, level, classId,
        stats: { classId, ...(extra.role ? { role: extra.role } : {}) }, inventory, vitals: {} };
    // The shot hot auto shots would load, keyed by its item id as in a real inventory summary.
    if (extra.shots) {
        const selfId = ShotStock.planForState(state).selfId;
        inventory[selfId] = { selfId, amount: extra.shots };
        state.spotId = { 2: '11_25', 12: '11_-13', 5: '12_10' }[classId];
        assert(state.spotId, 'every shot fixture needs its verified native economic spot');
    }
    state.stats.coldCombat = ColdCombatProfile.legacySnapshot(state, ColdCombatProfile.skillRecordsFromTree(classId, level), TS);
    const profile = ColdCombatProfile.profileFor(state, TS);
    const hp = extra.hpRatio ? Math.round(profile.maxHp * extra.hpRatio) : profile.maxHp;
    return { ...state, vitals: { hp, mp: profile.maxMp } };
}
function assertNativeHeldPolicy(state) {
    if (!state.spotId) return;
    assert.strictEqual(invoke('GameServer/ProgressionRates').profile().multiplier, 1);
    const hunt = invoke('GameServer/Bot/AI/BotHuntEfficiency').huntIncome(state, TS);
    assert.strictEqual(hunt.spotId, state.spotId, 'the actual native economic hunt supports this shot actor');
    const plan = ShotStock.combatPlanForState(state);
    assert(ShotStock.usePolicy(state, { timestamp: TS, plan }).usePerHour > 0,
        'native owned-shot permission precedes the physical golden');
}
function spotFor(npcId) {
    const npc = DataCache.npcs.find((n) => n.selfId === npcId);
    assert(npc && invoke('GameServer/Bot/AI/BotHuntingTargetPolicy').canHunt(npc),
        `combat fixture ${npcId} must be an eligible hunting target`);
    const level = npc.template.level;
    return { id: 'parity', name: 'parity', avgLevel: level, minLevel: level, maxLevel: level, density: 12,
        npcEntries: [{ selfId: npcId, count: 1 }], npcSelfIds: [npcId],
        rewards: { exp: 1, sp: 1, adenaMin: 0, adenaMax: 0 }, center: { x: 0, y: 0, z: 0 } };
}

const robe = { weapon: 'Weapon.Blunt', chest: 'Armor.Fabric', legs: 'Armor.Fabric' };
const robeFull = { weapon: 'Weapon.Blunt', full: 'Armor.Fabric' };
const chain = (weapon) => ({ weapon, chest: 'Armor.Chain', legs: 'Armor.Chain' });
const leather = (weapon) => ({ weapon, chest: 'Armor.Leather', legs: 'Armor.Leather' });

const sorcerer = fighter(1001, 12, 60, robeFull, { potions: 5 });
const gladiator = fighter(1002, 2, 60, chain('Weapon.Dual'), { potions: 5 });
const bishop = fighter(1003, 16, 60, robe);
const warlock = fighter(1004, 14, 60, robe, { potions: 5 });
const necromancer = fighter(1005, 13, 60, robe);
const swordsinger = fighter(1006, 21, 60, chain('Weapon.Sword'));
const tyrant = fighter(1007, 48, 60, leather('Weapon.DualFist'), { potions: 5 });
const paladin = fighter(1008, 5, 60, { ...chain('Weapon.Sword'), shield: true }, { role: 'tank', potions: 5 });
const sorcerer40 = fighter(1009, 12, 40, robe);
const bladedancer = fighter(1010, 34, 60, chain('Weapon.Dual'));
const injuredBishop = fighter(1011, 16, 60, robe, { hpRatio: 0.5 });
const injuredTyrant = fighter(1012, 48, 60, leather('Weapon.DualFist'), { potions: 20, hpRatio: 0.25 });
// The same fighters holding the shot their weapon takes (S1).
// Shot fighters stand at levels where their own hunt pays for shots on the Mobius table
// (T43: B-grade Sorcerer 59 and A-grade Paladin 72; at 60 their shots do not pay).
// T100: a Bishop's spot (spot table) no longer pays its spiritshots at any level.
// T106 (class vitals, per-mob hunt tables): the Gladiator pays at 50 on 17_-2 (not at 52-69),
// the Sorcerer at 60 on 11_-13, the Paladin at 50 on 15_-3 (no B-grade or higher level pays).
const gladiatorShots = fighter(1013, 2, 50, chain('Weapon.Dual'), { potions: 5, shots: 5000 });
const sorcererShots = fighter(1014, 12, 60, robeFull, { potions: 5, shots: 5000 });
const paladinShots = fighter(1017, 5, 50, { ...chain('Weapon.Sword'), shield: true }, { role: 'tank', potions: 5, shots: 5000 });

// ---------- solo fights ----------
function soloOutcome(state, npcId, seed, fightLimitMs = 60000, maxActions = 400) {
    const spot = spotFor(npcId);
    // An already engaged bot must finish even if it would now decline a new
    // voluntary fight. Pin the combat engine through its native saved encounter.
    const mob = ColdCombatProfile.npcForSpot(spot, () => 0.5, { preferredNpcId: npcId });
    const encounter = PveEncounter.save(null, PveEncounter.key([state], spot), mob, mob.maxHp, TS,
        { botReadyAt: 0, mobReadyAt: 0 });
    const engaged = { ...state, stats: { ...state.stats, pveEncounter: encounter } };
    const r = withSeed(seed, (rng) => resolveFight({ state: engaged, spot, pressure: {}, targetNpcId: npcId,
        rng, timestamp: TS, fightLimitMs, maxActions }));
    if (r.avoided) return { avoided: r.reason };
    // HP and MP recorded whole, as the fight's other measures: the result keeps the fight's fractions.
    return { won: r.won, died: r.died, hp: Math.round(r.hp), mp: Math.round(r.mp), charges: r.charges,
        actions: r.debug.actions, durationMs: Math.round(r.debug.durationMs), skillUses: r.debug.skillUses,
        shotActions: r.debug.shotActions, heals: r.debug.heals, musicUses: r.debug.musicUses,
        summonUses: r.debug.summonUses, summonActions: r.debug.summonActions, potionsUsed: r.debug.potionsUsed,
        mobHp: r.encounter ? Math.round(r.encounter.hp) : null,
        botReadyAt: r.encounter ? Math.round(r.encounter.botReadyAt) : null };
}
// Grima is a Quest Monster and cannot be a routine hunting target. Use the
// native level-50 Tarlk Basilisk for these physical combat scenarios.
// [name, fighter, npc, seed, fight limit ms, action limit]
// Mobs re-picked when the C4 passive rules (robe sets, Final Fortress off at full HP)
// changed a fight from its scenario. The safety gate now declines a fresh
// sorcerer pull; these records exercise combat after an encounter has begun.
const SOLO = [
    ['sorcerer wins without a futile self-heal', sorcerer, 241, 1],
    ['gladiator charges', gladiator, 573, 2],
    ['bishop', bishop, 583, 3],
    ['warlock servitor, heals, potion', warlock, 239, 4],
    ['necromancer corpse servitor', necromancer, 129, 5],
    ['swordsinger songs', swordsinger, 129, 6],
    ['tyrant', tyrant, 573, 7],
    ['paladin', paladin, 146, 8],
    ['sorcerer 40 survives without a futile self-heal', sorcerer40, 88, 9],
    ['bladedancer dances', bladedancer, 573, 10],
    ['gladiator times out', gladiator, 573, 14, 4000, 400],
    ['paladin runs out of actions', paladin, 122, 15, 60000, 10],
    ['gladiator charges with soulshots', gladiatorShots, 573, 2],
    ['sorcerer with spiritshots', sorcererShots, 241, 1]
];
// Re-pinned after canonical C4 base-stat lookup tables (WIT/DEX/MEN/CON) and 5% shield perfect block.
const SOLO_GOLDEN = {
    'sorcerer wins without a futile self-heal': { won: true, died: false, hp: 1958, mp: 2266, charges: 0, actions: 3, durationMs: 1365, skillUses: 2, shotActions: 0, heals: 0, musicUses: 0, summonUses: 0, summonActions: 0, potionsUsed: 0, mobHp: null, botReadyAt: null },
    'gladiator charges': { won: true, died: false, hp: 3127, mp: 473, charges: 0, actions: 22, durationMs: 13764, skillUses: 12, shotActions: 0, heals: 0, musicUses: 0, summonUses: 0, summonActions: 0, potionsUsed: 0, mobHp: null, botReadyAt: null },
    'bishop': { won: true, died: false, hp: 1756, mp: 2215, charges: 0, actions: 23, durationMs: 23838, skillUses: 8, shotActions: 0, heals: 0, musicUses: 0, summonUses: 0, summonActions: 0, potionsUsed: 0, mobHp: null, botReadyAt: null },
    // T135: the warlock heals its pet once (one more skill use, its MP), so the pet strikes twice more.
    // T140: the mob hits whoever holds its hate, and the owner strikes only under the pet's hate.
    'warlock servitor, heals, potion': { won: true, died: false, hp: 2040, mp: 2204, charges: 0, actions: 22, durationMs: 27146, skillUses: 2, shotActions: 0, heals: 0, musicUses: 0, summonUses: 1, summonActions: 11, potionsUsed: 0, mobHp: null, botReadyAt: null },
    'necromancer corpse servitor': { won: true, died: false, hp: 1890, mp: 2173, charges: 0, actions: 3, durationMs: 1365, skillUses: 2, shotActions: 0, heals: 0, musicUses: 0, summonUses: 1, summonActions: 0, potionsUsed: 0, mobHp: null, botReadyAt: null },
    // T106: a Swordsinger heals itself with MP, so it sits for MP and its skills pay their rest (one cast fewer).
    'swordsinger songs': { won: true, died: false, hp: 2720, mp: 932, charges: 0, actions: 22, durationMs: 14592, skillUses: 2, shotActions: 0, heals: 0, musicUses: 1, summonUses: 0, summonActions: 0, potionsUsed: 0, mobHp: null, botReadyAt: null },
    'tyrant': { won: true, died: false, hp: 3660, mp: 709, charges: 0, actions: 12, durationMs: 6803, skillUses: 7, shotActions: 0, heals: 0, musicUses: 0, summonUses: 0, summonActions: 0, potionsUsed: 0, mobHp: null, botReadyAt: null },
    // T106: a Paladin heals itself with MP, so it sits for MP and its skills pay their rest (one cast fewer).
    'paladin': { won: true, died: false, hp: 2837, mp: 864, charges: 0, actions: 19, durationMs: 17253, skillUses: 5, shotActions: 0, heals: 0, musicUses: 0, summonUses: 0, summonActions: 0, potionsUsed: 0, mobHp: null, botReadyAt: null },
    'sorcerer 40 survives without a futile self-heal': { won: true, died: false, hp: 713, mp: 1109, charges: 0, actions: 11, durationMs: 7015, skillUses: 6, shotActions: 0, heals: 0, musicUses: 0, summonUses: 0, summonActions: 0, potionsUsed: 0, mobHp: null, botReadyAt: null },
    'bladedancer dances': { won: true, died: false, hp: 2329, mp: 605, charges: 0, actions: 26, durationMs: 18331, skillUses: 5, shotActions: 0, heals: 0, musicUses: 3, summonUses: 0, summonActions: 0, potionsUsed: 0, mobHp: null, botReadyAt: null },
    'gladiator times out': { won: false, died: false, hp: 3359, mp: 768, charges: 0, actions: 8, durationMs: 4000, skillUses: 5, shotActions: 0, heals: 0, musicUses: 0, summonUses: 0, summonActions: 0, potionsUsed: 0, mobHp: 1237, botReadyAt: 1723 },
    'paladin runs out of actions': { won: false, died: false, hp: 2891, mp: 976, charges: 0, actions: 10, durationMs: 5371, skillUses: 1, shotActions: 0, heals: 0, musicUses: 0, summonUses: 0, summonActions: 0, potionsUsed: 0, mobHp: 1554, botReadyAt: 1127 },
    'gladiator charges with soulshots': { won: true, died: false, hp: 1927, mp: 229, charges: 0, actions: 23, durationMs: 14434, skillUses: 13, shotActions: 8, heals: 0, musicUses: 0, summonUses: 0, summonActions: 0, potionsUsed: 0, mobHp: null, botReadyAt: null },
    'sorcerer with spiritshots': { won: true, died: false, hp: 1958, mp: 2296, charges: 0, actions: 1, durationMs: 0, skillUses: 1, shotActions: 1, heals: 0, musicUses: 0, summonUses: 0, summonActions: 0, potionsUsed: 0, mobHp: null, botReadyAt: null }
};
// T100: the gate counts the Sorcerer 60's priced pick, which wins this fight
// (the golden below); the Sorcerer 40 is still out of its depth.
const unsafeFreshPull = withSeed(1, rng => resolveFight({ state: sorcerer40, spot: spotFor(241), pressure: {},
    targetNpcId: 241, rng, timestamp: TS, fightLimitMs: 60000, maxActions: 400 }));
assert.deepStrictEqual({ avoided: unsafeFreshPull.avoided, reason: unsafeFreshPull.reason },
    { avoided: true, reason: 'no_safe_solo_target' }, 'a dangerous fresh solo target is still declined');
const safeFreshPull = withSeed(2, rng => resolveFight({ state: gladiator, spot: spotFor(573), pressure: {},
    targetNpcId: 573, rng, timestamp: TS, fightLimitMs: 60000, maxActions: 400 }));
assert(safeFreshPull.won, 'a survivable fresh solo target still enters combat');
const doomed = { ...sorcerer, vitals: { ...sorcerer.vitals, hp: 1 } };
const doomedFight = soloOutcome(doomed, 241, 1);
assert(doomedFight.died && doomedFight.hp === 0, 'an already engaged, critically wounded bot can still die');
const soloObserved = [];
for (const [name, state, npcId, seed, limitMs, maxActions] of SOLO) {
    assertNativeHeldPolicy(state);
    soloObserved.push([name, soloOutcome(state, npcId, seed, limitMs, maxActions)]);
}
for (const [name, actual] of soloObserved) assert.deepStrictEqual(actual, SOLO_GOLDEN[name], `solo: ${name}`);

// The pet tanks by hate, the hot rule read cold (T140, PetTankRule): the mob
// hits whoever holds its hate, and a solo owner strikes only under its pet's
// hate. hate: the encounter's saved numbers.
{
    const fight = (owner, hate, seed = 4, fightLimitMs = 60000) => {
        const spot = spotFor(239);
        const mob = ColdCombatProfile.npcForSpot(spot, () => 0.5, { preferredNpcId: 239 });
        const encounter = PveEncounter.save(null, PveEncounter.key([owner], spot), mob, mob.maxHp, TS, { botReadyAt: 0, mobReadyAt: 0, ...hate });
        const engaged = { ...owner, stats: { ...owner.stats, pveEncounter: encounter } };
        return withSeed(seed, (rng) => resolveFight({ state: engaged, spot, pressure: {}, targetNpcId: 239, rng, timestamp: TS, fightLimitMs, maxActions: 400 }));
    };
    // A pet out, as a saved one: a pet raised in the fight starts with no hate.
    const out = (state, skills) => { const profile = ColdCombatProfile.profileFor(state, TS);
        return { ...state, stats: { ...state.stats, coldCombat: { ...state.stats.coldCombat,
            summon: { active: true, skillId: Number(skills(profile)[0].selfId), hp: 5000, maxHp: 5000, expiresAt: TS + 1e7 } } } }; };
    const petOut = out(warlock, ColdCombatProfile.summonSkills);
    const petHolds = fight(petOut, { petHate: 1e9 });
    assert(petHolds.debug.petTaken > 0, 'the mob strikes the pet that holds it');
    assert.equal(petHolds.debug.damageTaken, 0, 'the owner is untouched while its pet holds the mob');
    assert(petHolds.debug.skillUses > 0, 'the owner strikes while its pet holds the mob');
    assert(!petHolds.summon || petHolds.summon.hp < petHolds.summon.maxHp, 'the pet keeps the HP it lost');

    const ownerHolds = fight(petOut, { ownerHate: 1e9 }, 4, 12000);
    assert.equal(ownerHolds.debug.petTaken, 0, 'the mob stays on the owner that holds it');
    assert(ownerHolds.debug.damageTaken > 0, 'the owner takes the blows');
    assert(ownerHolds.debug.skillUses > 0, 'under a lead the pet cannot retake the owner fights on, not idle');
    const sliced = fight(petOut, { ownerHate: 1e9 }, 4, 3000);
    const close = fight(petOut, { ownerHate: 2, petHate: 1 }, 4, 3000);
    assert(close.debug.skillUses < sliced.debug.skillUses, 'a lead the pet\'s next hit retakes: the owner holds its hit');
    assert(sliced.encounter.ownerHate >= 1e9, 'a slice saves the hate');
    const resumed = fight(petOut, { ownerHate: sliced.encounter.ownerHate, petHate: sliced.encounter.petHate }, 5, 3000);
    assert.equal(resumed.debug.petTaken, 0, 'the saved hate holds across a slice');

    // A pet dead in a slice takes the fight's hate record with it no more: the
    // owner's stays, and the next pet starts under it.
    const lastPet = { ...petOut, vitals: { ...petOut.vitals, mp: 0 }, stats: { ...petOut.stats, coldCombat: { ...petOut.stats.coldCombat,
        summon: { ...petOut.stats.coldCombat.summon, hp: 1 } } } };
    const petLost = fight(lastPet, { ownerHate: 5000, petHate: 1e9 }, 4, 3000);
    assert.equal(petLost.debug.summonDeaths, 1, 'the mob kills the pet in the slice');
    assert(petLost.encounter.ownerHate >= 5000, 'the owner\'s hate outlives its pet across the slice');

    const opened = fight(petOut, {});
    assert(fight(petOut, {}, 4, 3000).debug.skillUses < sliced.debug.skillUses, 'a mob no one hit: the owner waits for the pet\'s first hit');
    assert(opened.debug.petTaken > 0, 'the pet\'s hit takes the mob');
    assert(opened.debug.damageTaken < opened.debug.petTaken, 'the owner stays under the pet\'s hate: the mob stays on the pet');

    // The same path for a necromancer's corpse servitor.
    const necromancerPet = out(necromancer, ColdCombatProfile.corpseSummonSkills);
    assert(fight(necromancerPet, {}, 4, 3000).debug.skillUses < fight(necromancerPet, { ownerHate: 1e9 }, 4, 3000).debug.skillUses,
        'a necromancer waits for its pet too');
}

// A continued fight works on its own copy of the saved mob: the self buff the
// mob casts reaches the save only with its slice (a retried step buffs once).
{
    const NpcSkills = invoke('GameServer/Npc/NpcSkills');
    const buffer = DataCache.npcs.find((npc) => (npc.template?.type === 'L2Monster' || npc.template?.type === undefined)
        && NpcSkills.combatSkillsFor({ fetchSelfId: () => npc.selfId }).some((skill) => skill.fetchTargetKind?.() === 'self'
            && skill.fetchSemantic?.()?.effectType === 'buff' && Object.keys(skill.fetchSemantic().stats || {}).length > 0));
    const spot = spotFor(buffer.selfId);
    const mob = ColdCombatProfile.npcForSpot(spot, () => 0.5, { preferredNpcId: buffer.selfId });
    const encounter = PveEncounter.save(null, PveEncounter.key([gladiator], spot), { ...mob, maxHp: 1e7 }, 1e7, TS,
        { botReadyAt: 0, mobReadyAt: 0 });
    const saved = structuredClone(encounter.mob);
    const r = withSeed(3, (rng) => resolveFight({ state: { ...gladiator, stats: { ...gladiator.stats, pveEncounter: encounter } },
        spot, pressure: {}, targetNpcId: buffer.selfId, rng, timestamp: TS, fightLimitMs: 30000, maxActions: 200 }));
    assert(r.encounter?.mobFight?.buffs?.length > 0, 'the mob buffed itself in the slice');
    assert.deepStrictEqual(encounter.mob, saved, 'the saved mob is untouched');
}

// ---------- party fights ----------
function partyOutcome(members, npcId, seed) {
    const r = withSeed(seed, (rng) => Resolver.resolvePartyFight({ members, spot: spotFor(npcId), targetNpcId: npcId, rng, timestamp: TS }));
    if (r.avoided) return { avoided: r.reason };
    return { won: r.won, actions: r.debug.actions, skillUses: r.debug.skillUses, musicUses: r.debug.musicUses,
        summonUses: r.debug.summonUses, summonActions: r.debug.summonActions, potionsUsed: r.debug.potionsUsed,
        mobHp: Math.round(r.debug.remainingHp), help: r.help.length,
        // characterId, hp, mp, actions, skill uses, shot actions, heals, songs, charges
        members: r.members.map((m) => [m.state.characterId, Math.round(m.vitals.hp), Math.round(m.vitals.mp),
            m.actions, m.skillUses, m.shotActions, m.heals, m.musicUses, m.charges]) };
}
const PARTY = [
    ['tank, charges, healer, songs, servitor', [paladin, gladiator, injuredBishop, swordsinger, warlock], 573, 11],
    ['casters and a dancer', [sorcerer, necromancer, bishop, bladedancer], 7538, 12],
    ['injured with potions', [injuredTyrant, gladiator, sorcerer40], 7538, 13],
    ['necromancer corpse servitor', [necromancer, bishop], 129, 16],
    ['tank with shots and healer', [paladinShots, injuredBishop], 573, 11]
];
// R2: without a tank the mob hits the most hated member (NpcHate), no longer a
// member rolled per swing, so the tankless pins carry the top damage dealer's HP loss.
// T106: the shot Paladin is a C-grade 50 now (the only band whose shots pay): with the
// injured Bishop it no longer kills the Tarlk Basilisk inside the 15 s party round (both alive, mob at 715).
// T124: the cold fight rolls the hot rules it lacked (a spell's level-fail roll, drains,
// effects, damage over time): the fights that meet them, or roll after them, were re-pinned.
// Ordinary hunts keep the two most useful songs and price spells for the
// actual pull. These fixtures are training groups, not raid encounters.
const PARTY_GOLDEN = {
    'tank, charges, healer, songs, servitor': { won: true, actions: 24, skillUses: 11, musicUses: 2, summonUses: 1, summonActions: 0, potionsUsed: 0, mobHp: 0, help: 0, members: [[1008, 2943, 976, 6, 2, 0, 1, 0, 0],
            [1002, 3475, 768, 6, 5, 0, 0, 0, 0],
            [1011, 2102, 2313, 2, 2, 0, 0, 0, 0],
            [1006, 2872, 861, 5, 2, 0, 0, 2, 0],
            [1004, 2040, 2264, 1, 0, 0, 0, 0, 0]] },
    'casters and a dancer': { won: true, actions: 10, skillUses: 8, musicUses: 2, summonUses: 1, summonActions: 0, potionsUsed: 0, mobHp: 0, help: 0, members: [[1001, 1806, 2241, 2, 2, 0, 0, 0, 0],
            [1005, 1806, 2188, 2, 2, 0, 0, 0, 0],
            [1003, 2181, 2313, 2, 2, 0, 0, 0, 0],
            [1010, 2735, 861, 2, 2, 0, 0, 2, 0]] },
    'injured with potions': { won: true, actions: 16, skillUses: 12, musicUses: 0, summonUses: 0, summonActions: 0, potionsUsed: 1, mobHp: 0, help: 0, members: [[1012, 2112, 845, 6, 5, 0, 1, 0, 0],
            [1002, 3389, 768, 5, 5, 0, 0, 0, 0],
            [1009, 1001, 1235, 2, 2, 0, 2, 0, 0]] },
    'necromancer corpse servitor': { won: true, actions: 5, skillUses: 3, musicUses: 0, summonUses: 1, summonActions: 0, potionsUsed: 0, mobHp: 0, help: 0, members: [[1005, 1822, 2188, 2, 2, 0, 0, 0, 0],
            [1003, 2181, 2336, 1, 1, 0, 0, 0, 0]] },
    'tank with shots and healer': { won: false, actions: 21, skillUses: 5, musicUses: 0, summonUses: 0, summonActions: 0, potionsUsed: 0, mobHp: 683, help: 0, members: [[1017, 1748, 561, 8, 1, 7, 1, 0, 0],
            [1011, 2181, 2200, 4, 4, 0, 1, 0, 0]] }
};
for (const [name, members, npcId, seed] of PARTY) {
    members.forEach(assertNativeHeldPolicy);
    assert.deepStrictEqual(partyOutcome(members, npcId, seed), PARTY_GOLDEN[name], `party: ${name}`);
}

// ---------- a party of one fights exactly like the solo loop ----------
// Solo limits set to the party's (15 s, 96 actions); the tank role keeps the
// party's mob turn from drawing a random target among one member.
for (const [name, state, npcId, seed] of SOLO) {
    const spot = spotFor(npcId);
    const mob = ColdCombatProfile.npcForSpot(spot, () => 0.5, { preferredNpcId: npcId });
    const encounter = PveEncounter.save(null, PveEncounter.key([state], spot), mob, mob.maxHp, TS,
        { botReadyAt: 0, mobReadyAt: 0 });
    const member = { ...state, stats: { ...state.stats, role: 'tank', pveEncounter: encounter } };
    const solo = withSeed(seed, (rng) => resolveFight({ state: member, spot: spotFor(npcId), pressure: {}, targetNpcId: npcId,
        rng, timestamp: TS, fightLimitMs: 15000, maxActions: 96 }));
    const party = withSeed(seed, (rng) => Resolver.resolvePartyFight({ members: [member], spot: spotFor(npcId), targetNpcId: npcId, rng, timestamp: TS }));
    const m = party.members[0];
    assert.deepStrictEqual({
        won: party.won, died: m.vitals.hp <= 0, hp: Math.max(0, m.vitals.hp), mp: Math.max(0, m.vitals.mp),
        actions: party.debug.actions, skillUses: m.skillUses, shotActions: m.shotActions, heals: m.heals, musicUses: m.musicUses,
        summonUses: m.summonUses, summonActions: m.summonActions, potionsUsed: m.potionsUsed,
        mobHp: m.vitals.hp <= 0 ? null : Math.round(party.debug.remainingHp)
    }, {
        won: solo.won, died: solo.died, hp: solo.hp, mp: solo.mp,
        actions: solo.debug.actions, skillUses: solo.debug.skillUses, shotActions: solo.debug.shotActions, heals: solo.debug.heals,
        musicUses: solo.debug.musicUses, summonUses: solo.debug.summonUses, summonActions: solo.debug.summonActions,
        potionsUsed: solo.debug.potionsUsed,
        // a dead solo bot keeps no encounter, so its mob HP is unknown
        mobHp: solo.died ? null : solo.encounter ? Math.round(solo.encounter.hp) : 0
    }, `party of one = solo: ${name}`);
}

// ---------- solo start vitals and the physical damage spread ----------
// Stored HP / MP above the maximum start the solo fight at the maximum, as the party fight does.
const overfull = { ...gladiator, vitals: { hp: 999999, mp: 999999 } };
const overfullFight = withSeed(2, (rng) => resolveFight({ state: overfull, spot: spotFor(573), pressure: {}, targetNpcId: 573,
    rng, timestamp: TS, fightLimitMs: 60000, maxActions: 400 }));
assert.ok(overfullFight.hp <= overfullFight.maxHp && overfullFight.mp <= overfullFight.maxMp, 'solo start HP and MP are clamped to the maximum');
assert.deepStrictEqual(Math.round(overfullFight.hp), soloOutcome(gladiator, 573, 2).hp, 'an overfull bot fights like a bot at full HP');
// Every damage roll of a cold fight draws from the fight rng: Math.random does not change the outcome.
const fightWith = (randomSeed) => {
    const realRandom = Math.random;
    Math.random = seeded(randomSeed);
    try { return soloOutcome(tyrant, 573, 7); } finally { Math.random = realRandom; }
};
assert.deepStrictEqual(fightWith(1), fightWith(2), 'physical damage spread comes from the fight rng, not Math.random');

// ---------- cold PvP: the shared attack and the cooldown from cast start ----------
const Pvp = invoke('GameServer/Bot/Population/ColdPvpResolver');
function duelist(id, skills) {
    const at = { locX: 50000, locY: 15000, locZ: -5000 };
    return { characterId: id, name: `Duelist${id}`, level: 40, classId: 0, phase: 'cold', loc: at,
        vitals: { hp: 1000, mp: 500 }, stats: { classId: 0, coldCombat: { version: 1, classId: 0, cp: 0, cpAt: TS,
            base: { str: 40, dex: 30, con: 43, int: 21, wit: 11, men: 25 },
            equipment: { weaponKind: 'Weapon.Sword', pAtk: 100, pAtkRnd: 0, mAtk: 100, atkSpd: 379, critical: 0, accur: 0,
                pDef: 200, mDef: 100, evasion: 0 },
            effects: [], skills } } };
}
const windStrike = { selfId: 1177, level: 5, spell: true, passive: false, power: 50, mp: 20, hitTime: 4000, reuse: 60000 };
const left = duelist(2001, [{ selfId: 1, level: 1, passive: true }]);
const right = duelist(2002, [windStrike]);
const duel = Pvp.resolve({ sides: [{ principal: left, members: [left] }, { principal: right, members: [right] }],
    roles: new Map(), timestamp: TS, rng: seeded(5), personaFor: () => ({ traits: { caution: 0 } }) });
assert.ok(duel.started, 'the duel starts');
const caster = duel.fighters.find((f) => f.id === 2002);
assert.strictEqual(caster.skills, 1, 'Wind Strike is cast once');
// side 1 opens at 0 ms: the 4000 ms cast starts at TS, its 60 s reuse with it (C4), not after the cast
assert.strictEqual(duel.updates.get(2002).stats.coldCombat.cooldowns[1177], TS + 60000, 'PvP reuse starts at cast start');

// ---------- action delays ----------
// rounded to 0.001 ms: the speed ratio leaves float noise (999.9999999999999)
const delay = (profile, skill) => Math.round(Resolver.combat.actionDelayMs(profile, skill) * 1000) / 1000;
const speeds = { castSpd: 333, atkSpd: 333 };
assert.strictEqual(delay(speeds, { spell: true, hitTime: 1000 }), 1000, 'spell: base 1000 ms at cast speed 333');
assert.strictEqual(delay(speeds, { spell: true, hitTime: 0 }), 1000, 'spell without a cast time: 1000 ms fallback');
assert.strictEqual(delay({ castSpd: 666, atkSpd: 333 }, { spell: true, hitTime: 2000 }), 1000, 'spell at double cast speed');
// C4 floor (L2Character.java:1458-1466): a skill with a base of at least 500 ms casts in no less than 500 ms;
// a shorter skill has no floor
assert.strictEqual(delay({ castSpd: 1332, atkSpd: 333 }, { spell: true, hitTime: 500 }), 500, 'spell: 500 ms floor');
assert.strictEqual(delay({ castSpd: 1332, atkSpd: 333 }, { spell: true, hitTime: 400 }), 100, 'spell under 500 ms: no floor');
assert.strictEqual(delay(speeds, { spell: false, hitTime: 0 }), 600, 'physical skill without a cast time: 600 ms fallback');
assert.strictEqual(delay({ castSpd: 333, atkSpd: 666 }, { spell: false, hitTime: 1200 }), 600, 'physical skill scales with attack speed');
assert.strictEqual(delay({ castSpd: 333, atkSpd: 333 }, { spell: false, hitTime: 300 }), 300, 'physical skill');
assert.strictEqual(delay({ castSpd: 333, atkSpd: 1332 }, { spell: false, hitTime: 600 }), 500, 'physical skill: 500 ms floor');
assert.strictEqual(delay({ castSpd: 333, atkSpd: 1332 }, { spell: false, hitTime: 400 }), 100, 'physical skill under 500 ms: no floor');
assert.strictEqual(delay({ castSpd: 1332, atkSpd: 333 }, { spell: true, hitTime: 0 }), 500, 'spell fallback 1000 ms keeps the 500 ms floor');
assert.strictEqual(delay(speeds), 1411.411, 'normal attack at attack speed 333');
assert.strictEqual(delay({ castSpd: 333, atkSpd: 2000 }), 250, 'normal attack: 250 ms floor (cold only; C4 has no attack-time floor)');
// A loaded spiritshot cuts a spell to 70% (Formulas.calcSkillHitTime, as hot); a physical skill keeps its time.
const shotDelay = (profile, skill) => Math.round(Resolver.combat.actionDelayMs(profile, skill, true) * 1000) / 1000;
// (4000 ms at cast speed 333 is 3999.99..., floored after the cut)
assert.strictEqual(shotDelay(speeds, { spell: true, hitTime: 4000 }), 2799, 'spell with a spiritshot: 70% of the cast');
assert.strictEqual(shotDelay(speeds, { spell: true, hitTime: 600 }), 500, 'spell with a spiritshot keeps the 500 ms floor');
assert.strictEqual(shotDelay(speeds, { spell: false, hitTime: 1200 }), 1200, 'physical skill: no spiritshot cut');

// ---------- magic critical rate in the cold profile ----------
// The cold profile stores the C4 rate once: base 8 x WIT bonus (a weapon is held) x magic-critical buffs.
const sorcererWit = Number(sorcererProfileFor().base.wit);
function sorcererProfileFor(effects = []) {
    return ColdCombatProfile.fightProfile({ ...sorcerer, stats: { ...sorcerer.stats, coldCombat: { effects } } }, TS);
}
const plainSorcerer = sorcererProfileFor();
const Formulas = invoke('GameServer/Formulas');
assert.strictEqual(plainSorcerer.mCritRate, 8 * Formulas.calcBaseMod.WIT(Math.max(1, Math.round(sorcererWit))),
    'cold magic critical rate: 8 x WIT bonus with a weapon');
const wildMagic = { key: 'wild_magic', id: 1303, level: 2, type: 'buff', stats: { mCritRateMul: 4 }, expiresAt: TS + 60000 };
assert.strictEqual(sorcererProfileFor([wildMagic]).mCritRate, plainSorcerer.mCritRate * 4, 'Wild Magic quadruples the cold magic critical rate');
const focus = { key: 'focus', id: 1077, level: 3, type: 'buff', stats: { pCritRateMul: 1.3, pCritRateAdd: 100 }, expiresAt: TS + 60000 };
const focused = sorcererProfileFor([focus]);
assert.ok(focused.critical > plainSorcerer.critical, 'Focus raises the physical critical rate');
assert.strictEqual(focused.mCritRate, plainSorcerer.mCritRate, 'a physical critical buff does not change spell criticals');
const unarmed = ColdCombatProfile.profileFor({ ...sorcerer, inventory: {} }, TS);
assert.strictEqual(unarmed.mCritRate, 8, 'no weapon: the base 8 per mille');

// Monkey-patching ColdClassPolicy.select (used by offline fight diagnostics)
// must be observed by resolveFight and produce identical outcomes to the default Rust fast path.
{
    const ColdClassPolicy = invoke('GameServer/Bot/Population/ColdClassPolicy');
    assert.strictEqual(ColdClassPolicy.select, ColdClassPolicy.DEFAULT_SELECT);
    const baseline = soloOutcome(gladiator, 573, 1);
    let intercepted = 0;
    const origSelect = ColdClassPolicy.select;
    ColdClassPolicy.select = (profile, context) => {
        if (!context?.prepare) intercepted += 1;
        return origSelect(profile, context);
    };
    let hooked;
    try {
        hooked = soloOutcome(gladiator, 573, 1);
    } finally {
        ColdClassPolicy.select = origSelect;
    }
    assert.ok(intercepted > 0, 'monkey-patched ColdClassPolicy.select must fire during solo fights');
    assert.deepStrictEqual(hooked, baseline, 'hooked ColdClassPolicy.select path must match native Rust fast path');
    assert.strictEqual(ColdClassPolicy.select, ColdClassPolicy.DEFAULT_SELECT, 'restoring select re-engages native fast path');
    assert.deepStrictEqual(soloOutcome(gladiator, 573, 1), baseline);
}

console.log('test_cold_combat_parity passed');
