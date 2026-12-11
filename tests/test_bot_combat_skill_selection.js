const assert = require('assert');

require('../src/Global');

const BotAI = invoke('GameServer/Bot/BotAI');
const C4SkillRules = invoke('GameServer/Skills/C4SkillRules');
const EffectStore = invoke('GameServer/Effects/EffectStore');
const SummonerTactics = invoke('GameServer/Bot/AI/SummonerTactics');
const World = invoke('GameServer/World/World');
const { registerSessions } = require('./helpers/worldSessions');
const NpcDied = invoke('GameServer/Actor/Generics/NpcDied');

function skill(selfId, options = {}) {
    return {
        selfId,
        fetchSelfId: () => selfId,
        fetchName: () => options.name || `skill_${selfId}`,
        fetchConsumedMp: () => options.mp ?? 5,
        fetchPassive: () => false,
        fetchSemantic: () => options.semantic || {},
        fetchSkillType: () => options.type || C4SkillRules.DAMAGE,
        fetchTargetKind: () => options.target || 'enemy',
        fetchDistance: () => options.range ?? 600,
        fetchPower: () => options.power ?? 20,
        fetchSpell: () => options.spell === true
    };
}

function bot(classId, ownedSkills = [], mp = 100, weaponKind = '', hp = 100, maxHp = 100) {
    return {
        fetchClassId: () => classId,
        fetchHp: () => hp,
        fetchMaxHp: () => maxHp,
        fetchMp: () => mp,
        fetchMaxMp: () => 100,
        fetchCollectivePAtk: () => 100,
        fetchLocX: () => 0,
        fetchLocY: () => 0,
        skillset: {
            skills: ownedSkills,
            fetchSkill(selfId) {
                return this.skills.find((entry) => entry.selfId === selfId) || null;
            }
        },
        backpack: {
            fetchTotalWeaponKind: () => weaponKind,
            fetchTotalWeaponPAtkRnd: () => 0,
            fetchEquippedArmors: () => []
        }
    };
}

function npc(id = 1001, options = {}) {
    return {
        fetchId: () => id,
        fetchHp: () => options.hp ?? 1000,
        fetchCollectivePDef: () => options.pDef ?? 100,
        fetchLocX: () => 400,
        fetchLocY: () => 0
    };
}

function generics() {
    return {
        skills: [],
        attacks: [],
        skillExec(_session, _bot, data) {
            this.skills.push(data);
        },
        attackExec(_session, _bot, data) {
            this.attacks.push(data);
        }
    };
}

const originalRandom = Math.random;
const originalFetchNpcsInRadius = World.fetchNpcsInRadius;
const originalWorldUser = World.user;

