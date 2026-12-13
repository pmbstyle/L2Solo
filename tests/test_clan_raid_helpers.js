'use strict';
const assert = require('node:assert/strict');
require('./helpers/databaseIsolation');
require('../src/Global');
const Data = invoke('GameServer/DataCache'); Data.init({ validate: false });
const Combat = invoke('GameServer/Bot/Population/ColdCombatProfile');
const Life = invoke('GameServer/Bot/Population/BotLifeState');
const Supply = require('../src/GameServer/Bot/Population/RaidSupplyPolicy');
const Raid = require('../src/GameServer/Clan/ClanRaidPolicy');
const Estimate = require('../src/GameServer/Clan/ClanRaidEstimate');
const Expedition = require('../src/GameServer/Clan/ClanRaidExpedition');
const Roster = require('../src/GameServer/Clan/ClanRaidRoster');
const Casualty = require('../src/GameServer/Bot/Population/RaidCasualtyPolicy');
Supply.useMarket(require('./helpers/crafterShotBoard').crafterShotMarket());
const fixture = require('./fixtures/raid_priority_world.json'), timestamp = Date.now();
const core = fixture.expected.map(id => {
    const row = fixture.members.find(s => s.characterId === id);
    return { ...row, characterId: id, classId: row.stats.classId, clanId: 77, level: id === 2006587 ? 50 : row.level,
        phase: 'cold', activity: 'hunting', partyId: null, party: {}, adena: 100000000,
        stats: { ...row.stats, clanId: 77, money: [100000000,0,0,0], coldCombat: { ...row.captured,
            skills: Combat.skillSnapshotsFromRecords(row.skills.map(([selfId,level]) => ({selfId,level}))) } },
        inventory: Life.inventorySummaryFromItems(row.items) };
});
const spot = invoke('GameServer/RaidBoss/RaidBossSourceCatalog').findById(`raid:${fixture.bossId}`);
const clan = members => ({ id: 77, members });
const normal = Raid.assessment(clan(core), spot, null, { timestamp, desiredMembers: 9 });
assert(normal.ready, JSON.stringify(normal.raidAssessment));
const dd = core.find(member => Raid.raidRole(member) === 'damage');
const helpers = Array.from({ length: 40 }, (_, i) => ({ ...structuredClone(dd), characterId: 8000000+i }));
const limit = normal.raidAssessment.seconds * .85;
const input = { timestamp, desiredMembers: 9, maxFightSeconds: limit };
assert.equal(Raid.assessment(clan(core), spot, null, input).reason, 'raid_fight_too_long');
const expanded = Raid.assessment(clan([...core,...helpers]), spot, null, input);
assert(expanded.ready, JSON.stringify(expanded.raidAssessment));
assert.equal(expanded.eligible.length, 40, 'one expedition is bounded by the largest C4 clan');
assert.equal(expanded.coreMemberIds.length, 9);
assert(expanded.raidAssessment.seconds < normal.raidAssessment.seconds);
assert.equal(expanded.raidAssessment.defense.tankId, normal.raidAssessment.defense.tankId);
const buffer = core.find(member => Raid.raidRole(member) === 'buffer');
const spareBuffers = Array.from({ length: 3 }, (_, i) => ({ ...structuredClone(buffer), characterId: 8100000 + i }));
const supported = Raid.assessment(clan([...core, ...helpers.slice(0,28), ...spareBuffers]), spot, null, input);
assert.equal(supported.eligible.length, 40);
const supportedGroups = Expedition.groups({ memberIds: supported.eligible.map(s => s.characterId), coreMemberIds: supported.coreMemberIds });
for (const group of supportedGroups.slice(1,4)) assert.equal(group.filter(id => spareBuffers.some(s => s.characterId === id)).length, 1,
    'available support is distributed between helper parties instead of piling into the final group');
const purchased = expanded.eligible.map(state => {
    const next = structuredClone(state);
    next.adena = 0; next.stats.money = [0,0,0,0];
    const plan = expanded.raidAssessment.shotPlans.find(plan => plan.id === next.characterId);
    if (plan) next.inventory[plan.selfId] = { selfId: plan.selfId, amount: plan.required, stackable: true };
    return next;
});
const physical = Estimate.estimate(purchased, spot, new Map(), { timestamp, clanId: 77,
    coreMemberIds: expanded.coreMemberIds, unchargedHelperIds: expanded.unchargedHelperIds, fundSupplies: false, maxFightSeconds: limit });
