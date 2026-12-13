const assert = require('assert');

require('../src/Global');

const BotSupportPlanner = invoke('GameServer/Bot/AI/BotSupportPlanner');
const FollowingState = invoke('GameServer/Bot/AI/States/FollowingState');
const EffectStore = invoke('GameServer/Effects/EffectStore');
const HotBotPolicyOverlay = invoke('GameServer/Bot/AI/HotBotPolicyOverlay');
const World = invoke('GameServer/World/World');

function skill(id, name, level, effect, stats, target = 'friendly', type = null) {
    return {
        fetchSelfId: () => id,
        fetchName: () => name,
        fetchLevel: () => level,
        fetchPassive: () => false,
        fetchConsumedMp: () => 5,
        fetchTargetKind: () => target,
        fetchSkillType: () => type,
        fetchSemantic: () => ({ effectType: 'buff', effect, stats, target })
    };
}

let nextActorId = 1;
function actor(name, classId, skills = [], mp = 100, maxMp = 100, busy = false) {
    const id = nextActorId++;
    return {
        fetchId: () => id,
        fetchName: () => name,
        fetchClassId: () => classId,
        fetchMp: () => mp,
        fetchMaxMp: () => maxMp,
        skillset: { fetchSkills: () => skills },
        state: {
            fetchDead: () => false,
            fetchTowards: () => busy,
            fetchHits: () => false,
            fetchCasts: () => false
        }
    };
}

const shieldOne = skill(1040, 'Shield', 1, 'shield', { pDefMul: 1.08 });
const chantOfLife = skill(1229, 'Chant of Life', 1, 'chant_of_life', {}, 'friendly', 'hot');
const kissOfEva = skill(1073, 'Kiss of Eva', 2, 'kiss_of_eva', { breath: 7 });
const soulShieldTwo = skill(1010, 'Soul Shield', 2, 'soul_shield', { pDefMul: 1.12 });
const empower = skill(1059, 'Empower', 1, 'empower', { mAtkMul: 1.2 });
const shaman = actor('Noren', 49, [soulShieldTwo]);
const mage = actor('Saren', 25, [shieldOne]);
const target = actor('Slava', 0);

const sharedRaidShield = skill(1040, 'Shield', 3, 'shield', { pDefMul: 1.15 });
const raidHealer = actor('RaidHealer', 43, [sharedRaidShield], 100);
const raidBuffer = actor('RaidProphet', 17, [sharedRaidShield], 60);
const buffRecipient = actor('RaidRecipient', 5);
assert.strictEqual(BotSupportPlanner.nextPartyAction([{ actor: buffRecipient }], [raidHealer, raidBuffer]).provider,
    raidBuffer, 'an equivalent buff must use buffer MP before the richer healer reserve');
const emptyBuffer = actor('EmptyProphet', 17, [sharedRaidShield], 0);
assert.strictEqual(BotSupportPlanner.nextPartyAction([{ actor: buffRecipient }], [raidHealer, emptyBuffer]).provider,
    raidHealer, 'the healer can fill in when the alternate buffer cannot cast');
const weakerBuffer = actor('WeakProphet', 17, [shieldOne], 100);
assert.strictEqual(BotSupportPlanner.nextPartyAction([{ actor: buffRecipient }], [raidHealer, weakerBuffer]).provider,
    raidHealer, 'do not sacrifice a stronger healer buff solely to save MP');
const uniqueHealer = actor('UniqueSupport', 43, [empower]);
const mageRecipient = actor('RaidMage', 10);
assert.strictEqual(BotSupportPlanner.nextPartyAction([{ actor: mageRecipient }], [uniqueHealer]).provider,
    uniqueHealer, 'unique useful healer buffs must remain in the preparation plan');

const preparationTarget = actor('RaidTank', 5);
const preparationShield = skill(2040, 'Raid Shield', 1, 'raid_shield', { pDefMul: 1.08 });
const preparationSong = skill(2264, 'Raid Song', 1, 'song_of_earth', { pDefMul: 1.25 }, 'party');
preparationSong.fetchBuffTime = () => 120000;
const preparationProvider = actor('RaidBuffer', 21, [preparationSong, preparationShield]);
assert.strictEqual(
    BotSupportPlanner.nextPartyAction(
        [{ actor: preparationTarget, leader: true }],
        [preparationProvider],
        { partyMusicLast: true }
    ).skill,
    preparationShield,
    'raid preparation must finish individual buffs before short party music'
);

[
    { id: 264, name: 'Song of Earth', key: 'song_of_earth', stats: { pDefMul: 1.25 } },
    { id: 271, name: 'Dance of Warrior', key: 'dance_of_warrior', stats: { pAtkMul: 1.12 } }
].forEach(({ id, name, key, stats }) => {
    const songOrDance = skill(id, name, 1, key, stats, 'party');
    songOrDance.fetchBuffTime = () => 120000;
    const musicProvider = actor('ArlenDawn', 21, [songOrDance]);
    const musicAction = { provider: musicProvider, target, skill: songOrDance };
    assert.strictEqual(
        BotSupportPlanner.isUrgentPartyMusicRefresh(musicAction),
        true,
        `${name} without an active effect must be eligible for an urgent party refresh`
    );
    assert.strictEqual(
        FollowingState.canRefreshPartyMusicDuringCombat(
            musicProvider,
            musicAction,
            { type: 'npc', targetId: target.fetchId() },
            null,
            { hpRatio: 1 },
            { hpRatio: 1 },
            false
        ),
        true,
        `${name} must be allowed to refresh during ordinary PvE pressure`
    );
    EffectStore.apply(target, { key, id, level: 1, type: 'buff', stats, durationMs: 120000 });
    assert.strictEqual(
        BotSupportPlanner.needsSkill(target, songOrDance),
        false,
        `a freshly landed two-minute ${name} must not be recast immediately`
    );
    assert.strictEqual(
        BotSupportPlanner.isUrgentPartyMusicRefresh(musicAction),
        false,
        `a freshly landed two-minute ${name} must not enter the urgent refresh path`
    );
    EffectStore.remove(target, key);
    assert.strictEqual(
        FollowingState.canRefreshPartyMusicDuringCombat(
            musicProvider,
            musicAction,
            { type: 'player', targetId: target.fetchId() },
            null,
            { hpRatio: 1 },
            { hpRatio: 1 },
            false
        ),
        false,
        `${name} must not interrupt a player threat`
    );
    assert.strictEqual(
        FollowingState.canRefreshPartyMusicDuringCombat(
            musicProvider,
            musicAction,
            { type: 'npc', targetId: target.fetchId() },
            null,
            { hpRatio: 0.69 },
            { hpRatio: 1 },
            false
        ),
        false,
        `${name} must wait when the provider is below the safe HP threshold`
    );
    assert.strictEqual(
        FollowingState.canRefreshPartyMusicDuringCombat(
            musicProvider,
            musicAction,
            { type: 'npc', targetId: target.fetchId() },
            { phase: 'combat' },
            { hpRatio: 1 },
            { hpRatio: 1 },
            false
        ),
        false,
        `${name} must not interrupt a player-led raid`
    );
});

