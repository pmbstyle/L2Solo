'use strict';
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botCraftPartyConstants', 'botCraftPartyMergeSortCamps',
    'botCraftPartyReviewKey', 'botCraftPartyEvalMaterial', 'botCraftPartyRemaining',
    'botCraftPartySupplyPauseEligible', 'botCraftPartyTargetNpc',
    'botCraftPartyDepartureAttempts', 'botCraftPartyJointStatus', 'botCraftPartySelectCoreIndices'
])();
const C = addon.botCraftPartyConstants();
const { maxSourceChecks: MAX_SOURCE_CHECKS, maxCamps: MAX_CAMPS, maxCore: MAX_CORE, maxMembers: MAX_MEMBERS } = C;
const sources = new WeakMap();
const positive = value => Math.max(0, Number(value) || 0);
const optNum = value => (value == null ? undefined : Number(value));
const optStr = value => (value == null ? undefined : String(value));
const isObjective = objective => objective?.materialParty === true && !objective.clanGoalKey;
const requestOf = state => (isObjective(state.stats?.partyRequest) ? state.stats.partyRequest : null);

function partySpoiler(members) {
    const member = members.slice(0, MAX_MEMBERS).find(state => invoke('GameServer/Bot/AI/BotRoles').isSpoiler(state));
    return member ? require('./ColdKillRewards').spoilerFor(member,
        { skills: require('./ColdCombatProfile').skillsFor(member) }) : null;
}

function campsFor(state, itemId, spots, spoiler, scan = null) {
    const Planner = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
    const index = Planner.sourceIndexFor(spots);
    const Table = invoke('GameServer/Bot/AI/SpotValueTable');
    const tableRole = Table.roleFor(state);
    let cache = sources.get(index);
    if (!cache) sources.set(index, cache = new Map());
    const key = `${itemId}:${state.level}:${tableRole}:${Number(spoiler)}:${Planner.rateProfileSignature()}`;
    const held = cache.get(key);
    if (held?.done) {
        cache.delete(key);
        cache.set(key, held);
        if (scan) scan.done = true;
        return held.rows;
    }
    const entries = index.get(itemId) || [];
    const end = Math.min((held?.cursor || 0) + MAX_SOURCE_CHECKS, entries.length);
    const incoming = [];
    for (let i = held?.cursor || 0; i < end; i++) {
        const entry = entries[i], npcId = Number(entry.reward.selfId), level = Number(entry.npcLevel);
        if (entry.spot.raidBoss || entry.kind === 'spoil' && !spoiler
            || level < state.level - 15 || level > state.level + 4
            || !Planner.isBotEligibleSourceNpcId(npcId)) continue;
        const yieldPerKill = Planner.itemDropYield(entry.reward, itemId, entry.kind,
            { npcLevel: level, killerLevel: state.level }).expectedYield;
        const rate = yieldPerKill * positive(entry.sourceCount) / Math.max(1, positive(entry.totalCount));
        if (!(rate > 0)) continue;
        incoming.push({ spotId: String(entry.spot.id), npcId, itemId: Number(itemId), sourceKind: String(entry.kind), rate,
            npcLevel: level, forecastKnown: Boolean(Table.value(entry.spot.id, tableRole, state.level, true)) });
    }
    const result = addon.botCraftPartyMergeSortCamps(held?.rows || [], incoming, MAX_CAMPS);
    cache.delete(key);
    if (cache.size >= 256) cache.delete(cache.keys().next().value);
    cache.set(key, { rows: result, cursor: end, done: end === entries.length });
    if (scan) scan.done = end === entries.length;
    return result;
}

function reviewKey(state, spots, attempts, timestamp) {
    const Routes = invoke('GameServer/Bot/AI/LevelingRoutes');
    const Rewards = require('../Economy/SpotRewardExpectation');
    return addon.botCraftPartyReviewKey({
        level: Number(state.level), classId: optNum(state.stats?.classId ?? state.classId),
        spoilSkillLevel: Number(Rewards.spoilSkillLevel(state)),
        buildFact: optNum(state.stats?.wishSections?.build),
        excludedSpotIds: [...invoke('GameServer/Bot/Population/SpotRiskPolicy').excludedSpotIdsForStates([state])].map(String),
        economicHunt: Boolean(invoke('GameServer/Bot/Economy/EquipmentIncomeRoute').economicHunt(state)),
        maxTargetLevel: optNum(Routes.safetyOptions(state, { timestamp, mode: 'solo' }).maxTargetLevel),
        isPartyGround: Boolean(invoke('GameServer/Bot/AI/BotHuntingGroundPolicy').isParty(state, { mode: 'solo' })),
        spotsLen: spots.length, attempts: Number(attempts)
    });
}

