const loadNative = require('../../NativeAddon').createRequiredLoader([
    'clanGoalOperationMembers', 'clanGoalHasReadyRoles', 'clanGoalOperationLevelThreshold',
    'clanGoalPlanCandidates', 'clanGoalSelectExecutionPlan', 'clanGoalBuildShape', 'clanGoalMergeReplanReasons'
]);
const ClanPolicy = invoke('GameServer/Clan/ClanSimulationPolicy');
const Config = invoke('GameServer/Clan/ClanSimulationConfig');

const num = (v, fallback = 0) => { const p = Number(v); return Number.isFinite(p) ? p : fallback; };
const operationAvailable = (member) => member?.phase === 'cold' && !member?.partyId;
const packMembers = (members) => members.map((m) => {
    const available = operationAvailable(m);
    return { id: num(m?.characterId ?? m?.id), role: available ? ClanPolicy.rosterRole(m) : '', level: num(m?.level), available };
});

const operationMembers = (members = [], limit = Config.operationMaxMembers) =>
    loadNative().clanGoalOperationMembers(packMembers(members), Number(limit), Number(Config.operationMaxMembers));
const hasReadyRoles = (members = []) =>
    loadNative().clanGoalHasReadyRoles(packMembers(members), Config.operationMinMembers >>> 0);
const operationLevelThreshold = (sourceLevel, maxGap = Config.operationMaxTargetLevelGap) =>
    loadNative().clanGoalOperationLevelThreshold(Number(sourceLevel), Number(maxGap));
const levelReadyMembers = (members = [], sourceLevel, maxGap = Config.operationMaxTargetLevelGap) => {
    const threshold = operationLevelThreshold(sourceLevel, maxGap);
    return members.filter((member) => operationAvailable(member) && num(member.level) >= threshold);
};
const hasLevelReadyMembers = (members = [], sourceLevel, maxGap = Config.operationMaxTargetLevelGap) =>
    levelReadyMembers(members, sourceLevel, maxGap).length >= Config.operationMinMembers;

const numUndef = (v) => (v === undefined ? undefined : Number(v));
const packPlanCtx = (c = {}) => ({
    progress: numUndef(c.progress), required: numUndef(c.required), warehouse: numUndef(c.warehouse),
    marketOffer: Boolean(c.marketOffer), marketDemandFresh: Boolean(c.marketDemandFresh),
    craftReady: Boolean(c.craftReady), partyReady: Boolean(c.partyReady), leveling: Boolean(c.leveling),
    sourceNpcId: numUndef(c.sourceNpcId), beneficiaryId: numUndef(c.beneficiaryId)
});
const packBuildCtx = (c = {}) => ({
    ...packPlanCtx(c), levelingTargetLevel: numUndef(c.levelingTargetLevel), levelingProgress: numUndef(c.levelingProgress),
    itemId: numUndef(c.itemId), itemName: c.itemName ? String(c.itemName) : undefined, sourceLevel: numUndef(c.sourceLevel)
});

const planCandidates = (goal, context = {}, options = {}) =>
    loadNative().clanGoalPlanCandidates(String(goal?.type || ''), packPlanCtx(context), (options.avoidPlans || []).map(String));

function selectExecutionPlan(goal, context = {}, options = {}) {
    const p = loadNative().clanGoalSelectExecutionPlan(
        String(goal?.type || ''), packPlanCtx(context), num(options.timestamp, Date.now()), (options.avoidPlans || []).map(String)
    );
    return { kind: p.kind, sourceId: p.sourceId ?? null, beneficiaryId: p.beneficiaryId ?? null, selectedAt: p.selectedAt, reasonCode: p.reasonCode };
}

function buildGoal(clan = {}, context = {}, previousGoal = null, options = {}) {
    const timestamp = num(options.timestamp, Date.now());
    const s = loadNative().clanGoalBuildShape(Number(clan.level), packBuildCtx(context));
    const target = s.goalType === 'level'
        ? { level: s.targetLevel }
        : { itemId: s.targetItemId, itemName: s.targetItemName, ...(s.targetSourceLevel !== undefined ? { sourceLevel: s.targetSourceLevel } : {}) };
    const sameTarget = Boolean(previousGoal) && previousGoal.type === s.goalType
        && JSON.stringify(previousGoal.target || {}) === JSON.stringify(target);
    const plan = selectExecutionPlan({ type: s.goalType }, s, { timestamp, avoidPlans: options.avoidPlans || [] });
    const members = s.goalType === 'item' ? (context.operationMembers || clan.members || []) : (clan.members || []);
    return {
        type: s.goalType, target, required: s.required, progress: s.progress, plan,
        assignedMemberIds: s.goalType === 'item' && plan.kind !== 'prepare' ? operationMembers(members, Config.operationMaxMembers) : [],
        partyId: null,
        catastrophicFailures: sameTarget ? num(previousGoal.catastrophicFailures) : 0,
        status: s.progress >= s.required ? 'completed' : plan.kind === 'prepare' ? 'preparing' : 'executing',
        reasonCodes: plan.reasonCode ? [plan.reasonCode] : [],
        createdAt: sameTarget ? num(previousGoal.createdAt, timestamp) : timestamp,
        updatedAt: timestamp
    };
}

function replanGoal(goal = {}, context = {}, reasonCode, options = {}) {
    const failures = num(goal.catastrophicFailures) + 1;
    const avoidPlans = failures >= Math.max(1, num(options.failureThreshold, 5)) && goal.plan?.kind ? [goal.plan.kind] : [];
    const next = buildGoal({ level: num(context.level, 2), members: context.members || [] }, {
        ...context, progress: num(goal.progress), required: num(goal.required),
        itemId: num(goal.target?.itemId), itemName: goal.target?.itemName,
        sourceNpcId: num(context.sourceNpcId), beneficiaryId: num(context.beneficiaryId)
    }, goal, { ...options, avoidPlans });
    next.catastrophicFailures = failures;
    next.reasonCodes = loadNative().clanGoalMergeReplanReasons(
        (goal.reasonCodes || []).filter(Boolean).map(String), reasonCode ? String(reasonCode) : undefined
    );
    next.status = next.plan.kind === 'prepare' ? 'preparing' : 'executing';
    return next;
}

function goalEquivalent(left, right) {
    const comparable = (goal) => {
        if (!goal) return null;
        const copy = JSON.parse(JSON.stringify(goal));
        delete copy.createdAt; delete copy.updatedAt;
        if (copy.plan) delete copy.plan.selectedAt;
        return copy;
    };
    return JSON.stringify(comparable(left)) === JSON.stringify(comparable(right));
}

module.exports = {
    buildGoal, goalEquivalent, hasReadyRoles, hasLevelReadyMembers, levelReadyMembers,
    operationLevelThreshold, operationAvailable, operationMembers, planCandidates, replanGoal, selectExecutionPlan
};