assert(physical.assessment.ready, JSON.stringify(physical.assessment.reasons));
assert.equal(physical.assessment.grossDps, expanded.raidAssessment.grossDps,
    'spending the wallet on the planned stock cannot downgrade charged helpers at physical opening');
const marker = { clanId: 77, ownerSection: 'goal', goalKey: 'raid:test', generation: 'test',
    sourceId: spot.id, npcId: spot.raidBossTemplateId, raidInstanceId: 'instance',
    memberIds: expanded.eligible.map(s => s.characterId), coreMemberIds: expanded.coreMemberIds, minPartySize: 40, maxPartySize: 40 };
assert(Roster.valid(marker));
assert.deepEqual(Expedition.groups(marker).map(group => group.length), [9, 9, 9, 9, 4]);
assert(!Roster.valid({ ...marker, memberIds: [...marker.memberIds, 9000000], minPartySize: 41, maxPartySize: 41 }));
assert(Roster.valid({ ...marker, unchargedHelperIds: marker.memberIds.filter(id => !marker.coreMemberIds.includes(id)) }));
assert(!Roster.valid({ ...marker, coreMemberIds: marker.coreMemberIds.slice(1) }));
assert(!Roster.same(marker, { ...marker, coreMemberIds: [...marker.coreMemberIds.slice(1),helpers[0].characterId] }));
const regrouped = structuredClone(marker);
[regrouped.memberIds[9], regrouped.memberIds[18]] = [regrouped.memberIds[18], regrouped.memberIds[9]];
assert(!Roster.same(marker, regrouped), 'the same participants assigned to different parties require a new admission');
const helper = expanded.eligible.find(member => !marker.coreMemberIds.includes(member.characterId));
const owned = expanded.eligible.map(s => ({ ...s, stats: { ...s.stats, clanPartyObjective: { fullRoster: marker } } }));
assert.equal(Expedition.partyMembers(owned, marker, helper).length, 9);
assert.equal(Expedition.partyMembers(owned, marker, core[0]).length, 9);
assert(Expedition.partyMembers(owned, marker, helper).every(s => !marker.coreMemberIds.includes(s.characterId)));
for (const group of Expedition.groups(marker)) for (const id of group) {
    assert.deepEqual(Expedition.partyMembers(owned, marker, id).map(s => s.characterId), group,
        'support never crosses a helper party boundary, including the final four');
}
const retained = Raid.assessment(clan([...core, ...helpers].reverse()), spot, { assignedMemberIds: marker.memberIds },
    { ...input, coreMemberIds: marker.coreMemberIds, preferredMemberIds: marker.memberIds });
assert.deepEqual(retained.eligible.filter(s => !marker.coreMemberIds.includes(s.characterId)).map(s => s.characterId),
    marker.memberIds.filter(id => !marker.coreMemberIds.includes(id)), 'revalidation preserves helper party membership');
const Forecast = require('../src/GameServer/Bot/Population/RaidCombatAssessment');
const Resolver = invoke('GameServer/Bot/Population/BackgroundResolver');
const preparedGroups = Expedition.groups(marker).map(ids => Forecast.prepared(owned.filter(s => ids.includes(s.characterId)), timestamp));
assert(preparedGroups.every(group => group.ready));
const combatAt = Math.max(...preparedGroups.map(group => group.at));
const fighters = preparedGroups.flatMap(group => group.states);
const npc = Data.npcs.find(npc => npc.selfId === fixture.bossId);
const mob = { ...Combat.npcCombatStats(npc), maxHp: 1000000000, raidBossMaxHp: 1000000000 };
const fight = count => Resolver.resolvePartyFight({ members: fighters.slice(0, count), spot,
    targetNpcId: fixture.bossId, timestamp: combatAt, rng: () => .5, sharedEncounter: true, encounterKey: 'raid:budget',
    encounter: { version: 1, key: 'raid:budget', hp: mob.maxHp, mob, at: combatAt, slices: 1 } });
