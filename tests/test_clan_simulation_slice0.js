const assert = require('assert');
const path = require('path');
const { Worker } = require('worker_threads');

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

    // Wave 2 regression controls: admission empty-reason & null-members, goalFingerprint numeric sourceId,
    // targetKey arbitrary/reordered fields, and scanSources localeCompare punctuation order.
    const crypto = require('node:crypto');
    const RaidRoster = require('../src/GameServer/Clan/ClanRaidRoster');
    const RosterDemand = require('../src/GameServer/Clan/ClanRosterDemand');
    const StrategyPolicy = require('../src/GameServer/Clan/ClanStrategyPolicy');
    assert.deepStrictEqual(RaidRoster.admission({ partyId: 'p1', stats: {} }, null, { id: 's1' }), { ok: true, legacy: true });
    const marker = {
        clanId: 7, ownerSection: 'goal', goalKey: 'g1', generation: 'gen1',
        memberIds: [1, 2, 3, 4, 5, 6, 7, 8, 9], sourceId: 'raid:100', npcId: 100,
        raidInstanceId: 'inst1', minPartySize: 9, maxPartySize: 9
    };
    const fakeMembers = marker.memberIds.map((id) => ({ characterId: id, clanId: 7, classId: 1, level: 50, partyId: 'p1', phase: 'cold', hp: 100, stats: {} }));
    const failAdm = RaidRoster.admission(
        { partyId: 'p1', spotId: 'raid:100', memberIds: marker.memberIds, stats: { objective: { fullRoster: marker } } },
        fakeMembers,
        { id: 'raid:100', raidBossTemplateId: 100, raidInstanceId: 'inst1', raidWorldAvailable: true },
        {
            owner: { mode: 'autonomous', marker, raidBlocked: false, members: marker.memberIds.map((id) => [id, 1, 7, 50, false]) },
            phase: 'cold', arrived: true, timestamp: 1000,
            assessment: { ready: false, reason: '', eligible: [] }
        }
    );
    assert.deepStrictEqual(failAdm, { ok: false, reason: 'raid_roster_composition' });
    const numGoal = {
        goalKey: 'k1', type: 'item', status: 'executing', controlledBy: null,
        target: { itemId: 1419 }, plan: { kind: 'farm', sourceId: 12079, economicRequirements: null }, assignedMemberIds: [1, 2]
    };
    const expectedGoalFp = crypto.createHash('sha256').update(JSON.stringify([
        numGoal.goalKey, numGoal.type, numGoal.status, null, numGoal.target,
        numGoal.plan.kind, numGoal.plan.sourceId, null, numGoal.assignedMemberIds
    ])).digest('hex').slice(0, 16);
    assert.strictEqual(RosterDemand.goalFingerprint(numGoal), expectedGoalFp);
    const punctSpots = [
        { id: 'spot_a', avgLevel: 50, raidBossTemplateId: 1 },
        { id: 'spot-b', avgLevel: 50, raidBossTemplateId: 2 },
        { id: 'spot:c', avgLevel: 50, raidBossTemplateId: 3 },
        { id: 'raid_100', avgLevel: 50, raidBossTemplateId: 4 },
        { id: 'raid:100', avgLevel: 50, raidBossTemplateId: 5 }
    ];
    const expectedScanFp = crypto.createHash('sha256').update(JSON.stringify(
        punctSpots.map((s) => [s.id, s.avgLevel, s.raidBossTemplateId]).sort((l, r) => String(l[0]).localeCompare(String(r[0])))
    )).digest('hex').slice(0, 16);
    assert.strictEqual(RosterDemand.scanSources(punctSpots), expectedScanFp);
    for (const strat of [
        { objective: 'clan_hall', target: { adena: 500000, hallId: 21 } },
        { objective: 'raid_preparation', target: { sourceId: 'raid:10137' } },
        { objective: 'equip_roster', target: { upgrades: null } },
        { objective: 'custom', target: { foo: 'bar' } }
    ]) {
        const expTk = crypto.createHash('sha256').update(JSON.stringify([strat.objective, strat.target])).digest('hex').slice(0, 24);
        assert.strictEqual(StrategyPolicy.targetKey(strat), expTk);
    }
}