try {
    Math.random = () => 0;
    World.fetchNpcsInRadius = () => [];

    const spoilSkill = skill(254, {
        name: 'Spoil',
        type: C4SkillRules.SPOIL,
        mp: 5,
        target: 'enemy'
    });
    const spoiler = bot(55, [spoilSkill], 100);
    spoiler.fetchId = () => 11000;
    invoke('GameServer/DataCache').fetchNpcRewardsFromSelfId = (_selfId, callback) => callback({ spoils: [{ items: [{}] }] });
    const spoilTarget = {
        ...npc(11001),
        fetchSelfId: () => 777,
        fetchAttackable: () => true,
        isDead: () => false
    };
    const spoilSession = {};
    const spoilGenerics = generics();
    BotAI.executeCombat(spoilSession, spoiler, spoilTarget, spoilGenerics);
    assert.deepStrictEqual(spoilGenerics.skills[0], { id: 11001, selfId: 254, ctrl: true },
        'a spoiler must make one Spoil attempt before starting its damage rotation');
    assert.strictEqual(spoilSession.lastCombatDecision.action, 'cast_spoil',
        'the Spoil attempt must be visible in hot combat telemetry');
    BotAI.executeCombat(spoilSession, spoiler, spoilTarget, spoilGenerics);
    assert.strictEqual(spoilGenerics.skills.filter((entry) => entry.selfId === 254).length, 1,
        'a spoiler must not retry Spoil on the same encounter');

    const drySpoiler = bot(55, [spoilSkill], 0);
    const drySession = {};
    const dryGenerics = generics();
    BotAI.executeCombat(drySession, drySpoiler, {
        ...npc(11004), fetchAttackable: () => true, isDead: () => false
    }, dryGenerics);
    assert.strictEqual(dryGenerics.skills.length, 0, 'a spoiler without enough MP must skip Spoil');
    assert.strictEqual(dryGenerics.attacks.length, 1, 'skipping Spoil must not block the normal damage rotation');

    const pvpGenerics = generics();
    BotAI.executePvPCombat({}, spoiler, { ...npc(11005), isDead: () => false }, pvpGenerics);
    assert.strictEqual(pvpGenerics.skills.some((entry) => entry.selfId === 254), false,
        'a spoiler must never try Spoil against a player target');

    const sweeper = bot(55, [skill(42, {
        name: 'Sweeper',
        type: C4SkillRules.SWEEP,
        target: 'corpse_mob',
        mp: 0
    })], 100);
    sweeper.fetchId = () => 11002;
    const spoiledCorpse = {
        ...npc(11003),
        fetchAttackable: () => true,
        isDead: () => true,
        state: { fetchDead: () => true },
        model: { spoil: { spoiled: true, swept: false, spoilerId: 11002 } }
    };
    const sweepSession = {};
    const sweepGenerics = generics();
    assert.strictEqual(BotAI.trySweep(sweepSession, sweeper, spoiledCorpse, sweepGenerics), true,
        'a spoiler must queue Sweeper after its marked mob dies');
    assert.deepStrictEqual(sweepGenerics.skills[0], { id: 11003, selfId: 42, ctrl: true });
    assert.strictEqual(BotAI.trySweep(sweepSession, sweeper, spoiledCorpse, sweepGenerics), false,
        'a spoiler must not queue duplicate Sweeper casts for one corpse');

    const automaticCorpse = {
        ...npc(11006),
        fetchSelfId: () => 777,
        fetchAttackable: () => true,
        isDead: () => true,
        state: { fetchDead: () => true },
        model: { spoil: { spoiled: true, swept: false, spoilerId: 11002 } }
    };
    const automaticSession = { accountId: 'bot_automatic_sweeper', actor: sweeper };
    World.user = { sessions: [automaticSession] };
    const automaticGenerics = generics();
    assert.strictEqual(NpcDied.autoSweepSpoiledCorpse(automaticCorpse, automaticGenerics), true,
        'the authoritative NPC death path must queue Sweeper for the bot that owns the spoil mark');
    assert.deepStrictEqual(automaticGenerics.skills[0], { id: 11006, selfId: 42, ctrl: true });

    const mage = bot(10, []);
    const mageGenerics = generics();
    BotAI.executeCombat({}, mage, npc(1101), mageGenerics);
    assert.strictEqual(mage.skillset.skills.length, 0, 'mage should not invent Wind Strike when it is not learned');
    assert.strictEqual(mageGenerics.skills.length, 0, 'mage without learned nuke should not cast an invented skill');
    assert.strictEqual(mageGenerics.attacks.length, 0, 'mage without a learned nuke must not melee a healthy target');
    const desperateMage = generics();
    BotAI.executePvPCombat({}, mage, npc(1101), desperateMage);
    assert.strictEqual(desperateMage.attacks.length, 1, 'a committed PvP mage can fight with its weapon when no spell is available');

    const lastManaFighter = bot(0, [skill(3, { mp: 5, power: 100 })], 10);
    const pveReserve = generics();
    BotAI.executeCombat({}, lastManaFighter, npc(1101), pveReserve);
    assert.strictEqual(pveReserve.skills.length, 0, 'farming still preserves the MP reserve');
    const pvpReserve = generics();
    BotAI.executePvPCombat({}, lastManaFighter, npc(1101), pvpReserve);
    assert.strictEqual(pvpReserve.skills.length, 1, 'PvP may spend the last affordable offensive MP');

    const archer = bot(9, [skill(56, { mp: 5, range: 700, power: 24, semantic: { requires: { weaponsAllowed: 32 } } })], 20, 'Weapon.Bow');
    const archerGenerics = generics();
    BotAI.executeCombat({}, archer, npc(1102), archerGenerics);
    assert.deepStrictEqual(archerGenerics.skills[0], { id: 1102, selfId: 56, ctrl: true });
    assert.strictEqual(archerGenerics.attacks.length, 0, 'archer with learned Power Shot should cast it before ranged attack fallback');
    const bridgeTarget = { ...npc(1102), fetchLocX: () => 770 };
    const wallActions = generics();
    const wallPolicy = { holdPosition: true, inRangeOnly: true };
    const noShot = generics();
    BotAI.executePvPCombat({}, mage, bridgeTarget, noShot, wallPolicy);
    BotAI.executePvPCombat({}, mage, npc(1103, { hp: 1 }), noShot, wallPolicy);
    BotAI.executePvPCombat({}, archer, bridgeTarget, noShot, wallPolicy);
    assert.deepEqual(noShot.attacks, [], 'a staff finisher or out-of-range bow must not start a chase from a post');
    archer.backpack.fetchEquippedWeapon = () => ({ fetchKind: () => 'Weapon.Bow', fetchAttackRange: () => 800 });
    BotAI.executePvPCombat({}, archer, bridgeTarget, wallActions, wallPolicy);
    assert.equal(wallActions.skills.length, 0, 'the wall bow cannot use a 700-range skill on a target at 770');
    assert.deepEqual(wallActions.attacks, [{ id: 1102, ctrl: true }], 'the fallback uses the equipped bow range');
    archer.skillset.skills.push(skill(101, { range: 900, mp: 5 }));
    BotAI.executePvPCombat({}, archer, bridgeTarget, wallActions, wallPolicy);
    assert.equal(wallActions.skills[0]?.selfId, 101, 'a longer shot is available from the same post');
    archer.skillset.skills.pop();
    delete archer.backpack.fetchEquippedWeapon;

    let closeTargetX = 120;
    const closeTarget = {
        ...npc(11020),
        fetchLocX: () => closeTargetX,
        fetchLocZ: () => 0,
        fetchAttackable: () => true,
        isDead: () => false
    };
    const closeArcher = bot(9, [skill(56, {
        name: 'Power Shot',
        mp: 5,
        range: 700,
        power: 24,
        semantic: { requires: { weaponsAllowed: 32 } }
    })], 100, 'Weapon.Bow');
    closeArcher.fetchId = () => 2001102;
    closeArcher.fetchLocZ = () => 0;
    closeArcher.state = {
        fetchTowards: () => false,
        fetchCasts: () => false,
        fetchHits: () => false
    };
    closeArcher.moves = [];
    closeArcher.moveTo = (data) => closeArcher.moves.push(data);
    const closeArcherSession = { plan: 'hunting' };
    const closeArcherGenerics = generics();
    BotAI.executeCombat(closeArcherSession, closeArcher, closeTarget, closeArcherGenerics);
    assert.strictEqual(closeArcher.moves.length, 1, 'an autonomous archer must reposition before any offensive skill in melee range');
    assert.strictEqual(closeArcherGenerics.skills.length, 0, 'a close autonomous archer must not unload Power Shot before kiting');
    assert.strictEqual(closeArcherGenerics.attacks.length, 0, 'a close autonomous archer must not replace the blocked skill with a point-blank attack');
    assert.strictEqual(closeArcherSession.lastCombatDecision.action, 'kite');

    BotAI.executeCombat(closeArcherSession, closeArcher, closeTarget, closeArcherGenerics);
    assert.strictEqual(closeArcher.moves.length, 1, 'the kite cooldown must suppress duplicate movement commands');
    assert.strictEqual(closeArcherGenerics.skills.length, 0, 'the kite cooldown must still block point-blank offensive skills');
    assert.strictEqual(closeArcherSession.lastCombatDecision.action, 'hold_range');

    closeTargetX = 650;
    BotAI.executeCombat(closeArcherSession, closeArcher, closeTarget, closeArcherGenerics);
    assert.strictEqual(closeArcherGenerics.skills.length, 1, 'the archer should use Power Shot after restoring ranged spacing');

    closeTargetX = 120;
    const playerPartyGenerics = generics();
    BotAI.executeCombat({
        plan: 'following',
        partyCompanion: true,
        followPlayerSession: {}
    }, closeArcher, closeTarget, playerPartyGenerics);
    assert.strictEqual(playerPartyGenerics.attacks.length, 1,
        'a safe party archer must use its bow without the autonomous kite boundary blocking combat');
    assert.strictEqual(playerPartyGenerics.skills.length, 0,
        'a safe party archer must save its offensive skills');

    const partyArcher = { ...archer, fetchId: () => 20100, fetchIsOnline: () => true };
    let tankHp = 100;
    const partyTank = {
        ...bot(5), fetchId: () => 20101, fetchHp: () => tankHp, fetchIsOnline: () => true
    };
    const partyHealer = { ...bot(15), fetchId: () => 20102, fetchIsOnline: () => true };
    const leaderSession = { actor: partyTank };
    const partyArcherSession = { actor: partyArcher, partyCompanion: true, followPlayerSession: leaderSession };
    const healerSession = { actor: partyHealer, partyCompanion: true, followPlayerSession: leaderSession };
    const savedPartyUser = World.user;
    registerSessions([leaderSession, partyArcherSession, healerSession]);
    const partyMob = {
        ...npc(20200), fetchAttackable: () => true, isDead: () => false,
        fetchDestId: () => partyTank.fetchId()
    };
    const add = { ...partyMob, fetchId: () => 20201 };
    const checkPartyAttack = (label, target, nearby, expectSkill) => {
        World.fetchNpcsInRadius = () => nearby;
        const calls = generics();
        BotAI.executeCombat(partyArcherSession, partyArcher, target, calls);
        assert.strictEqual(calls.skills.length, expectSkill ? 1 : 0, label);
        assert.strictEqual(calls.attacks.length, expectSkill ? 0 : 1, label);
        if (!expectSkill) {
            assert.strictEqual(calls.attacks[0].range, 700, 'conserving skills must preserve bow attack range');
            assert.strictEqual(partyArcherSession.lastCombatDecision.reason, 'party_archer_conserve_skills');
        }
    };
    checkPartyAttack('one mob on a healthy tank is routine farming', partyMob, [partyMob], false);
    tankHp = 49;
    checkPartyAttack('a wounded party member unlocks offensive shots', partyMob, [partyMob], true);
    tankHp = 100;
    checkPartyAttack('recovering party HP returns the archer to autoattacks', partyMob, [partyMob], false);
    checkPartyAttack('a mob attacking the archer is dangerous', {
        ...partyMob, fetchDestId: () => partyArcher.fetchId()
    }, [], true);
    checkPartyAttack('a mob attacking the healer is dangerous', {
        ...partyMob, fetchDestId: () => partyHealer.fetchId()
    }, [], true);
    checkPartyAttack('two active attackers unlock offensive shots', partyMob, [partyMob, add], true);
    checkPartyAttack('an idle nearby mob is not an active add', partyMob, [partyMob, {
        ...add, fetchDestId: () => 0
    }], false);
    checkPartyAttack('a dead add is not dangerous', partyMob, [partyMob, {
        ...add, isDead: () => true
    }], false);
    EffectStore.apply(add, { id: 1069, key: 'sleep', type: 'debuff', durationMs: 10000 });
    checkPartyAttack('a sleeping add does not unlock damage skills', partyMob, [partyMob, add], false);
    EffectStore.remove(add, 'sleep');
    const partyPvpCalls = generics();
    BotAI.executePvPCombat(partyArcherSession, partyArcher, npc(20202), partyPvpCalls);
    assert.strictEqual(partyPvpCalls.skills.length, 1, 'a healthy party archer must use offensive skills in PvP');
    const lastMpArcher = { ...partyArcher, fetchMp: () => 5 };
    const lastMpPvpCalls = generics();
    BotAI.executePvPCombat(partyArcherSession, lastMpArcher, npc(20202), lastMpPvpCalls);
    assert.strictEqual(lastMpPvpCalls.skills.length, 1, 'party PvP must allow the last affordable shot without a mana reserve');
    const archerPolicy = invoke('GameServer/Bot/AI/PartyArcherCombatPolicy');
    let archerHitting = true;
    let archerCasting = false;
    let archerStops = 0;
    partyArcher.state = {
        fetchHits: () => archerHitting, setHits: value => { archerHitting = value; },
        fetchCasts: () => archerCasting, setCasts: value => { archerCasting = value; }
    };
    partyArcher.automation = { abortAll: () => { archerStops += 1; } };
    World.fetchNpcsInRadius = () => [partyMob];
    assert.strictEqual(archerPolicy.reviewAutoAttack(partyArcherSession, partyArcher, partyMob), false,
        'routine farming must not restart a repeating bow attack');
    tankHp = 49;
    delete partyArcherSession.partyArcherSkillReviewAt;
    assert.strictEqual(archerPolicy.reviewAutoAttack(partyArcherSession, partyArcher, partyMob), true,
        'new party danger must release a repeating autoattack for an available skill');
    assert.strictEqual(archerHitting, false, 'the following-state busy guard must allow the emergency skill');
    assert.strictEqual(archerStops, 1);
    const emergencyCalls = generics();
    BotAI.executeCombat(partyArcherSession, partyArcher, partyMob, emergencyCalls);
    assert.strictEqual(emergencyCalls.skills.length, 1, 'the next combat dispatch must actually select the emergency shot');
    archerHitting = true;
    partyArcher.canUseSkill = () => false;
    delete partyArcherSession.partyArcherSkillReviewAt;
    assert.strictEqual(archerPolicy.reviewAutoAttack(partyArcherSession, partyArcher, partyMob), false,
        'a skill on reuse must not interrupt the existing autoattack');
    partyArcher.canUseSkill = () => true;
    archerCasting = true;
    delete partyArcherSession.partyArcherSkillReviewAt;
    assert.strictEqual(archerPolicy.reviewAutoAttack(partyArcherSession, partyArcher, partyMob), false,
        'the danger review must not cancel an active cast');
    archerCasting = false;
    tankHp = 100;
    assert.strictEqual(archerPolicy.reviewAutoAttack(partyArcherSession, partyArcher, npc(20202), { pvp: true }), true,
        'PvP must reconsider repeating autoattacks even when the party is healthy');
    World.user = savedPartyUser;
    World.fetchNpcsInRadius = () => [];

    const bowWithMeleeSkill = bot(9, [skill(3, { name: 'Power Strike', mp: 5, range: 50, power: 500 })], 100, 'Weapon.Bow');
    const bowWithMeleeSkillGenerics = generics();
    BotAI.executeCombat({}, bowWithMeleeSkill, npc(11021), bowWithMeleeSkillGenerics);
    assert.strictEqual(bowWithMeleeSkillGenerics.skills.length, 0, 'a bow user must exclude short-range offensive skills from its rotation');
    assert.deepStrictEqual(
        bowWithMeleeSkillGenerics.attacks[0],
        { id: 11021, ctrl: true, range: 700 },
        'a bow user without an available ranged skill must keep its normal attack at bow range'
    );

    const bowWithMixedSkills = bot(9, [
        skill(3, { name: 'Power Strike', mp: 5, range: 50, power: 500 }),
        skill(56, { name: 'Power Shot', mp: 5, range: 700, power: 24, semantic: { requires: { weaponsAllowed: 32 } } })
    ], 100, 'Weapon.Bow');
    const bowWithMixedSkillsGenerics = generics();
    BotAI.executeCombat({}, bowWithMixedSkills, npc(11022), bowWithMixedSkillsGenerics);
    assert.strictEqual(bowWithMixedSkillsGenerics.skills[0].selfId, 56, 'a bow user must choose its ranged shot even when a stronger short-range skill is learned');

    const fatalCounter = skill(314, { name: 'Fatal Counter', mp: 5, range: 900, power: 2908, type: C4SkillRules.FATAL });
    const powerShot = skill(56, { name: 'Power Shot', mp: 5, range: 700, power: 500, semantic: { requires: { weaponsAllowed: 32 } } });
    const fullHpFatalDecision = invoke('GameServer/Bot/AI/BotCombatUtility').select(
        bot(37, [fatalCounter, powerShot], 100, 'Weapon.Bow', 100, 100),
        npc(11023),
        'archer'
    );
    assert.strictEqual(fullHpFatalDecision.skill.fetchSelfId(), 56, 'a full-HP archer should not score zero-power Fatal Counter above an ordinary shot');
    const woundedFatalDecision = invoke('GameServer/Bot/AI/BotCombatUtility').select(
        bot(37, [fatalCounter, powerShot], 100, 'Weapon.Bow', 10, 100),
        npc(11024),
        'archer'
    );
    assert.strictEqual(woundedFatalDecision.skill.fetchSelfId(), 314, 'a wounded archer should prefer Fatal Counter after its missing-HP power becomes stronger');

    const swordFighter = bot(18, [
        skill(56, { name: 'Power Shot', mp: 5, range: 700, power: 90, semantic: { requires: { weaponsAllowed: 32 } } }),
        skill(3, { name: 'Power Strike', mp: 5, range: 40, power: 30 })
    ], 100, 'Weapon.Sword');
    const swordFighterGenerics = generics();
    BotAI.executeCombat({}, swordFighter, npc(1111), swordFighterGenerics);
    assert.strictEqual(swordFighterGenerics.skills[0].selfId, 3, 'a sword fighter must not prepare Power Shot and should use its valid melee skill');

    const cooldownFighter = bot(0, [skill(3, { name: 'Power Strike', mp: 5, range: 40, power: 30 })], 100, 'Weapon.Sword');
    cooldownFighter.canUseSkill = () => false;
    const cooldownFighterGenerics = generics();
    BotAI.executeCombat({}, cooldownFighter, npc(1113), cooldownFighterGenerics);
    assert.strictEqual(cooldownFighterGenerics.skills.length, 0, 'a melee skill on reuse must not be selected again');
    assert.strictEqual(cooldownFighterGenerics.attacks.length, 1, 'a melee bot must use its normal attack while its offensive skill is on reuse');

    const fighter = bot(0, [], 20);
    const fighterGenerics = generics();
    BotAI.executeCombat({}, fighter, npc(1103), fighterGenerics);
    assert.strictEqual(fighter.skillset.skills.length, 0, 'fighter should not invent Power Strike when it is not learned');
    assert.strictEqual(fighterGenerics.skills.length, 0);
    assert.strictEqual(fighterGenerics.attacks.length, 1);

    const utilityMage = bot(10, [
        skill(1177, { name: 'Wind Strike', mp: 8, power: 12, spell: true }),
        skill(1234, { name: 'Strong Nuke', mp: 12, power: 80, spell: true })
    ], 100);
    const utilityGenerics = generics();
    const utilitySession = {};
    BotAI.executeCombat(utilitySession, utilityMage, npc(1104), utilityGenerics);
    assert.strictEqual(utilityGenerics.skills[0].selfId, 1234, 'mage should choose the stronger learned offensive spell');
    assert.strictEqual(utilitySession.lastCombatDecision.skillId, 1234, 'combat choice should be observable');

    const DataCache = invoke('GameServer/DataCache');
    const Skillset = invoke('GameServer/Actor/Skillset');
    const Profiles = invoke('GameServer/Bot/Population/ColdCombatProfile');
    DataCache.init({ validate: false });
    for (const [classId, mainNuke, closeSpell] of [
        [12, 1230, 1231], // Sorcerer: Prominence, Aura Flare
        [27, 1235, 1231], // Spellsinger: Hydro Blast, Aura Flare
        [13, 1148, 1172], // Necromancer: Death Spike, Aura Burn
        [40, 1239, 1172]  // Spellhowler: Hurricane, Aura Burn
    ]) {
        const mage = bot(classId, [], 1000);
        mage.skillset = new Skillset();
        mage.skillset.populateSnapshot(Profiles.skillRecordsFromTree(classId, 44));
        mage.fetchMaxMp = () => 1000;
        mage.fetchCollectiveMAtk = () => 225;
        mage.fetchCollectiveCastSpd = () => 500;
        let bones = 0;
        mage.backpack.fetchItemFromSelfId = id => id === 2508 && bones > 0 ? { fetchAmount: () => bones } : undefined;
        let distance = 700;
        const target = {
            ...npc(12000 + classId), fetchLocX: () => distance, fetchCollectiveMDef: () => 135
        };
        const cast = () => {
            const calls = generics();
            BotAI.executeCombat({}, mage, target, calls, { party: true });
            assert.equal(calls.attacks.length, 0);
            return mage.skillset.fetchSkill(calls.skills[0]?.selfId);
        };

        for (const range of [700, 800, 900]) {
            distance = range;
            const chosen = cast();
            assert(chosen?.fetchDistance() >= distance, `class ${classId} should cast from ${distance}`);
            assert.notEqual(chosen.fetchSelfId(), 1148, 'Death Spike requires a Cursed Bone');
        }

        distance = 700;
        bones = 1;
        mage.canUseSkill = entry => [1177, mainNuke, closeSpell].includes(entry.fetchSelfId());
        assert.equal(cast()?.fetchSelfId(), mainNuke, 'a ready, affordable class nuke can cast from range');
        distance = 950;
        assert.equal(cast()?.fetchSelfId(), mainNuke, 'a mage can approach to the range of a ready long-range spell');

        for (const shortId of [closeSpell, 1275]) {
            const shortSpell = mage.skillset.fetchSkill(shortId);
            if (!shortSpell) continue;
            mage.canUseSkill = entry => entry.fetchSelfId() === shortId;
            distance = shortSpell.fetchDistance() + 1;
            assert.equal(cast(), undefined, 'a short spell must wait while the ranged spells are on reuse');
            distance--;
            assert.equal(cast()?.fetchSelfId(), shortId, 'a short spell is usable at its exact cast range');
        }

        if (mage.skillset.fetchSkill(1148)) {
            distance = 700;
            mage.canUseSkill = entry => entry.fetchSelfId() === 1148;
            assert.equal(cast()?.fetchSelfId(), 1148, 'one Cursed Bone makes Death Spike available');
            bones = 0;
            assert.equal(cast(), undefined, 'the next decision must see that the last bone is gone');
        }
    }

    const undeadNuke = skill(1028, {
        name: 'Might of Heaven',
        mp: 35,
        power: 42,
        spell: true,
        semantic: { undeadOnly: true }
    });
    const ordinaryNuke = skill(1177, { name: 'Wind Strike', mp: 8, power: 12, spell: true });
    const healerWithUndeadNuke = bot(30, [undeadNuke, ordinaryNuke], 100);
    const livingTarget = { ...npc(11045), fetchUndead: () => false };
    const livingTargetGenerics = generics();
    BotAI.executeCombat({}, healerWithUndeadNuke, livingTarget, livingTargetGenerics);
    assert.strictEqual(livingTargetGenerics.skills[0].selfId, 1177,
        'a healer must not select an undead-only nuke against a living target');

    const undeadTarget = { ...npc(11046), fetchUndead: () => true };
    const undeadTargetGenerics = generics();
    BotAI.executeCombat({}, healerWithUndeadNuke, undeadTarget, undeadTargetGenerics);
    assert.strictEqual(undeadTargetGenerics.skills[0].selfId, 1028,
        'a healer may select Might of Heaven against an undead target');

    const summon = skill(1276, {
        name: 'Summon Kai the Cat',
        mp: 70,
        type: C4SkillRules.SUMMON,
        target: 'self',
        spell: true
    });
    summon.fetchSummonNpcId = () => 12477;
    summon.fetchSummonIsCubic = () => false;
    const summoner = bot(14, [summon], 100);
    summoner.fetchId = () => 11040;
    const summonerGenerics = generics();
    const summonerSession = {};
    BotAI.executeCombat(summonerSession, summoner, npc(11040), summonerGenerics);
    assert.deepStrictEqual(summonerGenerics.skills[0], { id: 11040, selfId: 1276, ctrl: true },
        'a hot summoner must cast its learned servitor before falling back to mage damage');
    assert.strictEqual(summonerSession.lastCombatDecision.action, 'summon_servitor',
        'the hot summon action must be visible in combat telemetry');

    // The pet tanks, as in C4: with its servitor out, a hot
    // summoner adds its own damage only while the mob is on the pet.
    const pet = { fetchId: () => 77001, controlMode: 'attack', attackTargetId: 11041, fetchLocX: () => 390, fetchLocY: () => 0,
        fetchMaxHp: () => 500, fetchHp: () => 500, state: {} };
    const petOwner = bot(14, [], 100);
    petOwner.fetchId = () => 11040;
    petOwner.summon = pet;
    // hates: the mob's table, by id. The pet's hate over any hit frees the owner.
    const mobOn = (holder, hates = {}) => ({ ...npc(11041), fetchMostHated: () => holder,
        getHating: actor => hates[actor.fetchId()] || 0 });
    const waitSession = {};
    BotAI.executeCombat(waitSession, petOwner, mobOn(pet, { 77001: 1 }), generics());
    assert.strictEqual(waitSession.lastCombatDecision.action, 'summon_tanks', 'the owner holds a hit that would pass the pet\'s hate');
    const freeSession = {};
    BotAI.executeCombat(freeSession, petOwner, mobOn(pet, { 77001: 1e9 }), generics());
    assert.notStrictEqual(freeSession.lastCombatDecision?.action, 'summon_tanks', 'the owner strikes under the pet\'s hate');
    const retakenSession = {};
    BotAI.executeCombat(retakenSession, petOwner, mobOn(petOwner, { 11040: 1e9 }), generics());
    assert.notStrictEqual(retakenSession.lastCombatDecision?.action, 'summon_tanks', 'a lead the pet cannot soon retake: the owner under the mob fights');
    const tank = { fetchId: () => 11050 };
    const partySession = {};
    BotAI.executeCombat(partySession, { ...petOwner, party: { partyId: 9 } }, mobOn(tank), generics());
    assert.notStrictEqual(partySession.lastCombatDecision?.action, 'summon_tanks', 'in a party the tank holds the mob: the owner fights');
    // The owner waits only for a pet that can take the mob (PetTankRule): a
    // stopped pet ends the wait, whatever the hate says.
    const owning = (pet2) => { const owner = { ...petOwner, summon: pet2 }; const session = {};
        BotAI.executeCombat(session, owner, mobOn(pet2, { 77001: 1 }), generics()); return session.lastCombatDecision?.action; };
    const debuffed = (key) => ({ effects: { [key]: { type: 'debuff', key, expiresAt: Date.now() + 1e9 } } });
    const farPet = { ...pet, fetchLocX: () => 0, state: { fetchHits: () => false, inMotion: () => false } };
    assert.notStrictEqual(owning({ ...pet, ...debuffed('stun') }), 'summon_tanks', 'a stunned pet takes nothing: the owner fights');
    assert.notStrictEqual(owning({ ...farPet, ...debuffed('root') }), 'summon_tanks', 'a pet rooted short of the mob: the owner fights');
    assert.notStrictEqual(owning(farPet), 'summon_tanks', 'a pet stopped short of the mob: the owner fights');
    assert.strictEqual(owning({ ...pet, ...debuffed('root') }), 'summon_tanks', 'a rooted pet at the mob still strikes it: the owner waits');
    assert.strictEqual(owning({ ...farPet, state: { fetchHits: () => false, inMotion: () => true } }), 'summon_tanks', 'a pet on its way: the owner waits');
    assert.notStrictEqual(owning({ ...pet, fetchSummonSkillId: () => 301 }), 'summon_tanks', 'a pet that never attacks ends no wait: the owner fights');

    const necroCorpseSummon = skill(1154, {
        name: 'Summon Corrupted Man',
        mp: 70,
        type: C4SkillRules.SUMMON,
        target: 'corpse_mob',
        spell: true
    });
    necroCorpseSummon.fetchSummonNpcId = () => 12472;
    necroCorpseSummon.fetchSummonIsCubic = () => false;
    necroCorpseSummon.fetchLevel = () => 6;
    const necromancer = bot(13, [
        necroCorpseSummon,
        skill(1234, { name: 'Vampiric Claw', mp: 8, power: 40, spell: true })
    ], 100);
    necromancer.fetchId = () => 11045;
    const corpse = {
        ...npc(11046),
        fetchAttackable: () => true,
        isDead: () => true
    };
    const necroGenerics = generics();
    const necroSession = {};
    BotAI.executeCombat(necroSession, necromancer, corpse, necroGenerics);
    assert.deepStrictEqual(necroGenerics.skills[0], { id: 11046, selfId: 1154, ctrl: true },
        'a hot necromancer must cast its corpse summon on the freshly killed mob');
    assert.strictEqual(necroSession.lastCombatDecision.action, 'summon_corpse',
        'the hot necromancer corpse cast must be visible in combat telemetry');

    const necroLivingTargetGenerics = generics();
    BotAI.executeCombat({}, necromancer, npc(11047), necroLivingTargetGenerics);
    assert.strictEqual(necroLivingTargetGenerics.skills[0].selfId, 1234,
        'a necromancer must keep using its own offensive spell while the target is alive');

    assert.doesNotThrow(
        () => SummonerTactics.combatAction({}, necromancer, null, generics()),
        'a summon-aware combat tick with no selected target must not dereference a corpse target'
    );

    const controlledNecromancer = bot(13, [
        skill(1234, { name: 'Vampiric Claw', mp: 8, power: 40, spell: true })
    ], 100);
    controlledNecromancer.fetchId = () => 11048;
    EffectStore.apply(controlledNecromancer, {
        key: 'silence',
        id: 1064,
        type: 'debuff',
        category: 'silence',
        durationMs: 60000
    });
    const controlledNecromancerGenerics = generics();
    BotAI.executeCombat({}, controlledNecromancer, npc(11049), controlledNecromancerGenerics);
    assert.strictEqual(controlledNecromancerGenerics.skills.length, 0,
        'a party Necromancer under silence must not cast through the internal combat executor');
    assert.strictEqual(controlledNecromancerGenerics.attacks.length, 0,
        'a silenced party Necromancer must not melee a healthy target');
    EffectStore.remove(controlledNecromancer, 'silence');

    const activeSummon = {
        controlMode: 'attack',
        attackTargetId: 11043,
        fetchHp: () => 100,
        fetchMaxHp: () => 100
    };
    const activeSummoner = bot(14, [
        skill(1177, { name: 'Wind Strike', mp: 8, power: 40, spell: true })
    ], 100);
    activeSummoner.fetchId = () => 11041;
    activeSummoner.fetchDestId = () => 11043;
    activeSummoner.summon = activeSummon;
    const activeSummonerGenerics = generics();
    BotAI.executeCombat({}, activeSummoner, npc(11043), activeSummonerGenerics);
    assert.strictEqual(activeSummonerGenerics.skills[0].selfId, 1177,
        'a summoner with an attacking servitor must still cast its own offensive spell');
    assert.strictEqual(activeSummonerGenerics.attacks.length, 0,
        'an available summoner spell must win over the owner basic attack');

    const servitorPhysicalShield = skill(1140, {
        name: 'Servitor Physical Shield',
        mp: 44,
        target: 'pet',
        type: C4SkillRules.EFFECT,
        spell: true,
        semantic: {
            skillType: C4SkillRules.EFFECT,
            trait: 'buff',
            effect: 'servitor_physical_shield',
            effectType: 'buff',
            target: 'pet',
            stackFamily: 'pDef',
            stackOrder: 1.12,
            stats: { pDefMul: 1.12 }
        }
    });
    const strongerPartyShieldSummon = {
        effects: {},
        controlMode: 'follow',
        fetchId: () => 11060,
        fetchHp: () => 100,
        fetchMaxHp: () => 100,
        state: { fetchDead: () => false },
        isDead: () => false
    };
    EffectStore.apply(strongerPartyShieldSummon, {
        key: 'chant_of_shielding',
        id: 1009,
        level: 3,
        type: 'buff',
        stackFamily: 'pDef',
        stackOrder: 1.15,
        stats: { pDefMul: 1.15 },
        durationMs: 60000
    });
    const idleStackAwareSummoner = bot(14, [servitorPhysicalShield], 100);
    idleStackAwareSummoner.fetchId = () => 11061;
    idleStackAwareSummoner.summon = strongerPartyShieldSummon;
    const idleStackAwareGenerics = generics();
    const idleStackAwareAction = SummonerTactics.combatAction(
        {},
        idleStackAwareSummoner,
        null,
        idleStackAwareGenerics
    );
    assert.strictEqual(idleStackAwareGenerics.skills.length, 0,
        'a stronger same-family party buff must suppress a weaker servitor buff recast');
    assert.strictEqual(idleStackAwareAction.reason, 'summon_follow',
        'a fully covered servitor should return to follow state while idle');

    const combatFirstSummon = {
        effects: {},
        controlMode: 'attack',
        attackTargetId: 11064,
        fetchId: () => 11062,
        fetchHp: () => 100,
        fetchMaxHp: () => 100,
        state: { fetchDead: () => false },
        isDead: () => false
    };
    const combatFirstSummoner = bot(14, [servitorPhysicalShield, skill(1177, {
        name: 'Wind Strike',
        mp: 8,
        power: 40,
        spell: true
    })], 100);
    combatFirstSummoner.fetchId = () => 11063;
    combatFirstSummoner.fetchDestId = () => 11064;
    combatFirstSummoner.summon = combatFirstSummon;
    const combatFirstGenerics = generics();
    BotAI.executeCombat({}, combatFirstSummoner, npc(11064), combatFirstGenerics);
    assert.strictEqual(combatFirstGenerics.skills[0].selfId, 1177,
        'a summoner must use its offensive skill before idle servitor maintenance');
    assert.strictEqual(combatFirstGenerics.skills.some((entry) => entry.selfId === 1140), false,
        'a summoner must not cast a servitor buff while its target is active');

    const lowMpSummon = skill(1277, {
        name: 'Summon Mew the Cat',
        mp: 70,
        type: C4SkillRules.SUMMON,
        target: 'self',
        spell: true
    });
    lowMpSummon.fetchSummonNpcId = () => 12478;
    lowMpSummon.fetchSummonIsCubic = () => false;
    const lowMpSummonerGenerics = generics();
    BotAI.executeCombat({}, bot(14, [lowMpSummon], 50), npc(11042), lowMpSummonerGenerics);
    assert.strictEqual(lowMpSummonerGenerics.skills.length, 0,
        'a hot summoner without enough MP must not attempt to cast a servitor');
    assert.strictEqual(lowMpSummonerGenerics.attacks.length, 0,
        'a hot summoner without enough MP must not melee a healthy target');

    const raidSafeMage = bot(10, [
        skill(1235, { name: 'Area Nuke', mp: 5, power: 200, spell: true, semantic: { sourceTarget: 'area', radius: 200 } }),
        skill(1236, { name: 'Single Nuke', mp: 5, power: 20, spell: true })
    ], 100);
    const raidSafeDecision = invoke('GameServer/Bot/AI/BotCombatUtility').select(
        raidSafeMage,
        npc(11041),
        'mage',
        { avoidAreaDamage: true }
    );
    assert.strictEqual(raidSafeDecision.skill.fetchSelfId(), 1236,
        'raid combat must prefer single-target damage so controlled minions are not woken by AoE');

    const lowManaMage = bot(10, [
        skill(1177, { name: 'Wind Strike', mp: 8, power: 12, spell: true })
    ], 10);
    const lowManaMageGenerics = generics();
    BotAI.executeCombat({}, lowManaMage, npc(1109), lowManaMageGenerics);
    assert.strictEqual(lowManaMageGenerics.skills[0].selfId, 1177, 'a mage should cast whenever it can pay the spell cost, even below the old MP reserve');
    assert.strictEqual(lowManaMageGenerics.attacks.length, 0, 'a mage with mana for a nuke should not switch to melee');

    const emptyManaMage = bot(10, [
        skill(1177, { name: 'Wind Strike', mp: 8, power: 12, spell: true })
    ], 7);
    const emptyManaMageGenerics = generics();
    BotAI.executeCombat({}, emptyManaMage, npc(1110), emptyManaMageGenerics);
    assert.strictEqual(emptyManaMageGenerics.skills.length, 0, 'a mage without enough MP should not attempt an unaffordable spell');
    assert.strictEqual(emptyManaMageGenerics.attacks.length, 0, 'an empty-mana mage must not melee a healthy target');

    const soloFinisherMage = bot(10, [
        skill(1177, { name: 'Wind Strike', mp: 8, power: 12, spell: true })
    ], 100);
    const soloFinisherGenerics = generics();
    const soloFinisherSession = {};
    BotAI.executeCombat(soloFinisherSession, soloFinisherMage, npc(11101, { hp: 140 }), soloFinisherGenerics);
    assert.strictEqual(soloFinisherGenerics.skills.length, 0,
        'a solo mage should save MP instead of nuking a target within two staff hits');
    assert.strictEqual(soloFinisherGenerics.attacks.length, 1,
        'a solo mage may use melee to finish a target within two ordinary hits');
    assert.strictEqual(soloFinisherSession.lastCombatDecision.reason, 'mage_melee_finisher');
    assert.strictEqual(soloFinisherSession.lastCombatDecision.estimatedHits, 2);

    const partyFinisherMage = bot(10, [
        skill(1177, { name: 'Wind Strike', mp: 8, power: 12, spell: true })
    ], 7);
    const partyFinisherGenerics = generics();
    BotAI.executeCombat(
        { partyCompanion: true },
        partyFinisherMage,
        npc(11102, { hp: 70 }),
        partyFinisherGenerics,
        { basicAttackOnly: true }
    );
    assert.strictEqual(partyFinisherGenerics.skills.length, 0,
        'a party mage ordered not to cast must keep its spell unused');
    assert.strictEqual(partyFinisherGenerics.attacks.length, 1,
        'the same two-hit melee finisher rule must apply to a party mage');

    const justOutsideFinisherGenerics = generics();
    BotAI.executeCombat({}, soloFinisherMage, npc(11103, { hp: 141 }), justOutsideFinisherGenerics);
    assert.strictEqual(justOutsideFinisherGenerics.skills.length, 1,
        'a mage must cast when the target is just outside the two-hit melee threshold');
    assert.strictEqual(justOutsideFinisherGenerics.attacks.length, 0);

    const sleep = skill(1097, {
        name: 'Dreaming Spirit',
        mp: 10,
        power: 20,
        spell: true,
        type: C4SkillRules.EFFECT,
        semantic: { effect: 'sleep', trait: 'sleep', effectType: 'debuff' }
    });
    const orcMage = bot(49, [
        sleep,
        skill(1177, { name: 'Wind Strike', mp: 8, power: 12, spell: true })
    ], 100);
    const orcMageGenerics = generics();
    BotAI.executeCombat({}, orcMage, npc(1107), orcMageGenerics);
    assert.strictEqual(orcMageGenerics.skills[0].selfId, 1177, 'mage damage rotation should not prefer pure Sleep over a learned nuke');

    const controlOnlyMage = bot(49, [sleep], 100);
    const controlOnlyGenerics = generics();
    BotAI.executeCombat({}, controlOnlyMage, npc(1108), controlOnlyGenerics);
    assert.strictEqual(controlOnlyGenerics.skills.length, 0, 'pure control should wait for a tactical control policy');
    assert.strictEqual(controlOnlyGenerics.attacks.length, 1,
        'an Orc Mystic classified as a buffer should retain its normal weapon fallback');

    const reserveHealer = bot(15, [skill(1300, { mp: 20, power: 100, spell: true })], 50);
    const reserveGenerics = generics();
    BotAI.executeCombat({ hotBackgroundPartyId: 'support-party' }, reserveHealer, npc(1105), reserveGenerics);
    assert.strictEqual(reserveGenerics.skills.length, 0, 'healer should preserve support MP instead of casting an expensive nuke');
    assert.strictEqual(reserveGenerics.attacks.length, 0, 'a healer preserving support MP must not melee a healthy target');

    const soloHealerGenerics = generics();
    BotAI.executeCombat({}, reserveHealer, npc(1105), soloHealerGenerics);
    assert.strictEqual(soloHealerGenerics.skills[0]?.selfId, 1300,
        'solo healer can spend offensive MP while retaining the smaller self-support reserve');

    const supportingHealer = bot(15, [skill(1301, { mp: 5, power: 20, spell: true })], 100);
    const supportingGenerics = generics();
    BotAI.executeCombat({}, supportingHealer, npc(1112), supportingGenerics, { basicAttackOnly: true });
    assert.strictEqual(supportingGenerics.skills.length, 0, 'a hot-party healer ordered to conserve MP must not use an offensive spell');
    assert.strictEqual(supportingGenerics.attacks.length, 0, 'a hot-party healer must not melee a healthy target while conserving MP');

    for (const classId of [15, 16, 17, 29, 30, 42, 43, 97, 98, 105, 112]) {
        const caster = bot(classId, [skill(1177, { mp: 8, spell: true })], 100, 'Weapon.Sword');
        caster.canUseSkill = () => false;
        const cooldownCalls = generics();
        BotAI.executeCombat({}, caster, npc(11121), cooldownCalls);
        assert.strictEqual(cooldownCalls.attacks.length, 0,
            `staff caster class ${classId} must not switch to melee during spell reuse, even with another weapon equipped`);
        assert.strictEqual(cooldownCalls.skills.length, 0);

        caster.canUseSkill = () => true;
        const readyCalls = generics();
        BotAI.executeCombat({}, caster, npc(11121), readyCalls);
        assert.strictEqual(readyCalls.skills.length, 1, `staff caster class ${classId} must resume casting after reuse`);
        assert.strictEqual(readyCalls.attacks.length, 0);

        for (const party of [false, true]) {
            const session = { partyCompanion: party };
            const options = { basicAttackOnly: party };
            const finishCalls = generics();
            BotAI.executeCombat(session, caster, npc(11122, { hp: 140 }), finishCalls, options);
            assert.strictEqual(finishCalls.attacks.length, 1, `staff caster class ${classId} may finish in two hits, party=${party}`);
            assert.strictEqual(finishCalls.skills.length, 0);
            assert.strictEqual(session.lastCombatDecision.estimatedHits, 2);

            const healthyCalls = generics();
            BotAI.executeCombat(session, caster, npc(11123, { hp: 141 }), healthyCalls, options);
            assert.strictEqual(healthyCalls.attacks.length, 0, `staff caster class ${classId} must not exceed the two-hit threshold, party=${party}`);
        }
    }

    for (const classId of [21, 34, 49, 50, 51, 52, 100, 107, 115, 116]) {
        const meleeSupport = bot(classId, [skill(1177, { spell: true })], 100, 'Weapon.Blunt');
        meleeSupport.canUseSkill = () => false;
        const calls = generics();
        BotAI.executeCombat({}, meleeSupport, npc(11124), calls);
        assert.strictEqual(calls.attacks.length, 1, `melee support class ${classId} must retain its normal attack during reuse`);
    }

    const stunnedFighter = bot(0, [skill(3, { name: 'Power Strike', mp: 5, range: 40, power: 30 })], 100, 'Weapon.Sword');
    EffectStore.apply(stunnedFighter, { key: 'stun', id: 100, type: 'debuff', durationMs: 10000 });
    const stunnedSession = {};
    const stunnedGenerics = generics();
    assert.strictEqual(BotAI.executeCombat(stunnedSession, stunnedFighter, npc(1114), stunnedGenerics), false,
        'a stunned hot bot must not dispatch another combat action');
    assert.strictEqual(stunnedGenerics.skills.length, 0, 'a stunned hot bot must not cast through the internal SkillExec path');
    assert.strictEqual(stunnedGenerics.attacks.length, 0, 'a stunned hot bot must not attack through the internal AttackExec path');
    assert.strictEqual(stunnedSession.lastCombatDecision.reason, 'control_effect');

    const physicallyMutedFighter = bot(0, [], 100, 'Weapon.Sword');
    EffectStore.apply(physicallyMutedFighter, {
        key: 'physical_mute_test',
        id: 4215,
        type: 'debuff',
        stats: { physicalMute: true },
        durationMs: 10000
    });
    const physicallyMutedGenerics = generics();
    assert.strictEqual(BotAI.executeCombat({}, physicallyMutedFighter, npc(1115), physicallyMutedGenerics), false,
        'physical mute must block the basic-attack fallback');
    assert.strictEqual(physicallyMutedGenerics.attacks.length, 0,
        'a physically muted hot bot must not bypass canAttack through AttackExec');

    const physicallyMutedMage = bot(10, [
        skill(1177, { name: 'Wind Strike', mp: 8, power: 12, spell: true })
    ], 100);
    EffectStore.apply(physicallyMutedMage, {
        key: 'physical_mute_cast_test',
        id: 4215,
        type: 'debuff',
        stats: { physicalMute: true },
        durationMs: 10000
    });
    const physicallyMutedMageGenerics = generics();
    assert.strictEqual(BotAI.executeCombat({}, physicallyMutedMage, npc(1116), physicallyMutedMageGenerics), true,
        'physical mute alone must still allow an available spell');
    assert.strictEqual(physicallyMutedMageGenerics.skills.length, 1,
        'physical mute must not be treated as a full control effect');
    assert.strictEqual(physicallyMutedMageGenerics.attacks.length, 0);

    const dagger = bot(7, [
        skill(1400, { mp: 5, power: 30, range: 40 }),
        skill(1401, { mp: 5, power: 25, range: 40, type: C4SkillRules.BLOW })
    ], 100);
    const daggerGenerics = generics();
    BotAI.executeCombat({}, dagger, npc(1106), daggerGenerics);
    assert.strictEqual(daggerGenerics.skills[0].selfId, 1401, 'dagger should prefer a learned blow over generic damage');

    const protectedBoss = { ...npc(1199), fetchIsRaidBoss: () => true };
    const protectedSession = { currentTargetId: protectedBoss.fetchId() };
    const protectedGenerics = generics();
    const protectedResult = BotAI.executeCombat(protectedSession, dagger, protectedBoss, protectedGenerics);
    assert.strictEqual(protectedResult, false, 'the final combat boundary must reject a raid boss');
    assert.strictEqual(protectedSession.currentTargetId, undefined, 'rejecting a raid boss must clear a stale bot target');
    assert.strictEqual(protectedGenerics.skills.length, 0, 'a bot must not cast an offensive skill on a raid boss');
    assert.strictEqual(protectedGenerics.attacks.length, 0, 'a bot must not basic-attack a raid boss');

    const protectedMinion = { ...npc(1200), selfId: 10002 };
    const protectedMinionGenerics = generics();
    assert.strictEqual(BotAI.executeCombat({}, dagger, protectedMinion, protectedMinionGenerics), false,
        'the final combat boundary must reject raid minion templates even without a live boss link');
    assert.strictEqual(protectedMinionGenerics.attacks.length, 0, 'a bot must not basic-attack a raid minion');

    const groupCaster = bot(15, [skill(1177, { spell:true, mp:5 })], 100, 'Weapon.Blunt');
    const groupSession = {};
    BotAI.executePvPCombat(groupSession, groupCaster, npc(11125), generics(), {party:true});
    assert(groupSession.lastCombatDecision.reasons.includes('class_mode:party_pvp'), 'resolved party context reaches native offensive scoring for the leader');

    console.log('Bot combat skill selection checks passed');
} finally {
    Math.random = originalRandom;
    World.fetchNpcsInRadius = originalFetchNpcsInRadius;
    World.user = originalWorldUser;
}