for (const count of [9, 18, 27, 36, 40]) {
    const result = fight(count);
    assert.equal(result.debug.durationMs, 15000, `${count} participants receive a whole combat interval`);
    assert(!result.debug.actionBound);
    assert(result.debug.actions > 96, 'raid actions no longer share one ordinary-party allowance');
    assert(result.members.every(member => member.actions > 0), 'later helper parties receive turns too');
}
const Formulas = invoke('GameServer/Formulas');
const originalAttackMs = Formulas.normalAttackMs;
try {
    Formulas.normalAttackMs = () => 1;
    const fast = fight(40);
    assert(fast.debug.actionBound, 'a pathological rotation still has a finite action bound');
    assert.equal(fast.debug.actions, fast.debug.actionLimit);
    assert(fast.debug.durationMs < 15000);
} finally { Formulas.normalAttackMs = originalAttackMs; }
const helperHealer = { ...owned.find(s => s.characterId === helper.characterId), classId: 16,
    stats: { ...owned.find(s => s.characterId === helper.characterId).stats, classId: 16 } };
assert.equal(Casualty.disposition(helperHealer, { previousDamageCasualties: 50 }), 'continue');
assert.equal(Casualty.disposition(owned.find(s => Raid.raidRole(s) === 'tank')), 'fail_critical_role');
const poor = helpers.slice(0,2).map(s => ({ ...s, adena: 0, inventory: {}, stats: { ...s.stats, money: [0,0,0,0] } }));
const poorEstimate = Estimate.estimate([...core,...poor], spot, new Map(), { timestamp, clanId: 77, coreMemberIds: core.map(s => s.characterId) });
assert(poorEstimate.assessment.ready, JSON.stringify(poorEstimate.assessment.reasons));
assert(!poorEstimate.assessment.reasons.includes('raid_equipment'), 'helper armor is optional');
assert(!poorEstimate.assessment.reasons.includes('raid_consumables_funds'), 'uncharged helper attacks need no purchase authority');
assert(!poorEstimate.assessment.shotPlans?.some(plan => poor.some(s => s.characterId === plan.id)));
const tooHigh = helpers.map(s => ({ ...s, level: spot.avgLevel+9 }));
assert.equal(Raid.assessment(clan([...core,...tooHigh]), spot, null, input).reason, 'raid_fight_too_long');
const foreign = helpers.map(s => ({ ...s, clanId: 88 }));
assert.equal(Raid.assessment(clan([...core,...foreign]), spot, null, input).reason, 'raid_fight_too_long');
const Recovery = require('../src/GameServer/Clan/ClanRaidHelperRecovery');
const ColdCombat = invoke('GameServer/Bot/Population/BackgroundResolver').combat;
const controller = { profile: { level: 50, mAtk: 1000, skills: [{ selfId: 1201, level: 1, mp: 1, spell: true }] },
    vitals: { hp: 100, mp: 100 } };
const guarded = { raidMinionCount: 1, level: 50, mDef: 100 };
assert(ColdCombat.coldRaidControlCapacity([controller], guarded) > 0);
controller.vitals.hp = 0;
assert.equal(ColdCombat.coldRaidControlCapacity([controller], guarded), 0, 'fallen helpers provide no imaginary minion control');
const nativeHelper = owned.find(s => s.characterId === helper.characterId);
const profile = Combat.profileFor(nativeHelper, timestamp);
const dead = { ...nativeHelper, vitals: { hp: 0, maxHp: profile.maxHp, mp: 0, maxMp: profile.maxMp } };
const first = Recovery.recover(marker, [core[0],dead], timestamp).get(dead.characterId);
assert.equal(first.nextResolveAt, timestamp + Recovery.RESTART_MS);
const waiting = { ...dead, stats: first.patch.stats };
const recovered = Recovery.recover(marker, [core[0],waiting], first.nextResolveAt);
assert.equal(recovered.size, 1, 'helper recovery never rests/heals the core for free');
const restarted = recovered.get(dead.characterId);
assert.equal(restarted.patch.clearDeathExperience, 'restart_to_town');
assert(restarted.patch.vitals.hp > 0);
let returning = { ...waiting, ...restarted.patch }, previousAt = first.nextResolveAt, at = restarted.nextResolveAt;
for (let step = 0; step < 20 && returning.stats.raidHelperRecovery; step++) {
    const rested = Recovery.recover(marker, [{ ...returning, timing: { ...returning.timing, lastResolvedAt: previousAt } }], at).get(dead.characterId);
    returning = { ...returning, ...rested.patch };
    previousAt = at; at = Math.max(at + 15000, rested.nextResolveAt);
}
assert.equal(returning.stats.raidHelperRecovery, null, 'native rest and preparation return the helper to combat');
const RaidCombat = require('../src/GameServer/Bot/AI/PartyRaidCombat');
const mainTank = { actor: { fetchId: () => core.find(s => Raid.raidRole(s) === 'tank').characterId, fetchClassId: () => 4 } };
const helperTank = { actor: { fetchId: () => helper.characterId, fetchClassId: () => 4 } };
assert.equal(RaidCombat.mainRaidTank([helperTank,mainTank], { leaderId: helper.characterId, stats: { objective: { fullRoster: marker } } }), mainTank);