const musicOverlapTarget = actor('MusicOverlapTarget', 4);
const songOfWarding = skill(267, 'Song of Warding', 1, 'song_of_warding', { mDefMul: 1.3 }, 'party');
songOfWarding.fetchBuffTime = () => 120000;
EffectStore.apply(musicOverlapTarget, {
    key: 'chant_of_fire',
    id: 1006,
    level: 1,
    type: 'buff',
    stats: { mDefMul: 1.3 },
    durationMs: 1200000
});
assert.strictEqual(
    BotSupportPlanner.needsSkill(musicOverlapTarget, songOfWarding),
    true,
    'an unrelated mDef buff must not suppress Song of Warding refresh'
);
EffectStore.apply(musicOverlapTarget, {
    key: 'song_of_warding',
    id: 267,
    level: 1,
    type: 'buff',
    stats: { mDefMul: 1.3 },
    durationMs: 120000
});
assert.strictEqual(
    BotSupportPlanner.needsSkill(musicOverlapTarget, songOfWarding),
    false,
    'the matching Song of Warding effect must suppress an immediate refresh'
);

const danceOverlapTarget = actor('DanceOverlapTarget', 4);
const danceOfFire = skill(274, 'Dance of Fire', 1, 'dance_of_fire', { pCritDamageMul: 1.5 }, 'party');
danceOfFire.fetchBuffTime = () => 120000;
EffectStore.apply(danceOverlapTarget, {
    key: 'chant_of_rage',
    id: 1253,
    level: 1,
    type: 'buff',
    stats: { pCritDamageMul: 1.5 },
    durationMs: 1200000
});
assert.strictEqual(
    BotSupportPlanner.needsSkill(danceOverlapTarget, danceOfFire),
    true,
    'an unrelated pCritDamage buff must not suppress Dance of Fire refresh'
);
EffectStore.apply(danceOverlapTarget, {
    key: 'dance_of_fire',
    id: 274,
    level: 1,
    type: 'buff',
    stats: { pCritDamageMul: 1.5 },
    durationMs: 120000
});
assert.strictEqual(
    BotSupportPlanner.needsSkill(danceOverlapTarget, danceOfFire),
    false,
    'the matching Dance of Fire effect must suppress an immediate refresh'
);

const policyProvider = actor('PolicyProvider', 25, [shieldOne, empower]);
policyProvider.session = { actor: policyProvider };
HotBotPolicyOverlay.set(policyProvider.session, {
    // This is a legacy persisted allow-list. It must not make support
    // rotation exclusive after the policy semantics changed to deny-only.
    buffPolicy: { allowed: ['shield'], excluded: [] }
}, { ownerId: 1 });
assert.strictEqual(BotSupportPlanner.supportSkills(policyProvider).length, 2, 'allowing one buff must not disable the other useful party buffs');
HotBotPolicyOverlay.clear(policyProvider.session, 'test_reset');

assert.deepStrictEqual(
    BotSupportPlanner.supportSkills(actor('ChantBuffer', 49, [chantOfLife])),
    [],
    'a short heal-over-time effect must not enter the persistent party-buff planner'
);
assert.deepStrictEqual(
    BotSupportPlanner.supportSkills(actor('EvaBuffer', 15, [kissOfEva])),
    [],
    'Kiss of Eva must not enter the ordinary party-buff planner'
);

target.activeBuffs = { shield: Date.now() + (10 * 60 * 1000) };
assert.strictEqual(
    BotSupportPlanner.needsSkill(target, shieldOne),
    true,
    'a legacy UI marker without a structured effect must not block a rebuff'
);

EffectStore.apply(target, { key: 'shield', id: 1040, level: 2, type: 'buff', durationMs: 10 * 60 * 1000 });
assert.strictEqual(
    BotSupportPlanner.needsSkill(target, shieldOne),
    false,
    'a legacy structured newbie Shield without stats must still block a lower-level recast'
);
EffectStore.remove(target, 'shield');

EffectStore.apply(target, { key: 'legacy_mental_shield', id: 1035, level: 1, type: 'buff', durationMs: 10 * 60 * 1000 });
const mentalShield = skill(1035, 'Mental Shield', 1, 'mental_shield', { rootResist: 20, sleepResist: 20, mentalResist: 20 });
assert.strictEqual(
    BotSupportPlanner.needsSkill(target, mentalShield),
    false,
    'an active buff with the same native skill id must block duplicate support casts even when its legacy key differs'
);
EffectStore.remove(target, 'legacy_mental_shield');

EffectStore.apply(target, { key: 'shield', id: 1040, level: 1, type: 'buff', stats: { pDefMul: 1.08 }, durationMs: 10 * 60 * 1000 });
assert.strictEqual(BotSupportPlanner.needsSkill(target, shieldOne), false, 'do not overwrite an equal-level active buff');
assert.strictEqual(BotSupportPlanner.needsSkill(target, soulShieldTwo), true, 'upgrade an active defensive buff when the party has a higher level');

EffectStore.apply(target, { key: 'shield', id: 1040, level: 3, type: 'buff', stats: { pDefMul: 1.2 }, durationMs: 10 * 60 * 1000 });
const rejectedDowngrade = EffectStore.apply(target, { key: 'shield', id: 1040, level: 1, type: 'buff', stats: { pDefMul: 1.08 }, durationMs: 10 * 60 * 1000 });
assert.strictEqual(rejectedDowngrade, null, 'runtime effect storage must report a lower-level buff as rejected');
assert.strictEqual(EffectStore.list(target).find((effect) => effect.key === 'shield').level, 3, 'a rejected lower-level buff must not replace the active stronger level');
EffectStore.remove(target, 'shield');

let action = BotSupportPlanner.nextAction(mage, [{ actor: target, leader: true }], [shaman, mage]);
assert.strictEqual(action, null, 'a non-orc caster should defer an equivalent upgrade to the shaman');
action = BotSupportPlanner.nextAction(shaman, [{ actor: target, leader: true }], [shaman, mage]);
assert.strictEqual(action.skill.fetchSelfId(), 1010, 'the shaman should take the defensive-buff upgrade first');

