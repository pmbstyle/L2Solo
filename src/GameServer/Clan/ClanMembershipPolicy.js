'use strict';

const addon = require('../../NativeAddon').createRequiredLoader([
    'clanMembershipReconcileState',
    'clanMembershipActiveGoalKeys', 'clanMembershipActiveRaidGoalKeys',
    'clanMembershipReconcileGoals', 'clanMembershipPreserveGoalInvalidation'
])();

const str = (v) => (typeof v === 'string' ? v : '');
const foreignGoal = (state, plan, clanId = Number(state?.stats?.clanId || 0)) =>
    Number(plan?.clanGoal?.clanId || 0) > 0 && Number(plan.clanGoal.clanId) !== clanId;

function reconcileState(state, clanId = Number(state?.stats?.clanId || 0)) {
    const current = state.stats || {};
    const planClanId = Number(current.equipmentPlan?.clanGoal?.clanId || 0);
    const requestClanId = Number(current.partyRequest?.clanId || 0);
    const hasObjective = Boolean(current.clanPartyObjective);
    const objectiveClanId = hasObjective ? Number(current.clanPartyObjective.clanId) : 0;
    if (Number(current.clanId || 0) === clanId
        && !(planClanId > 0 && planClanId !== clanId)
        && !(requestClanId > 0 && requestClanId !== clanId)
        && !(hasObjective && objectiveClanId !== clanId)) return state;
    const d = addon.clanMembershipReconcileState({
        activity: str(state.activity),
        currentClanId: Number(current.clanId || 0),
        targetClanId: clanId === null ? NaN : Number(clanId),
        planClanId,
        requestClanId,
        hasObjective,
        objectiveClanId,
        travelReason: str(current.travel?.reason),
        hasCraftShop: Boolean(current.craftShop),
        hasCraftStation: Boolean(current.craftStationId)
    });
    if (!d.changed) return state;
    const stats = { ...current, clanId };
    if (d.clearEquipmentPlan) delete stats.equipmentPlan;
    if (d.clearCraftReturn) delete stats.craftReturn;
    if (d.clearClanMaterialDemand) delete stats.clanMaterialDemand;
    if (d.clearTravel) delete stats.travel;
    if (d.clearPartyRequest) delete stats.partyRequest;
    if (d.clearClanPartyObjective) delete stats.clanPartyObjective;
    return { ...state, activity: d.nextActivity ?? state.activity, stats };
}

const reconcileParty = (party) => party;
const activeGoalKeys = (clanState = {}) => new Set(addon.clanMembershipActiveGoalKeys(
    [clanState?.goal, clanState?.productionGoal].map((g) => ({
        goalKey: g?.goalKey ? String(g.goalKey) : '', status: str(g?.status)
    }))
));

const activeRaidGoalKeys = (parties = []) => new Set(addon.clanMembershipActiveRaidGoalKeys(
    (parties || []).map((p) => ({
        status: str(p?.status), sourceKind: str(p?.stats?.objective?.sourceKind),
        raidBoss: p?.stats?.objective?.raidBoss === true,
        raidPrepStatus: str(p?.stats?.raidPreparation?.status),
        raidEncounterStatus: str(p?.stats?.raidEncounter?.status),
        minPartySize: Number(p?.stats?.objective?.minPartySize) || 7,
        memberCount: Array.isArray(p?.memberIds) ? p.memberIds.length : 0,
        clanGoalKey: p?.stats?.objective?.clanGoalKey ? String(p.stats.objective.clanGoalKey) : ''
    }))
));

function reconcileGoals(state, keys) {
    const current = state.stats || {};
    const d = addon.clanMembershipReconcileGoals({
        activity: str(state.activity),
        planGoalKey: current.equipmentPlan?.clanGoal?.goalKey ? String(current.equipmentPlan.clanGoal.goalKey) : '',
        hasPlanClanGoal: Boolean(current.equipmentPlan?.clanGoal),
        objectiveGoalKey: current.clanPartyObjective?.clanGoalKey ? String(current.clanPartyObjective.clanGoalKey) : '',
        hasObjective: Boolean(current.clanPartyObjective),
        requestGoalKey: current.partyRequest?.clanGoalKey ? String(current.partyRequest.clanGoalKey) : '',
        hasRequest: Boolean(current.partyRequest),
        travelReason: str(current.travel?.reason),
        hasCraftShop: Boolean(current.craftShop),
        hasCraftStation: Boolean(current.craftStationId),
        hasPartyId: Boolean(state.partyId || state.party?.partyId)
    }, Array.from(keys || []).filter(Boolean).map(String));
    if (!d.changed) return state;
    const stats = { ...current };
    if (d.clearEquipmentPlan) delete stats.equipmentPlan;
    if (d.clearCraftReturn) delete stats.craftReturn;
    if (d.clearTravel) delete stats.travel;
    if (d.clearClanPartyObjective) delete stats.clanPartyObjective;
    if (d.clearPartyRequest) delete stats.partyRequest;
    if (d.clearClanMaterialDemand) delete stats.clanMaterialDemand;
    return { ...state, activity: d.nextActivity ?? state.activity, stats };
}

function preserveGoalInvalidation(state, current = {}) {
    const curVer = Number(current.clanGoalInvalidationVersion || 0);
    const stVer = Number(state.stats?.clanGoalInvalidationVersion || 0);
    if (curVer <= stVer) return state;
    const d = addon.clanMembershipPreserveGoalInvalidation(
        curVer, stVer, str(state.stats?.travel?.reason), Boolean(current.equipmentPlan)
    );
    if (!d.apply) return state;
    const stats = { ...state.stats };
    for (const key of d.copyKeys) {
        if (Object.hasOwn(current, key)) stats[key] = current[key];
        else delete stats[key];
    }
    if (d.clearTravel) delete stats.travel;
    return { ...state, activity: d.nextActivity ?? state.activity, stats };
}

module.exports = {
    foreignGoal, reconcileState, reconcileParty, activeGoalKeys, activeRaidGoalKeys,
    reconcileGoals, preserveGoalInvalidation
};
