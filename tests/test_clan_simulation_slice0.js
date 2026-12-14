const assert = require('assert');

require('../src/Global');

const DataCache = invoke('GameServer/DataCache');
const BackgroundDropResolver = invoke('GameServer/Bot/Population/BackgroundDropResolver');
const ClanSimulationConfig = invoke('GameServer/Clan/ClanSimulationConfig');
const Contracts = invoke('GameServer/Clan/ClanSimulationContracts');

DataCache.init();

assert.strictEqual(ClanSimulationConfig.founderMinLevel, 20);
assert.strictEqual(ClanSimulationConfig.founderQuorum, 5);
assert.strictEqual(ClanSimulationConfig.maxBotClans, 40);
assert.strictEqual(ClanSimulationConfig.maxBotMemberShare, 0.70);
assert.strictEqual(ClanSimulationConfig.adenaRateExponent, 0);
assert.strictEqual(ClanSimulationConfig.bloodMarkItemId, 1419);
assert.strictEqual(ClanSimulationConfig.bloodMarkSourceNpcId, 12079);
assert.strictEqual(ClanSimulationConfig.catastrophicFailureThreshold, 5);

assert(Contracts.isReasonCode(Contracts.REASON_CODES.FOUNDER_NO_QUORUM));
assert(!Contracts.isReasonCode('not_a_clan_reason'));

const goal = Contracts.normalizeGoal({
    type: 'item',
    target: { itemId: 1419 },
    required: 1,
    progress: 0,
    plan: { kind: 'farm', sourceId: 12079 },
    assignedMemberIds: [12, 11, 12],
    catastrophicFailures: 2,
    status: 'executing',
    reasonCodes: [Contracts.REASON_CODES.PARTY_NOT_READY]
}, 1234);
assert.deepStrictEqual(goal.assignedMemberIds, [11, 12]);
assert.strictEqual(goal.target.itemId, 1419);
assert.strictEqual(goal.plan.kind, 'farm');
assert.strictEqual(goal.createdAt, 1234);

const state = Contracts.normalizeState({
    clanId: 77,
    leaderId: 12,
    level: 4,
    memberIds: [12, 11, 12],
    goal,
    contributionLedgerVersion: 3,
    warehouseRevision: 5
}, 1234);
assert.strictEqual(state.version, Contracts.STATE_VERSION);
assert.strictEqual(state.level, 3);
assert.deepStrictEqual(state.memberIds, [11, 12]);
assert.strictEqual(state.goal.plan.kind, 'farm');

const reward = (DataCache.npcRewards || []).find((entry) => entry.selfId === 12079);
assert(reward, 'Bloody Queen reward entry must be loaded by DataCache');
assert(reward.rewards.some((group) => group.items.some((item) => item.selfId === 1419)),
    'Bloody Queen must have Blood Mark in normal rewards');

const drops = BackgroundDropResolver.rollForFight({
    spot: { npcSelfIds: [12079], avgLevel: 60 },
    killerLevel: 60,
    npcSelfId: 12079,
    rng: () => 0
});
// At rng 0 every reward group drops once; adena is no item. The Queen's Lisvus
// categories: adena, Blood Mark, materials, gear.
const itemGroups = reward.rewards.filter((group) => !group.items.some((item) => item.selfId === 57));
assert.strictEqual(drops.length, itemGroups.length, 'one drop per item group at rng 0');
assert.strictEqual(drops[0].selfId, 1419, 'Bloody Queen reward path must produce the deterministic test drop');
assert.strictEqual(drops[0].name, 'Blood Mark');

// Native ClanGoalPolicy & ClanEquipmentPolicy FFI coercion & key-shape parity.
{
    const GoalPolicy = invoke('GameServer/Clan/ClanGoalPolicy');
    const EquipPolicy = invoke('GameServer/Clan/ClanEquipmentPolicy');
    const offerObj = { sellerId: 7, price: 50000 };
    assert.deepStrictEqual(
        GoalPolicy.planCandidates({ type: 'item' }, { progress: 0, required: 1, warehouse: 0, marketOffer: offerObj }),
        ['market', 'prepare'],
        'truthy object marketOffer must coerce cleanly across native boundary'
    );
    const plan = GoalPolicy.selectExecutionPlan(
        { type: 'item' },
        { progress: 0, required: 1, warehouse: 0, marketOffer: offerObj },
        { timestamp: 12345 }
    );
    assert.strictEqual(plan.kind, 'market');
    assert.strictEqual(plan.reasonCode, 'market_offer_available');
    assert.strictEqual(Object.hasOwn(plan, 'sourceId') && plan.sourceId, null, 'sourceId must remain explicit null');
    assert.strictEqual(Object.hasOwn(plan, 'beneficiaryId') && plan.beneficiaryId, null, 'beneficiaryId must remain explicit null');

    const m1 = { characterId: 101, level: 35, phase: 'cold', stats: { role: 'healer' } };
    const m2 = { characterId: 102, level: 35, phase: 'cold', stats: { role: 'tank' } };
    const mkPlan = (id) => ({ status: 'active', grade: 'd', strategy: 'direct_drop', expectedKills: 20, target: { selfId: id, slot: 7 } });
    const plans = new Map([[101, mkPlan(9001)], [102, mkPlan(9002)]]);
    const freshPick = EquipPolicy.selectTargetMember([m1, m2], plans, null);
    assert.strictEqual(freshPick.member, m2);
    assert.strictEqual(freshPick.rotated, false);
    assert.strictEqual(Object.hasOwn(freshPick, 'previousMemberId') && freshPick.previousMemberId, null);
    const preserved = EquipPolicy.selectTargetMember([m1, m2], plans, { status: 'executing', target: { memberId: 101 } });
    assert.strictEqual(preserved.member, m1, '+30 hysteresis preserves previous beneficiary');
    assert.strictEqual(preserved.preserved, true);

    // Null coercion & edge-case parity across Goal, Simulation, and Contribution policies.
    assert.deepStrictEqual(
        GoalPolicy.planCandidates({ type: 'item' }, { progress: 0, required: null, warehouse: 0 }),
        ['warehouse'],
        'required: null coerces to 0 in progress >= required comparison'
    );
    assert.strictEqual(
        GoalPolicy.operationMembers([
            { characterId: 1, classId: 5, level: 40, phase: 'cold' },
            { characterId: 2, classId: 16, level: 40, phase: 'cold' },
            { characterId: 3, classId: 17, level: 40, phase: 'cold' },
            { characterId: 4, classId: 2, level: 40, phase: 'cold' }
        ], 3.7).length,
        4,
        'fractional limit 3.7 matches JS selected.length < 3.7 (4 members)'
    );
    const SimPolicy = invoke('GameServer/Clan/ClanSimulationPolicy');
    const outOfRangeThresholds = SimPolicy.founderThresholds([{ primaryDrive: 'wealth', traits: { assertiveness: 0.7, sociability: 0.7 } }], 2.0);
    assert.strictEqual(outOfRangeThresholds.wealth, undefined);
    const ContribPolicy = invoke('GameServer/Clan/ClanContributionPolicy');
    assert.strictEqual(ContribPolicy.memberRate(0.1, {}, null, { contributionMaxFraction: null }), 0);
    assert.strictEqual(ContribPolicy.investFraction({ commitment: 1, ambition: 1 }, null, { contributionMaxFraction: null }), 0);
    assert.strictEqual(
        ContribPolicy.scaledAdenaRequirement(0, { adena: null }, { levelOneAdenaBase: 1000, levelTwoAdenaBase: 2000, adenaRateExponent: 1 }),
        10
    );
}

console.log('Clan simulation Slice 0 checks passed');