EffectStore.remove(target, 'shield');
const request = BotSupportPlanner.rebuffRequest(target, [mage, shaman]);
assert.strictEqual(request.provider, shaman, 'expired buffs should ask the highest-priority party provider first');
assert.strictEqual(request.effect, 'soul_shield');

const sharedShield = skill(2040, 'Shared Shield', 2, 'shield', { pDefMul: 1.12 });
const lowManaMage = actor('LowManaMage', 25, [sharedShield], 30);
const highManaMage = actor('HighManaMage', 25, [sharedShield], 80);
const unbuffedTarget = actor('Unbuffed', 0);
assert.strictEqual(
    BotSupportPlanner.nextAction(lowManaMage, [{ actor: unbuffedTarget, leader: true }], [lowManaMage, highManaMage]),
    null,
    'only the higher-MP owner should cast an identical missing buff'
);
action = BotSupportPlanner.nextAction(highManaMage, [{ actor: unbuffedTarget, leader: true }], [lowManaMage, highManaMage]);
assert.strictEqual(action.skill.fetchSelfId(), 2040, 'the higher-MP owner should cast the shared buff');
BotSupportPlanner.reserve(action);
assert.strictEqual(
    BotSupportPlanner.nextAction(highManaMage, [{ actor: unbuffedTarget, leader: true }], [lowManaMage, highManaMage]),
    null,
    'the same effect should stay reserved until the first caster finishes'
);

const partyShield = skill(3040, 'Party Shield', 1, 'party_shield', { pDefMul: 1.08 }, 'party');
const partyCaster = actor('PartyCaster', 25, [partyShield], 40);
const singleCaster = actor('SingleCaster', 25, [sharedShield], 100);
const partyTarget = actor('PartyTarget', 0);
assert.strictEqual(
    BotSupportPlanner.nextAction(singleCaster, [{ actor: partyTarget, leader: true }], [singleCaster, partyCaster]),
    null,
    'a mass buff should take priority over an individual buff in the same support pass'
);
action = BotSupportPlanner.nextAction(partyCaster, [{ actor: partyTarget, leader: true }], [singleCaster, partyCaster]);
assert.strictEqual(action.skill.fetchSelfId(), 3040, 'the mass buff provider should be selected first');

EffectStore.apply(partyTarget, { key: 'party_shield', id: 3040, level: 1, type: 'buff', stats: { pDefMul: 1.08 }, durationMs: 10 * 60 * 1000 });
const newPartyMember = actor('NewPartyMember', 0);
action = BotSupportPlanner.nextAction(
    partyCaster,
    [{ actor: partyTarget, leader: true }, { actor: newPartyMember, leader: false }],
    [partyCaster]
);
assert.strictEqual(action.target, newPartyMember, 'a newly added unbuffed member should start the next party-buff pass');

const might = skill(1068, 'Might', 2, 'might', { pAtkMul: 1.12 });
const concentration = skill(1078, 'Concentration', 3, 'concentration', { cancelAdd: -36 });
const berserkerSpirit = skill(1062, 'Berserker Spirit', 2, 'berserker_spirit', { pAtkMul: 1.08, pDefMul: 0.92 });
const blessShield = skill(1243, 'Bless Shield', 1, 'bless_shield', { rShldMul: 1.05 });
const roleMage = actor('RoleMage', 25);
const roleArcher = actor('RoleArcher', 9);
const roleTank = actor('RoleTank', 4);
assert.strictEqual(BotSupportPlanner.isUsefulForTarget(roleMage, might), false, 'Might should not be assigned to a mage');
assert.strictEqual(BotSupportPlanner.isUsefulForTarget(roleArcher, might), true, 'Might should be assigned to an archer');
assert.strictEqual(BotSupportPlanner.isUsefulForTarget(roleArcher, concentration), false, 'Concentration should not be assigned to a physical fighter');
assert.strictEqual(BotSupportPlanner.isUsefulForTarget(roleMage, concentration), true, 'Concentration should be assigned to a caster');
assert.strictEqual(BotSupportPlanner.isUsefulForTarget(roleTank, berserkerSpirit), false, 'Berserker Spirit should not lower a tank\'s defences');
assert.strictEqual(BotSupportPlanner.isUsefulForTarget(roleMage, berserkerSpirit), false, 'Berserker Spirit should not be assigned to a caster');
assert.strictEqual(BotSupportPlanner.isUsefulForTarget(roleArcher, berserkerSpirit), true, 'Berserker Spirit should be assigned to a damage dealer');
assert.strictEqual(BotSupportPlanner.isUsefulForTarget(roleMage, blessShield), true, 'defensive shield buffs should remain available to casters');
const physicalBuffer = actor('PhysicalBuffer', 49, [might]);
action = BotSupportPlanner.nextAction(physicalBuffer, [
    { actor: roleMage, leader: true },
    { actor: roleArcher, leader: false }
], [physicalBuffer]);
assert.strictEqual(action.target, roleArcher, 'the next individual physical buff should skip the mage and target the archer');
assert.strictEqual(action.skill.fetchSelfId(), 1068, 'the physical buff should be chosen for the physical target');
assert.strictEqual(BotSupportPlanner.isUsefulForTarget(roleMage, partyShield), true, 'party buffs should remain available to every party role');

const fullPackageBuffer = actor('FullPackageBuffer', 49, [might, concentration]);
const packageArcher = actor('PackageArcher', 9);
const packageMage = actor('PackageMage', 25);
action = BotSupportPlanner.nextAction(fullPackageBuffer, [
    { actor: packageArcher, leader: true },
    { actor: packageMage, leader: false }
], [fullPackageBuffer]);
assert.strictEqual(action.skill.fetchSelfId(), 1068, 'an autonomous buffer should start its full package with the first eligible member');
EffectStore.apply(packageArcher, { key: 'might', id: 1068, level: 2, type: 'buff', stats: { pAtkMul: 1.12 }, durationMs: 10 * 60 * 1000 });
action = BotSupportPlanner.nextAction(fullPackageBuffer, [
    { actor: packageArcher, leader: true },
    { actor: packageMage, leader: false }
], [fullPackageBuffer]);
assert.strictEqual(action.skill.fetchSelfId(), 1078, 'after a successful cast, the autonomous buffer should advance to the next needed party buff without another request');
assert.strictEqual(action.target, packageMage, 'the next planned buff should target its eligible party member');