function request(state, plan, { spots = [], economy, memo = null, timestamp = Date.now() } = {}) {
    if (state.partyId || state.party?.partyId || state.level < 52 || !plan?.recipeId
        || !['active', 'deferred', 'blocked'].includes(plan.status) || plan.clanGoal
        || !spots.length || !economy) return null;
    const focus = economy.network?.focus?.[0];
    if (focus !== `power:${plan.target?.selfId}:${plan.target?.slot}`) return null;
    if (economy.network?.activity?.rootKey?.startsWith('stock:')) return null;
    const Index = require('../../Item/ItemTemplateIndex'), Data = invoke('GameServer/DataCache');
    const target = Index.find(Data.items, plan.target.selfId);
    if (!['b', 'a'].includes(target?.etc?.rank)) return null;
    const Progression = invoke('GameServer/Bot/AI/PersonalGearProgression');
    if (!Progression.adventurer(state) || Progression.marketOnly(state, target)) return null;
    const recipe = invoke('GameServer/Items/C4RecipeItems').resolveByRecipeId(plan.recipeId);
    const material = recipe?.materials?.find(row => row.selfId !== recipe.recipeItemId);
    if (!material || Index.find(Data.items, material.selfId)?.template?.kind !== 'Other.Material') return null;
    const activity = economy.network?.activity;
    const quote = economy.network?.plans?.get(`item:${material.selfId}`);
    const evalMat = addon.botCraftPartyEvalMaterial({
        materialAmount: Number(material.amount), outputAmount: Number(plan.outputAmount || 1),
        owned: Number(state.inventory?.[material.selfId]?.amount),
        incoming: Number(economy.stockFor?.(material.selfId, focus)?.incoming),
        hasActivity: Boolean(activity), activityFunding: Boolean(activity?.funding),
        activityRootKey: optStr(activity?.rootKey), focus, activityKind: optStr(activity?.activity),
        activityItemId: Number(activity?.itemId), materialId: Number(material.selfId),
        quoteKind: optStr(quote?.kind), quoteQuoted: Boolean(quote?.quoted),
        quoteAvailableUnits: Number(quote?.availableUnits), quoteBasePrice: Number(quote?.basePrice),
        quoteTripFees: Number(quote?.tripFees), quoteExecutable: Boolean(quote?.executable),
        quoteReadyHours: Number(quote?.readyHours), quoteTripHours: Number(quote?.tripHours)
    });
    if (!evalMat.eligible) return null;
    const { amount, requiredTotal } = evalMat;
    const materialCash = evalMat.materialCash ?? null;
    const materialSoloHours = evalMat.materialSoloHours ?? null;
    const heldRequest = requestOf(state);
    const previous = Number(heldRequest?.targetId) === Number(plan.target.selfId)
        && Number(heldRequest?.itemId) === Number(material.selfId) ? heldRequest : null;
    const key = reviewKey(state, spots, previous?.attempts, timestamp);
    if (previous && previous.materialKey === key) {
        const held = { ...previous };
        delete held.helpDeal;
        delete held.suspendedFor;
        return { ...held, status: 'open', amount, requiredTotal, materialCash, materialSoloHours };
    }
    const memoKey = `${key}:${plan.target.selfId}:${material.selfId}:${amount}`;
    const seq = Number(state.stats?.decisionSeq || 0), held = memo?.materialMemo;
    if (held?.key === memoKey && held.seq === seq && held.spots === spots) return null;
    const scan = { done: false };
    const noRequest = (kept = true) => {
        if (memo && kept) memo.materialMemo = { key: memoKey, seq, spots };
        return null;
    };
    const Profile = invoke('GameServer/Bot/Population/ColdCombatProfile');
    const spoiler = !!invoke('GameServer/Bot/Population/ColdKillRewards').spoilerFor(state, { skills: Profile.skillsFor(state) });
    const camps = campsFor(state, material.selfId, spots, spoiler, scan);
    if (!camps.length) return noRequest(scan.done);
    const Planner = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
    const allowed = Planner.sourceRouteReader(state, { timestamp, spots });
    const SpotIndex = invoke('GameServer/Bot/AI/SpotIndex');
    if (camps.some(row => allowed(SpotIndex.spotById(spots, row.spotId), row.npcId)
        && Planner.soloSafeForSource(state, row))) return noRequest();
    const selected = { ...camps[Number(previous?.attempts || 0) % camps.length] };
    delete selected.forecastKnown;
    return { status: 'open', priority: 'required', reason: 'craft_material', materialParty: true,
        objectiveKey: `craft-material:${selected.spotId}`, strategy: 'craft', ...selected,
        amount, requiredTotal, targetId: plan.target.selfId, materialCash, materialSoloHours,
        attempts: positive(previous?.attempts), materialKey: scan.done ? key : null };
}