// Failing helper group preparation must not veto a ready core party;
// ClanRaidPolicy prunes unready helper groups while keeping strict checks for committed rosters.
{
    const coreIds = core.map(s => s.characterId);
    const allHelpers = helpers.slice(0, 31); // [9, 9, 9, 4] -> 40 total
    const badGroupIds = new Set(allHelpers.slice(9, 18).map(s => s.characterId));
    const originalPrepared = Forecast.prepared;
    let failMode = 'group2';
    Forecast.prepared = (group, ts) => {
        const ids = group.map(s => s.characterId);
        if (failMode === 'group2' && ids.some(id => badGroupIds.has(id))) {
            return { states: structuredClone(group), at: ts + 60000, ready: false };
        }
        if (failMode === 'core' && ids.some(id => coreIds.includes(id))) {
            return { states: structuredClone(group), at: ts + 60000, ready: false };
        }
        if (failMode === 'all_helpers' && !ids.some(id => coreIds.includes(id))) {
            return { states: structuredClone(group), at: ts + 60000, ready: false };
        }
        return originalPrepared(group, ts);
    };
    try {
        // Share one cache across pruning and strict calls to verify cache-key isolation and defensive copies.
        const sharedCache = new Map();
        const directPruned = Estimate.estimate([...core, ...allHelpers], spot, sharedCache,
            { timestamp, clanId: 77, coreMemberIds: coreIds, maxFightSeconds: limit });
        assert(directPruned.assessment.ready, JSON.stringify(directPruned.assessment));
        assert.deepEqual([...directPruned.droppedHelperIds].sort((a, b) => a - b), [...badGroupIds].sort((a, b) => a - b),
            'ClanRaidEstimate drops only the unready helper group');
        directPruned.droppedHelperIds.push(99999999);
        const cachedPruned = Estimate.estimate([...core, ...allHelpers], spot, sharedCache,
            { timestamp, clanId: 77, coreMemberIds: coreIds, maxFightSeconds: limit });
        assert(!cachedPruned.droppedHelperIds.includes(99999999),
            'droppedHelperIds returns a defensive copy that cannot corrupt the shared cache');
        const survivingOnly = Estimate.estimate([...core, ...allHelpers.filter(s => !badGroupIds.has(s.characterId))],
            spot, new Map(), { timestamp, clanId: 77, coreMemberIds: coreIds, maxFightSeconds: limit });
        assert.equal(directPruned.assessment.grossDps, survivingOnly.assessment.grossDps,
            'dropped helper group contributes zero phantom DPS');

        // Negative control 1: committed roster strict validation (allowHelpers: false) rejects broken helper group
        // even when sharing the same cache populated by the pruning call above.
        const strictCheck = Estimate.estimate([...core, ...allHelpers], spot, sharedCache,
            { timestamp, clanId: 77, coreMemberIds: coreIds, allowHelpers: false, maxFightSeconds: limit });
        assert.equal(strictCheck.assessment.ready, false);
        assert.equal(strictCheck.assessment.reason, 'raid_preparation_mana',
            'negative control: strict committed-roster validation still rejects an unready helper group');
        assert.equal(strictCheck.droppedHelperIds, undefined);

        // Negative control 1b: ClanRaidPolicy with explicit options.coreMemberIds enforces strict mode even
        // when allowHelpers is omitted by the caller.
        const committedIds = [...coreIds, ...allHelpers.map(s => s.characterId)];
        const committedStrict = Raid.assessment(clan([...core, ...allHelpers]), spot,
            { assignedMemberIds: committedIds },
            { ...input, coreMemberIds: coreIds, preferredMemberIds: committedIds });
        assert.equal(committedStrict.ready, false);
        assert.equal(committedStrict.reason, 'raid_preparation_mana',
            'negative control: committed coreMemberIds assessment rejects unready helper groups without pruning');

        // Negative control 2: if surviving ready helpers still lack DPS, report duration failure instead of prep failure.
        const tooTight = Estimate.estimate([...core, ...allHelpers], spot, new Map(),
            { timestamp, clanId: 77, coreMemberIds: coreIds, maxFightSeconds: 1 });
        assert.equal(tooTight.assessment.ready, false);
        assert.equal(tooTight.assessment.reason, 'raid_fight_too_long',
            'negative control: insufficient DPS after pruning helper groups reports raid_fight_too_long');

        // End-to-end ClanRaidPolicy pruning preserves group boundaries and produces a valid revalidatable marker.
        const prunedInput = { ...input, preferredMemberIds: coreIds };
        const prunedPlan = Raid.assessment(clan([...core, ...allHelpers]), spot, null, prunedInput);
        assert(prunedPlan.ready, JSON.stringify(prunedPlan.raidAssessment || prunedPlan));
        assert.equal(prunedPlan.eligible.length, 31, 'pruned expedition retains core + 3 ready helper groups (31 members)');
        assert(prunedPlan.eligible.every(s => !badGroupIds.has(s.characterId)),
            'failing helper group members are excluded from eligible roster');
        assert(prunedPlan.unchargedHelperIds.every(id => !badGroupIds.has(id)),
            'failing helper group members are excluded from unchargedHelperIds');
        const prunedMarker = { ...marker, memberIds: prunedPlan.eligible.map(s => s.characterId),
            coreMemberIds: prunedPlan.coreMemberIds, unchargedHelperIds: prunedPlan.unchargedHelperIds,
            minPartySize: prunedPlan.eligible.length, maxPartySize: prunedPlan.eligible.length };
        assert(Roster.valid(prunedMarker), 'pruned roster forms a valid expedition marker');
        assert.deepEqual(Expedition.groups(prunedMarker).map(g => g.length), [9, 9, 9, 4],
            'pruning a full 9-member helper group preserves remaining helper party boundaries');
        const strictRevalidate = Raid.assessment(clan(prunedPlan.eligible), spot, { assignedMemberIds: prunedMarker.memberIds },
            { ...input, allowHelpers: false, coreMemberIds: prunedMarker.coreMemberIds,
                preferredMemberIds: prunedMarker.memberIds, unchargedHelperIds: prunedMarker.unchargedHelperIds });
        assert(strictRevalidate.ready, 'strict committed-roster revalidation passes on the pruned expedition');

        // Negative control 3: when ALL helper groups fail preparation, fall back to core-only without coreMemberIds.
        failMode = 'all_helpers';
        const allFailed = Raid.assessment(clan([...core, ...allHelpers]), spot, null, prunedInput);
        assert.equal(allFailed.ready, false);
        assert.equal(allFailed.reason, 'raid_fight_too_long',
            'negative control: all helper groups failing preparation falls back to core-only failure reason');
        assert.equal(allFailed.eligible.length, 9);
        assert.equal(allFailed.coreMemberIds, undefined, 'core-only fallback clears coreMemberIds');

        // Negative control 4: core group failing preparation MUST still veto the entire expedition.
        failMode = 'core';
        const coreFailed = Estimate.estimate([...core, ...allHelpers], spot, new Map(),
            { timestamp, clanId: 77, coreMemberIds: coreIds, maxFightSeconds: limit });
        assert.equal(coreFailed.assessment.ready, false);
        assert.equal(coreFailed.assessment.reason, 'raid_preparation_mana',
            'negative control: an unready core group still vetoes the expedition');
    } finally {
        Forecast.prepared = originalPrepared;
    }

    // Helper supply non-veto: helpers without physical stock (fundSupplies: false) or blocked by shared finite
    // market supply downgrade to uncharged attacks instead of aborting the expedition.
    const Shots = invoke('GameServer/Inventory/ShotStock');
    const ddShotId = Shots.planForState(dd).selfId;
    const coreWithShots = core.map(state => {
        const next = structuredClone(state);
        const plan = Shots.planForState(next);
        if (plan?.selfId) next.inventory[plan.selfId] = { selfId: plan.selfId, amount: 100000, stackable: true };
        return next;
    });
    const richEmptyHelpers = helpers.slice(0, 4).map(state => {
        const next = structuredClone(state);
        for (const shotId of Shots.SHOT_IDS) delete next.inventory[shotId];
        return next;
    });
    const physicalUncharged = Estimate.estimate([...coreWithShots, ...richEmptyHelpers], spot, new Map(),
        { timestamp, clanId: 77, coreMemberIds: coreIds, fundSupplies: false });
    assert(physicalUncharged.assessment.ready,
        `helpers lacking physical shots must downgrade to uncharged instead of raid_shot_reserve: ${JSON.stringify(physicalUncharged.assessment.reasons)}`);
    assert(!physicalUncharged.assessment.shotPlans.some(plan => richEmptyHelpers.some(h => h.characterId === plan.id)),
        'helpers lacking physical shots are omitted from shotPlans');

    // Exact-fight physical stock: a helper carrying shots for the actual fight (< 720s horizon) stays charged
    // under fundSupplies: false while a zero-shot helper downgrades cleanly.
    const chargedRef = Estimate.estimate([...coreWithShots, ...richEmptyHelpers], spot, new Map(),
        { timestamp, clanId: 77, coreMemberIds: coreIds, fundSupplies: true });
    assert(chargedRef.assessment.ready && chargedRef.assessment.seconds < 600);
    const actualHelperPlan = chargedRef.assessment.shotPlans.find(plan => plan.id === richEmptyHelpers[0].characterId);
    assert(actualHelperPlan && actualHelperPlan.required > 0);
    const twoHelperRef = Estimate.estimate([...coreWithShots, richEmptyHelpers[0], richEmptyHelpers[1]], spot, new Map(),
        { timestamp, clanId: 77, coreMemberIds: coreIds, unchargedHelperIds: [richEmptyHelpers[1].characterId], fundSupplies: true });
    const twoHelperPlan = twoHelperRef.assessment.shotPlans.find(plan => plan.id === richEmptyHelpers[0].characterId);
    assert(twoHelperPlan && twoHelperPlan.required > 0);
    const exactStockHelper = structuredClone(richEmptyHelpers[0]);
    exactStockHelper.inventory[ddShotId] = { selfId: ddShotId, amount: twoHelperPlan.required, stackable: true };
    const horizonNeed = Math.ceil((720000 / Combat.normalAttackMs(Combat.fightProfile(exactStockHelper, timestamp), timestamp))
        * twoHelperPlan.perAction * 1.3);
    assert(exactStockHelper.inventory[ddShotId].amount < horizonNeed,
        'exact-fight stock is strictly below the 720s upper-bound horizon');
    const mixedPhysical = Estimate.estimate([...coreWithShots, exactStockHelper, richEmptyHelpers[1]], spot, new Map(),
        { timestamp, clanId: 77, coreMemberIds: coreIds, fundSupplies: false });
    assert(mixedPhysical.assessment.ready, JSON.stringify(mixedPhysical.assessment.reasons));
    assert(mixedPhysical.assessment.shotPlans.some(plan => plan.id === exactStockHelper.characterId),
        'physically supplied helper covering actual fight duration stays charged under fundSupplies: false');
    assert(!mixedPhysical.assessment.shotPlans.some(plan => plan.id === richEmptyHelpers[1].characterId),
        'zero-shot helper still downgrades to uncharged alongside a physically supplied helper');

    // Negative control: strict committed-roster physical check (allowHelpers: false, fundSupplies: false)
    // without explicit unchargedHelperIds MUST NOT silently auto-discharge a zero-shot helper.
    const strictPhysical = Estimate.estimate([...coreWithShots, exactStockHelper, richEmptyHelpers[1]], spot, new Map(),
        { timestamp, clanId: 77, coreMemberIds: coreIds, allowHelpers: false, fundSupplies: false });
    assert.equal(strictPhysical.assessment.ready, false);
    assert.equal(strictPhysical.assessment.reason, 'raid_shot_reserve',
        'negative control: strict physical check without unchargedHelperIds rejects zero-shot helper');

    // Negative control: core lacking physical shots with fundSupplies: false MUST still fail raid_shot_reserve.
    const emptyCore = core.map(state => {
        const next = structuredClone(state);
        for (const shotId of Shots.SHOT_IDS) delete next.inventory[shotId];
        return next;
    });
    const coreNoShots = Estimate.estimate([...emptyCore, ...richEmptyHelpers], spot, new Map(),
        { timestamp, clanId: 77, coreMemberIds: coreIds, fundSupplies: false });
    assert.equal(coreNoShots.assessment.ready, false);
    assert.equal(coreNoShots.assessment.reason, 'raid_shot_reserve',
        'negative control: core lacking physical shots still fails raid_shot_reserve');

    // Shared finite market contention and non-masking checks.
    const shotTotal = (res, filter) => res.assessment.shotPlans
        .filter(plan => plan.selfId === ddShotId && filter(plan.id))
        .reduce((sum, plan) => sum + plan.required, 0);
    const coreNeed = shotTotal({ assessment: normal.raidAssessment }, id => coreIds.includes(id));
    const fourChargedTotal = shotTotal(chargedRef, () => true);
    const oneChargedRef = Estimate.estimate([...emptyCore, ...richEmptyHelpers], spot, new Map(),
        { timestamp, clanId: 77, coreMemberIds: coreIds,
            unchargedHelperIds: richEmptyHelpers.slice(1).map(h => h.characterId), fundSupplies: true });
    const oneChargedTotal = shotTotal(oneChargedRef, () => true);
    assert(coreNeed > 0 && oneChargedTotal < fourChargedTotal,
        'fixture core + 1 charged helper requires strictly fewer shots than core + 4 charged helpers');
    const Afk = invoke('GameServer/AfkTrade/AfkTradeService');
    const Npc = invoke('GameServer/Bot/Economy/MarketOpportunity');
    const CrafterStock = require('../src/GameServer/Bot/Economy/CrafterStock');
    const finiteMarket = stockCount => {
        const board = Afk.boardIndex();
        for (const record of require('./helpers/crafterShotBoard').crafterShotRecords()) {
            const lines = record.lines.map(line => (
                line.selfId === ddShotId ? { ...line, count: stockCount, price: CrafterStock.shotCeiling(ddShotId) } : line
            ));
            board.put({ ...record, lines });
        }
        return () => ({ board, npcOffersFor: id => Npc.npcOffersAll(id), tripFrom: () => () => 0 });
    };
    const restoreMarket = require('./helpers/crafterShotBoard').crafterShotMarket();
    try {
        // Enough stock for core + 1 charged helper, strictly less than core + 4 charged helpers.
        Supply.useMarket(finiteMarket(oneChargedTotal + 5));
        const contested = Estimate.estimate([...emptyCore, ...richEmptyHelpers], spot, new Map(),
            { timestamp, clanId: 77, coreMemberIds: coreIds, fundSupplies: true });
        assert(contested.assessment.ready,
            `shared finite shot market downgrades excess helpers instead of failing raid_supplies_unavailable: ${JSON.stringify(contested.assessment.reasons)}`);
        const chargedHelpers = contested.assessment.shotPlans
            .filter(plan => richEmptyHelpers.some(h => h.characterId === plan.id));
        assert(chargedHelpers.length >= 1 && chargedHelpers.length < richEmptyHelpers.length,
            `finite market keeps affordable helpers charged while downgrading excess (got ${chargedHelpers.length}/${richEmptyHelpers.length})`);

        // Large-deficit helper first must not starve a smaller-deficit helper behind it.
        const largeDeficitHelper = structuredClone(richEmptyHelpers[0]);
        const smallDeficitHelper = structuredClone(richEmptyHelpers[1]);
        const twoHelperCoreNeed = shotTotal(twoHelperRef, id => coreIds.includes(id));
        const smallDeficit = Math.min(80, Math.max(20, Math.floor(twoHelperPlan.required / 4)));
        smallDeficitHelper.inventory[ddShotId] = {
            selfId: ddShotId,
            amount: Math.max(1, twoHelperPlan.required - smallDeficit),
            stackable: true
        };
        assert(twoHelperPlan.required > smallDeficit + 40);
        // Market has enough for core + smallDeficitHelper, NOT core + largeDeficitHelper.
        Supply.useMarket(finiteMarket(twoHelperCoreNeed + smallDeficit + 10));
        const noStarve = Estimate.estimate([...emptyCore, largeDeficitHelper, smallDeficitHelper], spot, new Map(),
            { timestamp, clanId: 77, coreMemberIds: coreIds, fundSupplies: true });
        assert(noStarve.assessment.ready, JSON.stringify(noStarve.assessment.reasons));
        assert(!noStarve.assessment.shotPlans.some(plan => plan.id === largeDeficitHelper.characterId),
            'large-deficit helper is discharged when remaining market stock cannot cover it');
        assert(noStarve.assessment.shotPlans.some(plan => plan.id === smallDeficitHelper.characterId),
            'smaller-deficit helper behind large-deficit helper stays charged instead of being batch-starved');

        // Tight maxFightSeconds between charged-helper fight and uncharged-helper fight proves
        // core supply failures and non-supply failures are never masked as raid_fight_too_long.
        const tightLimit = (chargedRef.assessment.seconds + physicalUncharged.assessment.seconds) / 2;
        assert(chargedRef.assessment.seconds < tightLimit && tightLimit < physicalUncharged.assessment.seconds,
            'tightLimit sits strictly between charged and uncharged helper fight durations');

        // Negative control: market too small for core itself stays raid_supplies_unavailable under tightLimit.
        Supply.useMarket(finiteMarket(Math.max(1, Math.floor(coreNeed / 4))));
        const starvedCore = Estimate.estimate([...emptyCore, ...richEmptyHelpers], spot, new Map(),
            { timestamp, clanId: 77, coreMemberIds: coreIds, fundSupplies: true, maxFightSeconds: tightLimit });
        assert.equal(starvedCore.assessment.ready, false);
        assert.equal(starvedCore.assessment.reason, 'raid_supplies_unavailable',
            'negative control: core shot shortage is not masked as raid_fight_too_long');

        // Negative control: bankrupt core stays raid_consumables_funds under tightLimit
        // even when a helper also fails funds (abundant market) or market stock is contended.
        const bankruptCore = emptyCore.map(state => ({ ...state, adena: 1, stats: { ...state.stats, money: [1, 0, 0, 0] } }));
        Supply.useMarket(restoreMarket);
        const bankruptAbundant = Estimate.estimate([...bankruptCore, ...richEmptyHelpers], spot, new Map(),
            { timestamp, clanId: 77, coreMemberIds: coreIds, fundSupplies: true, maxFightSeconds: tightLimit });
        assert.equal(bankruptAbundant.assessment.ready, false);
        assert.equal(bankruptAbundant.assessment.reason, 'raid_consumables_funds',
            'negative control: bankrupt core stays raid_consumables_funds under tightLimit');
        Supply.useMarket(finiteMarket(oneChargedTotal + 5));
        const bankruptContended = Estimate.estimate([...bankruptCore, ...richEmptyHelpers], spot, new Map(),
            { timestamp, clanId: 77, coreMemberIds: coreIds, fundSupplies: true, maxFightSeconds: tightLimit });
        assert.equal(bankruptContended.assessment.ready, false);
        assert(bankruptContended.assessment.reasons.includes('raid_consumables_funds')
            && bankruptContended.assessment.reason !== 'raid_fight_too_long',
        'negative control: bankrupt core is not masked as raid_fight_too_long when helpers also fail market supply');

        // Negative control: non-supply failure (tank survival) alongside helper supply contention is preserved.
        const lethalNpc = { ...npc, selfId: 9900861, stats: { ...npc.stats, pAtk: Number(npc.stats?.pAtk || 500) * 10 } };
        Data.npcs.push(lethalNpc);
        try {
            Supply.useMarket(finiteMarket(10));
            const nonSupplyResult = Estimate.estimate([...coreWithShots, ...richEmptyHelpers],
                { ...spot, id: 'raid:9900861', raidBossTemplateId: 9900861 }, new Map(),
                { timestamp, clanId: 77, coreMemberIds: coreIds, fundSupplies: true, maxFightSeconds: tightLimit });
            assert.equal(nonSupplyResult.assessment.ready, false);
            assert(nonSupplyResult.assessment.reasons.includes('raid_tank_survival')
                && nonSupplyResult.assessment.reason !== 'raid_fight_too_long',
            `negative control: non-supply failure is preserved alongside helper supply contention (got ${JSON.stringify(nonSupplyResult.assessment.reasons)})`);
        } finally {
            Data.npcs.pop();
        }
    } finally {
        Supply.useMarket(restoreMarket);
    }
}

const lifecycle = require('node:child_process').spawnSync(process.execPath, ['--require', require.resolve('./helpers/databaseIsolation'),
    require.resolve('./test_clan_full_raid_roster'), '--helpers'], { stdio: 'inherit', env: process.env });
assert.equal(lifecycle.status, 0, 'the expanded native roster passes atomic cold/hot opening and single reward regressions');
const forming = require('node:child_process').spawnSync(process.execPath, ['--require', require.resolve('./helpers/databaseIsolation'),
    require.resolve('./test_clan_full_raid_roster'), '--forms'], { stdio: 'inherit', env: process.env });
assert.equal(forming.status, 0, 'an expedition of forty far members forms through the worker');
console.log('PASS clan helper selection, party scope, ordinary attacks, recovery, main tank and expanded native lifecycle');