const capacitySkills = Array.from({ length: 21 }, (_, index) => (
    skill(5000 + index, `Capacity Buff ${index}`, 1, `capacity_buff_${index}`, {})
));
const capacityProvider = actor('CapacityBuffer', 49, capacitySkills);
const capacityTarget = actor('CapacityTarget', 0);
for (let index = 0; index < 20; index += 1) {
    EffectStore.apply(capacityTarget, {
        key: `capacity_buff_${index}`,
        id: 6000 + index,
        level: 1,
        type: 'buff',
        durationMs: 10 * 60 * 1000
    });
}
assert.strictEqual(
    BotSupportPlanner.nextAction(capacityProvider, [{ actor: capacityTarget, leader: true }], [capacityProvider]),
    null,
    'a full buff bar must not request a new unrelated buff that would evict an older one'
);
assert.strictEqual(
    BotSupportPlanner.hasPendingAction([{ actor: capacityTarget, leader: true }], [capacityProvider]),
    false,
    'a full buff bar must not keep party pulling paused through an impossible support action'
);
EffectStore.remove(capacityTarget, 'capacity_buff_19');
assert.ok(
    BotSupportPlanner.nextAction(capacityProvider, [{ actor: capacityTarget, leader: true }], [capacityProvider]),
    'a missing buff should still be planned when a real buff slot is available'
);

const refreshingCapacitySkill = skill(5100, 'Refreshing Capacity Buff', 1, 'refreshing_capacity_buff', {});
refreshingCapacitySkill.fetchBuffTime = () => 120000;
const refreshingCapacityProvider = actor('RefreshingCapacityBuffer', 49, [refreshingCapacitySkill]);
const refreshingCapacityTarget = actor('RefreshingCapacityTarget', 0);
for (let index = 0; index < 19; index += 1) {
    EffectStore.apply(refreshingCapacityTarget, {
        key: `refresh_filler_${index}`,
        id: 6100 + index,
        level: 1,
        type: 'buff',
        durationMs: 10 * 60 * 1000
    });
}
EffectStore.apply(refreshingCapacityTarget, {
    key: 'refreshing_capacity_buff',
    id: 5100,
    level: 1,
    type: 'buff',
    durationMs: 1000
});
assert.strictEqual(
    BotSupportPlanner.nextAction(refreshingCapacityProvider, [{ actor: refreshingCapacityTarget, leader: true }], [refreshingCapacityProvider])?.skill.fetchSelfId(),
    5100,
    'a nearly expired existing buff should still refresh at a full buff capacity'
);

const auraCapacitySkill = {
    ...skill(5200, 'Capacity Party Aura', 1, 'capacity_party_aura', {}, 'party'),
    fetchDistance: () => -1,
    fetchSemantic: () => ({ effectType: 'buff', effect: 'capacity_party_aura', stats: {}, target: 'party', radius: 1000 })
};
const auraCapacityProvider = actor('AuraCapacityBuffer', 21, [auraCapacitySkill]);
const fullAuraMember = actor('FullAuraMember', 0);
const freeAuraMember = actor('FreeAuraMember', 0);
for (let index = 0; index < 20; index += 1) {
    EffectStore.apply(fullAuraMember, {
        key: `aura_full_filler_${index}`,
        id: 6200 + index,
        level: 1,
        type: 'buff',
        durationMs: 10 * 60 * 1000
    });
}
for (let index = 0; index < 19; index += 1) {
    EffectStore.apply(freeAuraMember, {
        key: `aura_free_filler_${index}`,
        id: 6300 + index,
        level: 1,
        type: 'buff',
        durationMs: 10 * 60 * 1000
    });
}
assert.strictEqual(
    BotSupportPlanner.nextAction(auraCapacityProvider, [
        { actor: fullAuraMember, leader: true },
        { actor: freeAuraMember, leader: false }
    ], [auraCapacityProvider]),
    null,
    'a party aura must wait when any in-range member would be evicted by the cast'
);
EffectStore.remove(fullAuraMember, 'aura_full_filler_19');
assert.strictEqual(
    BotSupportPlanner.nextAction(auraCapacityProvider, [
        { actor: fullAuraMember, leader: true },
        { actor: freeAuraMember, leader: false }
    ], [auraCapacityProvider])?.skill.fetchSelfId(),
    5200,
    'a party aura should resume when every recipient has capacity'
);

const pullPriorityBuffer = actor('PullPriorityBuffer', 49, [sharedShield]);
const ordinaryLeader = actor('OrdinaryLeader', 0);
const designatedPuller = actor('DesignatedPuller', 4);
action = BotSupportPlanner.nextAction(pullPriorityBuffer, [
    { actor: ordinaryLeader, leader: true },
    { actor: designatedPuller, leader: false, puller: true }
], [pullPriorityBuffer]);
assert.strictEqual(action.target, designatedPuller, 'a designated puller should receive missing individual buffs before the party leader');
assert.strictEqual(
    BotSupportPlanner.hasPendingAction([{ actor: designatedPuller, puller: true }], [pullPriorityBuffer]),
    true,
    'party pull should wait while a support action remains for its designated puller'
);

const exhaustedPullBuffer = actor('ExhaustedPullBuffer', 49, [sharedShield], 30, 100);
const exhaustedPuller = actor('ExhaustedPuller', 4);
assert.strictEqual(
    BotSupportPlanner.hasPendingAction([{ actor: exhaustedPuller, puller: true }], [exhaustedPullBuffer]),
    false,
    'party pull should not wait forever for a buff the provider will decline below its support MP reserve'
);

const silencedPullBuffer = actor('SilencedPullBuffer', 49, [sharedShield]);
const silencedPuller = actor('SilencedPuller', 4);
EffectStore.apply(silencedPullBuffer, { key: 'silence', id: 116, type: 'debuff', durationMs: 30000 });
assert.strictEqual(
    BotSupportPlanner.hasPendingAction([{ actor: silencedPuller, puller: true }], [silencedPullBuffer]),
    false,
    'party pull should not wait for a support cast while its only provider is silenced'
);

const travellingPullBuffer = actor('TravellingPullBuffer', 49, [sharedShield], 100, 100, true);
const travellingPuller = actor('TravellingPuller', 4);
assert.strictEqual(
    BotSupportPlanner.hasPendingAction([{ actor: travellingPuller, puller: true }], [travellingPullBuffer]),
    false,
    'party pull should not wait for a buff while its provider is still moving and cannot cast it'
);