function remaining(state, goal, inventory = state.inventory) {
    const plan = state.stats?.equipmentPlan;
    if (!goal || Number(plan?.target?.selfId) !== Number(goal.targetId) || plan.status === 'complete'
        || positive(inventory?.[goal.targetId]?.amount) > 0 || positive(inventory?.[plan.unseal?.sourceId]?.amount) > 0) return 0;
    let stored = 0;
    const Warehouse = invoke('GameServer/Bot/Economy/PersonalWarehouseIndex');
    if (Warehouse.ready() && Warehouse.hasItems(state)) {
        const policy = require('../Economy/CraftWarehousePolicy');
        if (policy.planFor(state)) stored = Number(policy.available({ ...state, inventory }, Object.values(Warehouse.inventory(state))).warehouse[goal.itemId] || 0);
    }
    return addon.botCraftPartyRemaining({
        hasGoal: true, planTargetId: Number(plan?.target?.selfId), goalTargetId: Number(goal.targetId),
        planStatus: optStr(plan.status), goalTargetOwned: Number(inventory?.[goal.targetId]?.amount),
        unsealSourceOwned: Number(inventory?.[plan.unseal?.sourceId]?.amount),
        requiredTotal: Number(goal.requiredTotal), itemOwned: Number(inventory?.[goal.itemId]?.amount),
        stored, hasQuota: goal.quota !== undefined, quota: Number(goal.quota), collected: Number(goal.collected)
    });
}

function supplyPause(state, plan, { economy } = {}) {
    const held = requestOf(state);
    const step = economy?.network?.activity?.rootKey || '';
    if (!held || !['open', 'closed'].includes(held.status) || !step.startsWith('stock:')
        || state.partyId || state.party?.partyId || state.activity === 'dead'
        || !plan?.recipeId || plan.clanGoal || plan.levelingRecovery
        || !['active', 'deferred', 'blocked'].includes(plan.status) || !plan.target) return null;
    const rem = remaining({ ...state, stats: { ...state.stats, equipmentPlan: plan } }, held);
    if (!(rem > 0)) return null;
    const incoming = positive(economy?.stockFor?.(held.itemId, `power:${held.targetId}:${plan.target.slot}`)?.incoming);
    return addon.botCraftPartySupplyPauseEligible({
        heldStatus: held.status, stepRootKey: step, hasParty: false,
        activity: optStr(state.activity), hasRecipe: true, hasClanGoal: false,
        levelingRecovery: false, planStatus: plan.status,
        remaining: rem, incoming, requiredTotal: Number(held.requiredTotal),
        owned: Number(state.inventory?.[held.itemId]?.amount)
    }) ? { ...held, status: 'closed', suspendedFor: step } : null;
}

function needs(members, objective, agreement) {
    const stored = agreement?.materialNeeds || members.map(state => ({ ...requestOf(state), characterId: state.characterId }));
    return stored.slice(0, MAX_MEMBERS).flatMap(goal => {
        const state = members.find(member => Number(member.characterId) === Number(goal.characterId));
        if (!state || goal.spotId !== objective?.spotId) return [];
        const amount = remaining(state, goal);
        return amount > 0 ? [{ ...goal, amount }] : [];
    });
}