(async () => {
    const workerRes = await new Promise((resolve, reject) => {
        const w = new Worker(`
            const assert = require('assert');
            const path = require('path');
            const { parentPort, workerData } = require('worker_threads');
            const root = workerData.root;
            const addon = require(path.join(root, 'src/NativeAddon')).createRequiredLoader([])();
            const SimConfig = require(path.join(root, 'src/GameServer/Clan/ClanSimulationConfig'));
            const Scheduler = require(path.join(root, 'src/GameServer/Clan/ClanActionScheduler'));
            const Membership = require(path.join(root, 'src/GameServer/Clan/ClanMembershipPolicy'));
            const Ambition = require(path.join(root, 'src/GameServer/Clan/ClanAmbitionRules'));
            const Alliance = require(path.join(root, 'src/GameServer/Clan/ClanAllianceRules'));
            const WarRules = require(path.join(root, 'src/GameServer/Clan/ClanWarRules'));
            const StageMetrics = require(path.join(root, 'src/GameServer/Clan/ClanStageMetrics'));
            const Expedition = require(path.join(root, 'src/GameServer/Clan/ClanRaidExpedition'));

            // Positive and negative controls across all 6 M1C-2 l2-clan-core Wave 2 submodules.
            assert.equal(SimConfig.founderMinLevel, 20);
            assert.equal(Scheduler.select([], {}, 1000).action, null);
            assert.equal(Membership.foreignGoal({ stats: { clanId: 1 } }, { clanGoal: { clanId: 2 } }), true);
            assert.equal(Membership.foreignGoal({ stats: { clanId: 1 } }, { clanGoal: { clanId: 1 } }), false);
            assert.equal(Ambition.ID, 503);
            assert.equal(Alliance.isChest(5173), true);
            assert.equal(Alliance.isChest(5172), false);
            assert.equal(WarRules.relation({ active: 1 }, { active: 1 }).status, 'mutual');
            assert.equal(WarRules.relation(null, null).status, 'neutral');
            assert.deepEqual(StageMetrics.snapshot(new Map()), { enabled: false });
            assert.equal(Expedition.capacity({ memberIds: [1, 2, 3, 4, 5, 6, 7, 8, 9] }), 9);
            assert.equal(addon.clanRaidPolicyRaidRole(false, 'healer'), 'healer');
            assert.equal(addon.clanRaidOpsCombatRole(false, 'healer'), 'healer');
            assert.equal(addon.clanRosterDemandIsActiveDemand(false, undefined, false, undefined, undefined, undefined), false);
            assert.equal(addon.clanStrategyPolicySha256Hex24('abc'), 'ba7816bf8f01cfea414140de');
            // Regression: 21 open Clan Halls with 0.6e-12 score steps must never panic on non-transitive sort.
            const openHalls = Array.from({ length: 21 }, (_, i) => {
                const price = 100000 + i * 1000;
                return { hallId: i + 1, grade: 3.0 * price * (1.0 + i * 0.6e-12), town: '', price, tieBreak: i };
            });
            let seed = 1;
            for (let i = openHalls.length - 1; i > 0; i--) {
                seed = (seed * 1103515245 + 12345) & 0x7fffffff;
                const j = seed % (i + 1);
                [openHalls[i], openHalls[j]] = [openHalls[j], openHalls[i]];
            }
            const snap = addon.clanStrategyPolicySnapshot({
                summaryInput: {
                    clanLevelRaw: 2, clanCapacityLevel: 2, leaderId: 1, leaderDrive: 'progression',
                    leaderTraits: { sociability: 0.5, commitment: 0.5, caution: 0.5, ambition: 1.0, assertiveness: 0.5, empathy: 0.5, resilience: 0.5 },
                    members: [], warehouse: [], maintenance: 0, income: 0, failureCounts: []
                },
                botLevel: 60, advanceAdenaCost: 0, equipCandidates: [],
                openHalls, memberTowns: [], preferredHallId: 0, hasActiveStrategy: false
            });
            assert.equal(snap.candidates.some((c) => c.objective === 'clan_hall'), true);
            // Regression: huge reqCount on empty capableFlat returns immediately without spinning.
            assert.deepEqual(addon.clanRosterDemandRetainedEconomicProspects([1, 2], [], 0xFFFFFFFF, []), []);

            const forbidden = Object.keys(require.cache).filter((f) => /[\\\\/]src[\\\\/](Database\\.js$|Global\\.js$|GameServer[\\\\/](World[\\\\/]World\\.js$|Bot[\\\\/]BotManager\\.js$|Network[\\\\/]))/.test(f));
            assert.deepEqual(forbidden, [], 'worker-safe clan Wave 2 modules must load zero forbidden modules');
            parentPort.postMessage({ ok: true });
        `, { eval: true, workerData: { root: path.resolve(__dirname, '..') } });
        w.on('message', resolve);
        w.on('error', reject);
        w.on('exit', (code) => { if (code !== 0) reject(new Error(`ClanWave2 worker exited ${code}`)); });
    });
    assert.strictEqual(workerRes.ok, true);
    console.log('Clan simulation Slice 0 checks passed');
})().catch((err) => {
    console.error(err);
    process.exit(1);
});