const queuedSupportSession = {};
const queuedSupportTarget = actor('QueuedSupportTarget', 4);
const queuedSupportBuffer = actor('QueuedSupportBuffer', 49, [sharedShield]);
queuedSupportBuffer.session = queuedSupportSession;
action = BotSupportPlanner.nextAction(queuedSupportBuffer, [{ actor: queuedSupportTarget, leader: true }], [queuedSupportBuffer]);
assert.strictEqual(BotSupportPlanner.queueSupportCast(queuedSupportSession, action), true, 'support selection should queue the intended native cast');
assert.strictEqual(queuedSupportTarget.supportReservations, undefined, 'a queued movement/action must not masquerade as an accepted support cast');
queuedSupportBuffer.state.fetchTowards = () => true;
assert.strictEqual(
    BotSupportPlanner.hasPendingAction([{ actor: queuedSupportTarget, puller: true }], [queuedSupportBuffer]),
    true,
    'party pull should keep waiting while a selected support cast is walking into range'
);
queuedSupportBuffer.state.fetchTowards = () => false;
assert.strictEqual(BotSupportPlanner.beginSupportCast(queuedSupportSession, queuedSupportBuffer, queuedSupportTarget, action.skill), true, 'the reservation should begin only when the native cast starts');
assert(queuedSupportTarget.supportReservations, 'an accepted cast should reserve its target effect');
queuedSupportSession.currentTargetId = queuedSupportTarget.fetchId();
assert.strictEqual(BotSupportPlanner.finishSupportCast(queuedSupportSession, queuedSupportBuffer, action.skill), true, 'support cast completion should clear its lifecycle marker');
assert.strictEqual(queuedSupportSession.currentTargetId, undefined, 'a completed support cast must not leave a stale combat target behind');
assert.strictEqual(BotSupportPlanner.queueSupportCast(queuedSupportSession, action), true, 'a subsequent support cast should be queued normally');
assert.strictEqual(
    BotSupportPlanner.cancelPendingSupportCast(queuedSupportSession, queuedSupportBuffer, queuedSupportTarget, partyShield),
    false,
    'an unrelated rejected skill must not clear a queued support cast'
);
assert(queuedSupportSession.pendingSupportCast, 'an unrelated rejection should leave the selected support cast intact');
assert.strictEqual(
    BotSupportPlanner.cancelPendingSupportCast(queuedSupportSession, queuedSupportBuffer, queuedSupportTarget, action.skill),
    true,
    'a native rejection of the queued support skill must release its pending marker immediately'
);
assert.strictEqual(queuedSupportSession.pendingSupportCast, undefined, 'a rejected queued support cast must not pause party pulling until timeout');
assert.strictEqual(BotSupportPlanner.queueSupportCast(queuedSupportSession, action), true, 'a later retry should queue the support cast again');
assert.strictEqual(BotSupportPlanner.beginSupportCast(queuedSupportSession, queuedSupportBuffer, queuedSupportTarget, action.skill), true, 'the subsequent cast should enter its active lifecycle');
queuedSupportSession.currentTargetId = queuedSupportTarget.fetchId();
assert.strictEqual(BotSupportPlanner.cancelSupportCast(queuedSupportSession, queuedSupportBuffer), true, 'an interrupted support cast should be cancellable');
assert.strictEqual(queuedSupportSession.currentTargetId, undefined, 'a cancelled support cast must also clear its stale target');

const auraSkill = {
    ...partyShield,
    fetchDistance: () => -1,
    fetchSemantic: () => ({ effectType: 'buff', effect: 'party_shield', stats: { pDefMul: 1.08 }, target: 'party', radius: 1000 })
};
const auraBuffer = actor('AuraBuffer', 49, [auraSkill]);
auraBuffer.fetchLocX = () => 0;
auraBuffer.fetchLocY = () => 0;
const distantAuraPuller = actor('DistantAuraPuller', 4);
distantAuraPuller.fetchLocX = () => 1200;
distantAuraPuller.fetchLocY = () => 0;
assert.strictEqual(
    BotSupportPlanner.partyAuraCanReach(auraBuffer, distantAuraPuller, auraSkill),
    false,
    'a caster-centred party aura must not claim a puller beyond its native effect radius'
);
assert.strictEqual(
    BotSupportPlanner.hasPendingAction([{ actor: distantAuraPuller, puller: true }], [auraBuffer]),
    false,
    'a distant puller must not be frozen in approach for an aura that cannot reach it'
);
const auraSession = {};
auraBuffer.session = auraSession;
BotSupportPlanner.queueSupportCast(auraSession, { provider: auraBuffer, target: distantAuraPuller, skill: auraSkill });
assert.strictEqual(
    BotSupportPlanner.cancelPendingSupportCast(auraSession, auraBuffer, auraBuffer, auraSkill, 'reuse'),
    true,
    'a rejected caster-centred aura must clear the logical recipient reservation'
);

const cooldownBuffer = actor('CooldownBuffer', 49, [sharedShield]);
cooldownBuffer.canUseSkill = () => false;
assert.strictEqual(
    BotSupportPlanner.hasPendingAction([{ actor: actor('CooldownTarget', 4), puller: true }], [cooldownBuffer]),
    false,
    'a support skill on native reuse must not pause pulling or produce retry spam'
);

assert.strictEqual(BotSupportPlanner.situationalBuffUseful('holy_weapon', { undead: false }), false, 'Holy Weapon should stay out of a living-mob field package');
assert.strictEqual(BotSupportPlanner.situationalBuffUseful('holy_weapon', { undead: true }), true, 'Holy Weapon should enter an undead encounter package');
assert.strictEqual(BotSupportPlanner.situationalBuffUseful('resist_poison', { poison: true }), true, 'Resist Poison should enter a poison encounter package');
assert.strictEqual(BotSupportPlanner.situationalBuffUseful('decrease_weight', {}), false, 'Decrease Weight should remain on-demand without authoritative load pressure');

const originalNpcWorld = World.npc;
const originalFetchNpcsInRadius = World.fetchNpcsInRadius;
const holyWeapon = skill(1043, 'Holy Weapon', 1, 'holy_weapon', { holyAttack: 20 });
const holyBuffer = actor('HolyBuffer', 17, [holyWeapon]);
holyBuffer.fetchLocX = () => 0;
holyBuffer.fetchLocY = () => 0;
const holyTarget = actor('HolyTarget', 0);
holyTarget.fetchLocX = () => 10;
holyTarget.fetchLocY = () => 0;
const corruptedKnight = {
    fetchId: () => 9001,
    fetchName: () => 'Corrupted Knight',
    fetchAttackable: () => true,
    fetchUndead: () => true,
    fetchDestId: () => holyTarget.fetchId(),
    fetchLocX: () => 50,
    fetchLocY: () => 0,
    isDead: () => false,
    skillset: { fetchSkills: () => [] }
};
World.npc = { grid: {}, spawns: [corruptedKnight] };
World.fetchNpcsInRadius = () => [corruptedKnight];
action = BotSupportPlanner.nextAction(holyBuffer, [{ actor: holyTarget, leader: true }], [holyBuffer]);
assert.strictEqual(action?.skill.fetchSelfId(), 1043, 'authoritative undead metadata must enable Holy Weapon even when the NPC name has no undead token');