function agreement(members, objective, previous = null) {
    const held = new Map((previous?.materialNeeds || []).slice(0, MAX_MEMBERS)
        .map(goal => [Number(goal.characterId), goal]));
    return { ...previous, mode: 'need', spoil: 'need', materialNeeds: members.slice(0, MAX_MEMBERS).flatMap(state => {
        const existing = held.get(Number(state.characterId));
        if (existing) return [{ ...existing }];
        const goal = requestOf(state);
        return goal?.status === 'open' && goal.spotId === objective.spotId && remaining(state, goal) > 0
            ? [{ characterId: Number(state.characterId), itemId: goal.itemId, targetId: goal.targetId,
                requiredTotal: goal.requiredTotal, spotId: goal.spotId, npcId: goal.npcId, sourceKind: goal.sourceKind,
                materialCash: goal.materialCash, materialSoloHours: goal.materialSoloHours, quota: goal.amount, collected: 0 }] : [];
    }) };
}

function departureRequest(party, state) {
    const goal = needs([state], party.stats.objective, party.stats.agreement)[0];
    if (!goal) return null;
    const req = { ...goal };
    delete req.characterId; delete req.quota; delete req.collected;
    const objective = { ...party.stats.objective };
    delete objective.helpDeal;
    return { ...objective, ...req, attempts: addon.botCraftPartyDepartureAttempts(Number(objective.attempts)) };
}

function joint(party, members) {
    const goals = needs(members, party.stats.objective, party.stats.agreement);
    return { objective: { ...party.stats.objective, status: addon.botCraftPartyJointStatus(goals.length) },
        memberGoals: members.map(member => ({ characterId: Number(member.characterId),
            ...goals.find(goal => goal.characterId === Number(member.characterId)) })) };
}

function target(party, members) {
    const rows = party.stats.pveEncounter ? [] : needs(members, party.stats.objective, party.stats.agreement);
    return addon.botCraftPartyTargetNpc(
        Boolean(party.stats.pveEncounter), Number(party.stats.materialTargetNpcId),
        Number(party.stats.objective.npcId), rows.map(row => Number(row.npcId)), Number(party.stats.fightsWon));
}

function selectMembers(candidates, { minSize = 2, maxSize = MAX_MEMBERS, levelRange = 4, timestamp = Date.now() } = {}) {
    const Composition = invoke('GameServer/Bot/Population/BackgroundPartyComposition');
    const closed = invoke('GameServer/Bot/Population/PartyRequestPlanner').closed;
    const Progression = invoke('GameServer/Bot/AI/PersonalGearProgression');
    const eligibleList = candidates.filter(state => state?.characterId && !state.stats?.coldCompetition?.wait
        && Progression.adventurer(state) && !closed(state));
    const { coreIndices, dedupedIndices } = addon.botCraftPartySelectCoreIndices(eligibleList.map(state => ({
        characterId: Number(state.characterId), eligible: true,
        isOpenMaterial: requestOf(state)?.status === 'open',
        spotId: optStr(requestOf(state)?.spotId), level: Number(state.level)
    })), Number(levelRange), Number(maxSize));
    if (!coreIndices.length) return [];
    const core = coreIndices.map(i => eligibleList[i]);
    const spotId = requestOf(core[0]).spotId;
    const supports = dedupedIndices.map(i => eligibleList[i])
        .filter(state => Composition.supportRole(state, requestOf(state) || state.stats?.clanPartyObjective));
    const recruits = Composition.selectRecruits(core, supports, { maxSize: Math.min(MAX_MEMBERS, maxSize), levelRange, timestamp });
    const members = [...core, ...recruits];
    if (members.length < minSize) return [];
    const spot = invoke('GameServer/Bot/Population/SpotProfiles').findById(spotId);
    return !spot || canHunt(members, spot) ? members : [];
}

function canHunt(members, spot, profiles = null, npcIds = null) {
    const Match = invoke('GameServer/Bot/AI/BotTargetMatchup');
    profiles ||= Match.stateProfiles(members[0], { mode: 'party', capacityStates: members, buffed: true });
    npcIds ||= [...new Set(members.map(member => Number(requestOf(member)?.npcId)).filter(Boolean))];
    const entries = (spot?.npcEntries || []).filter(entry => !npcIds.length || npcIds.includes(Number(entry.selfId)));
    if (!entries.length) return true;
    return entries.every(entry => Match.speciesPulls(profiles, entry, { soloSafety: true })?.canHunt !== false);
}

module.exports = { request, requestOf, isObjective, needs, remaining, supplyPause, selectMembers, canHunt,
    agreement, departureRequest, joint, target, campsFor, partySpoiler,
    MAX_SOURCE_CHECKS, MAX_CAMPS, MAX_CORE, MAX_MEMBERS };