const positionlessTarget = actor('PositionlessTarget', 0);
positionlessTarget.fetchLocX = () => 20;
positionlessTarget.fetchLocY = () => 0;
const positionlessUndead = {
    fetchId: () => 9002,
    fetchName: () => 'Positionless Undead',
    fetchAttackable: () => true,
    fetchUndead: () => true,
    fetchDestId: () => 0,
    isDead: () => false,
    skillset: { fetchSkills: () => [] }
};
World.fetchNpcsInRadius = () => [positionlessUndead];
action = BotSupportPlanner.nextAction(holyBuffer, [{ actor: positionlessTarget, leader: true }], [holyBuffer]);
assert.strictEqual(action, null, 'an NPC without position accessors must not be treated as adjacent to the party');

const cachedTarget = actor('CachedTarget', 0);
cachedTarget.fetchLocX = () => 30;
cachedTarget.fetchLocY = () => 0;
let encounterScans = 0;
World.fetchNpcsInRadius = () => {
    encounterScans += 1;
    return [corruptedKnight];
};
BotSupportPlanner.nextAction(holyBuffer, [{ actor: cachedTarget, leader: true }], [holyBuffer]);
BotSupportPlanner.nextAction(holyBuffer, [{ actor: cachedTarget, leader: true }], [holyBuffer]);
assert.strictEqual(encounterScans, 1, 'companion planning passes must reuse the same short-lived party encounter scan');

const sharedPlanTarget = actor('SharedPlanTarget', 0);
const sharedPlanSkill = skill(99001, 'Shared Plan Shield', 1, 'shared_plan_shield', { pDefMul: 1.05 });
let sharedPlanSkillScans = 0;
const lowerManaProvider = actor('LowerManaProvider', 25, [sharedPlanSkill], 80, 100);
const selectedProvider = actor('SelectedProvider', 25, [sharedPlanSkill], 100, 100);
lowerManaProvider.skillset.fetchSkills = () => {
    sharedPlanSkillScans += 1;
    return [sharedPlanSkill];
};
selectedProvider.skillset.fetchSkills = () => {
    sharedPlanSkillScans += 1;
    return [sharedPlanSkill];
};
assert.strictEqual(
    BotSupportPlanner.nextAction(
        lowerManaProvider,
        [{ actor: sharedPlanTarget, leader: true }],
        [lowerManaProvider, selectedProvider]
    ),
    null,
    'a companion that does not own the shared party action must keep its action slot free'
);
const sharedPlanScansAfterFirstCompanion = sharedPlanSkillScans;
assert.strictEqual(
    BotSupportPlanner.nextAction(
        selectedProvider,
        [{ actor: sharedPlanTarget, leader: true }],
        [lowerManaProvider, selectedProvider]
    )?.provider,
    selectedProvider,
    'the selected provider must receive the same shared party action'
);
assert.strictEqual(
    sharedPlanSkillScans,
    sharedPlanScansAfterFirstCompanion,
    'companions in one party planning window must not rebuild the same support skill matrix'
);

const snapshotSkill = skill(99002, 'Snapshot Shield', 1, 'snapshot_shield', { pDefMul: 1.04 });
const snapshotProviderA = actor('SnapshotProviderA', 25, [snapshotSkill], 90, 100);
const snapshotProviderB = actor('SnapshotProviderB', 25, [snapshotSkill], 100, 100);
const snapshotMembers = [
    { actor: actor('SnapshotLeader', 0), leader: true },
    { actor: actor('SnapshotMemberA', 0) },
    { actor: actor('SnapshotMemberB', 0) }
];
const originalEffectList = EffectStore.list;
const effectListCalls = new Map();
EffectStore.list = (targetActor, ...args) => {
    effectListCalls.set(targetActor, (effectListCalls.get(targetActor) || 0) + 1);
    return originalEffectList(targetActor, ...args);
};
try {
    BotSupportPlanner.nextAction(
        snapshotProviderB,
        snapshotMembers,
        [snapshotProviderA, snapshotProviderB]
    );
} finally {
    EffectStore.list = originalEffectList;
}
assert.ok(
    [...effectListCalls.values()].every((calls) => calls === 1),
    'one support matrix build must snapshot each actor effect list only once'
);
World.npc = originalNpcWorld;
World.fetchNpcsInRadius = originalFetchNpcsInRadius;

// Item-consuming Lv 78 Spirit-Ore buffs must not deadlock pulling or occupy
// CoV stack slots when the caster lacks Spirit Ore (3031).
const spiritOreBuff = (id, name, effect, count, targetKind = 'friendly') => ({
    ...skill(id, name, 1, effect, { pAtkMul: 1.1 }, targetKind),
    fetchItemConsumeId: () => 3031,
    fetchItemConsumeCount: () => count,
    fetchSemantic: () => ({
        effectType: 'buff',
        effect,
        stats: { pAtkMul: 1.1 },
        target: targetKind,
        stackFamily: 'CoV',
        stackOrder: 1,
        radius: targetKind === 'party' ? 1000 : 0
    })
});
const pofSkill = spiritOreBuff(1356, 'Prophecy of Fire', 'prophecy_of_fire', 5);
const powindSkill = spiritOreBuff(1357, 'Prophecy of Wind', 'prophecy_of_wind', 5);
const covSkill = spiritOreBuff(1363, 'Chant of Victory', 'chant_of_victory', 40, 'party');
let hierophantOre = 0;
const hierophantBag = {
    inventoryRevision: 1,
    fetchItemFromSelfId: (itemId) => (itemId === 3031 && hierophantOre > 0 ? { fetchAmount: () => hierophantOre } : null)
};
const oreHierophant = { ...actor('OreHierophant', 98, [pofSkill]), backpack: hierophantBag };
const oreDoomcryer = {
    ...actor('OreDoomcryer', 116, [covSkill]),
    backpack: { inventoryRevision: 1, fetchItemFromSelfId: () => null }
};
const oreTarget = actor('OrePuller', 90);
assert.strictEqual(
    BotSupportPlanner.nextAction(oreHierophant, [{ actor: oreTarget, puller: true }], [oreHierophant]),
    null,
    'Hierophant without Spirit Ore must skip Prophecy of Fire instead of looping failed casts'
);
assert.strictEqual(
    BotSupportPlanner.hasPendingAction([{ actor: oreTarget, puller: true }], [oreHierophant, oreDoomcryer]),
    false,
    'missing Spirit Ore for Prophecies and Chant of Victory must not deadlock party pulling or raid prep'
);
const oreShillienSaint = {
    ...actor('OreShillienSaint', 112, [powindSkill]),
    backpack: { inventoryRevision: 1, fetchItemFromSelfId: (itemId) => (itemId === 3031 ? { fetchAmount: () => 5 } : null) }
};
assert.strictEqual(
    BotSupportPlanner.nextPartyAction([{ actor: oreTarget, puller: true }], [oreHierophant, oreShillienSaint])?.provider,
    oreShillienSaint,
    'an uncastable Prophecy without Spirit Ore must not block another provider with Spirit Ore from supplying CoV'
);
hierophantOre = 5;
hierophantBag.inventoryRevision += 1;
assert.strictEqual(
    BotSupportPlanner.nextAction(oreHierophant, [{ actor: oreTarget, puller: true }], [oreHierophant])?.skill,
    pofSkill,
    'positive control: Hierophant with 5 Spirit Ore plans Prophecy of Fire normally'
);
assert.strictEqual(
    BotSupportPlanner.hasPendingAction([{ actor: oreTarget, puller: true }], [oreHierophant]),
    true,
    'positive control: Hierophant with 5 Spirit Ore keeps pending support action active until cast'
);

// 3rd-class party and ally auras carry distance: 40 in active.json (not -1),
// yet SkillExec always casts party/ally skills caster-centred within radius.
const DataCache = invoke('GameServer/DataCache');
DataCache.init({ validate: false });
const SkillModel = invoke('GameServer/Model/Skill');
const loadNativeSkill = (selfId, level = 1) => {
    const def = DataCache.skills.find((entry) => Number(entry.selfId) === selfId);
    const row = def.levels.find((entry) => Number(entry.level) === level);
    return new SkillModel({ ...utils.crushOb(def), ...row });
};
const songOfEarthReal = loadNativeSkill(264, 1);
const songOfRenewalReal = loadNativeSkill(349, 1);
const eyeOfPaagrioReal = loadNativeSkill(1364, 1);
assert.strictEqual(songOfEarthReal.fetchDistance(), -1, 'positive control: 2nd-class Song of Earth has distance -1');
assert.strictEqual(songOfRenewalReal.fetchDistance(), 40, 'fixture verifies 3rd-class Song of Renewal has distance 40');
assert.strictEqual(eyeOfPaagrioReal.fetchDistance(), 40, 'fixture verifies 3rd-class Eye of Paagrio has distance 40');

const aura3Provider = actor('SwordMuse', 100, [songOfRenewalReal]);
aura3Provider.fetchLocX = () => 0;
aura3Provider.fetchLocY = () => 0;
aura3Provider.fetchLocZ = () => 0;
const aura3Near = actor('NearAlly', 90);
aura3Near.fetchLocX = () => 500;
aura3Near.fetchLocY = () => 0;
aura3Near.fetchLocZ = () => 0;
const aura3Far = actor('FarAlly', 90);
aura3Far.fetchLocX = () => 1200;
aura3Far.fetchLocY = () => 0;
aura3Far.fetchLocZ = () => 0;

for (const skillId of [264, 349, 363, 364, 365, 366, 1362, 1363]) {
    const nativeAura = loadNativeSkill(skillId, 1);
    assert.strictEqual(
        BotSupportPlanner.partyAuraCanReach(aura3Provider, aura3Near, nativeAura),
        true,
        `party aura ${skillId} must reach a member at 500 units inside radius 1000`
    );
    assert.strictEqual(
        BotSupportPlanner.partyAuraCanReach(aura3Provider, aura3Far, nativeAura),
        false,
        `party aura ${skillId} must reject a member at 1200 units outside radius 1000`
    );
}

// Recipient buff-slot overflow protection applies to distance: 40 party auras.
const aura3Full = actor('Full3rdAuraMember', 90);
aura3Full.fetchLocX = () => 200;
aura3Full.fetchLocY = () => 0;
aura3Full.fetchLocZ = () => 0;
for (let index = 0; index < 20; index += 1) {
    EffectStore.apply(aura3Full, {
        key: `aura3_filler_${index}`,
        id: 7200 + index,
        level: 1,
        type: 'buff',
        durationMs: 10 * 60 * 1000
    });
}
assert.strictEqual(
    BotSupportPlanner.nextAction(
        aura3Provider,
        [{ actor: aura3Full, leader: true }, { actor: aura3Near, leader: false }],
        [aura3Provider]
    ),
    null,
    'distance-40 party aura Song of Renewal must wait when an in-range party member is at 20/20 buffs'
);
EffectStore.remove(aura3Full, 'aura3_filler_19');
assert.strictEqual(
    BotSupportPlanner.nextAction(
        aura3Provider,
        [{ actor: aura3Full, leader: true }, { actor: aura3Near, leader: false }],
        [aura3Provider]
    )?.skill.fetchSelfId(),
    349,
    'positive control: Song of Renewal resumes once every in-range recipient has buff capacity'
);

// beginSupportCast and cancelPendingSupportCast clear pendingSupportCast immediately
// when SkillExec executes a distance-40 party or ally aura centred on provider.
const PartyAwareness = invoke('GameServer/Bot/AI/PartyAwareness');
const originalPartyActors = PartyAwareness.partyActors;
const originalLos = invoke('GameServer/Geodata/GeodataEngine').hasLineOfSight;
try {
    PartyAwareness.partyActors = () => [aura3Provider, aura3Near];
    const aura3Session = {};
    aura3Provider.session = aura3Session;
    BotSupportPlanner.queueSupportCast(aura3Session, { provider: aura3Provider, target: aura3Near, skill: songOfRenewalReal });
    assert.strictEqual(
        BotSupportPlanner.beginSupportCast(aura3Session, aura3Provider, aura3Provider, songOfRenewalReal),
        true,
        'distance-40 Song of Renewal cast on provider must match queued party member target'
    );
    assert.strictEqual(aura3Session.pendingSupportCast, undefined, 'beginSupportCast must clear pendingSupportCast immediately');
    assert.strictEqual(aura3Session.activeSupportCast?.targetId, aura3Near.fetchId());
    BotSupportPlanner.queueSupportCast(aura3Session, { provider: aura3Provider, target: aura3Near, skill: songOfRenewalReal });
    assert.strictEqual(
        BotSupportPlanner.cancelPendingSupportCast(aura3Session, aura3Provider, aura3Provider, songOfRenewalReal, 'reuse'),
        true,
        'rejected distance-40 Song of Renewal cast on provider must clear pendingSupportCast'
    );
    assert.strictEqual(aura3Session.pendingSupportCast, undefined);

    BotSupportPlanner.queueSupportCast(aura3Session, { provider: aura3Provider, target: aura3Near, skill: eyeOfPaagrioReal });
    assert.strictEqual(
        BotSupportPlanner.beginSupportCast(aura3Session, aura3Provider, aura3Provider, eyeOfPaagrioReal),
        true,
        'distance-40 Eye of Paagrio ally aura cast on provider must match queued member target'
    );
    assert.strictEqual(aura3Session.pendingSupportCast, undefined);

    // Negative control: targeted single-target buff queued for another member does NOT match provider.
    BotSupportPlanner.queueSupportCast(aura3Session, { provider: aura3Provider, target: aura3Near, skill: shieldOne });
    assert.strictEqual(
        BotSupportPlanner.beginSupportCast(aura3Session, aura3Provider, aura3Provider, shieldOne),
        false,
        'negative control: single-target Shield queued for another member must not match a self cast'
    );
    assert(aura3Session.pendingSupportCast, 'single-target pendingSupportCast remains intact on target mismatch');
    BotSupportPlanner.cancelSupportCast(aura3Session, aura3Provider);

    // castInPlace uses aura radius (1000) rather than distance (40) for 3rd-class party auras.
    invoke('GameServer/Geodata/GeodataEngine').hasLineOfSight = () => true;
    aura3Near.supportReservations = {};
    assert.strictEqual(
        BotSupportPlanner.nextAction(
            aura3Provider,
            [{ actor: aura3Near, leader: true }],
            [aura3Provider],
            { castInPlace: true }
        )?.skill.fetchSelfId(),
        349,
        'castInPlace allows distance-40 Song of Renewal for an ally at 500 units inside radius 1000'
    );
    assert.strictEqual(
        BotSupportPlanner.nextAction(
            aura3Provider,
            [{ actor: aura3Far, leader: true }],
            [aura3Provider],
            { castInPlace: true }
        ),
        null,
        'castInPlace rejects distance-40 Song of Renewal for an ally at 1200 units outside radius 1000'
    );
} finally {
    PartyAwareness.partyActors = originalPartyActors;
    invoke('GameServer/Geodata/GeodataEngine').hasLineOfSight = originalLos;
}

// 3rd-class buff exclusions and role targeting in BotSupportPlanner.
const danceOfShadowReal = loadNativeSkill(366, 1);
const touchOfLifeReal = loadNativeSkill(341, 1);
const danceOfSirenReal = loadNativeSkill(365, 1);
const prophecyOfWaterReal = loadNativeSkill(1355, 1);
const prophecyOfFireReal = loadNativeSkill(1356, 1);
const prophecyOfWindReal = loadNativeSkill(1357, 1);
const spectralDancerActor = actor('SpectralDancer3rd', 107, [danceOfShadowReal, danceOfSirenReal]);
spectralDancerActor.backpack = { fetchTotalWeaponKind: () => 'Weapon.Dual' };
const phoenixTankActor = actor('PhoenixTank3rd', 90, [touchOfLifeReal]);
const archmageActor = actor('Archmage3rd', 94);
const spiritBag = { inventoryRevision: 1, fetchItemFromSelfId: (id) => (id === 3031 ? { fetchAmount: () => 50 } : null) };
const pofHierophant = { ...actor('PofHierophant', 98, [prophecyOfFireReal]), backpack: spiritBag };
const powEvasSaint = { ...actor('PowEvasSaint', 105, [prophecyOfWaterReal]), backpack: spiritBag };
assert.deepStrictEqual(
    BotSupportPlanner.supportSkills(phoenixTankActor),
    [],
    'Phoenix Knight Touch of Life (1621 HP sacrifice) must not enter pre-pull supportSkills'
);
assert.deepStrictEqual(
    BotSupportPlanner.supportSkills(spectralDancerActor).map((s) => s.fetchSelfId()),
    [365],
    'Dance of Shadow is excluded from supportSkills while Dance of Siren remains available for mages'
);
assert.strictEqual(
    BotSupportPlanner.nextAction(spectralDancerActor, [{ actor: phoenixTankActor, leader: true }], [spectralDancerActor]),
    null,
    'Spectral Dancer must not cast Dance of Shadow or Dance of Siren on a tank-only party'
);
assert.strictEqual(
    BotSupportPlanner.nextAction(spectralDancerActor, [{ actor: archmageActor, leader: true }], [spectralDancerActor])?.skill.fetchSelfId(),
    365,
    'positive control: Spectral Dancer casts Dance of Siren when a mage is in the party'
);
assert.strictEqual(BotSupportPlanner.isUsefulForTarget(archmageActor, prophecyOfFireReal, pofHierophant), false);
assert.strictEqual(BotSupportPlanner.isUsefulForTarget(phoenixTankActor, prophecyOfFireReal, pofHierophant), true);
assert.strictEqual(BotSupportPlanner.isUsefulForTarget(phoenixTankActor, prophecyOfWaterReal, powEvasSaint), false);
assert.strictEqual(BotSupportPlanner.isUsefulForTarget(archmageActor, prophecyOfWaterReal, powEvasSaint), true);
assert.strictEqual(BotSupportPlanner.isUsefulForTarget(archmageActor, prophecyOfWindReal, powEvasSaint), false);
assert.strictEqual(BotSupportPlanner.isUsefulForTarget(phoenixTankActor, prophecyOfWindReal, powEvasSaint), true);
assert.strictEqual(
    BotSupportPlanner.nextAction(pofHierophant, [{ actor: archmageActor, leader: true }, { actor: phoenixTankActor, leader: false }], [pofHierophant])?.target,
    phoenixTankActor,
    'Hierophant skips Archmage and assigns Prophecy of Fire to Phoenix Knight'
);
assert.strictEqual(
    BotSupportPlanner.nextAction(powEvasSaint, [{ actor: phoenixTankActor, leader: true }, { actor: archmageActor, leader: false }], [powEvasSaint])?.target,
    archmageActor,
    'Eva\'s Saint skips Phoenix Knight and assigns Prophecy of Water to Archmage'
);

console.log('Bot support planner checks passed');
