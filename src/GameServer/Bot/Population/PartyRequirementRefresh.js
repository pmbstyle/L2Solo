'use strict';

function acquisitionRequirementKey(plan) {
    return JSON.stringify({
        status: plan?.status || null,
        strategy: plan?.strategy || null,
        partyNeed: plan?.partyNeed || (plan?.requiresParty ? 'required' : 'solo_ok'),
        partyNeedReason: plan?.partyNeedReason || null,
        requiresParty: Boolean(plan?.requiresParty),
        target: Number(plan?.target?.selfId || 0),
        nextSpot: plan?.next?.spotId || null,
        nextNpc: Number(plan?.next?.npcId || 0),
        nextItem: Number(plan?.next?.itemId || 0)
    });
}

function acquisitionFallbackEvent(state, previousPlan, failure, nextPlan) {
    return {
        type: 'gear_acquisition_fallback',
        summary: `${state.name} abandoned an unproductive ${previousPlan?.target?.name || `item ${failure.targetId}`} drop route`,
        weight: 3,
        meta: {
            reason: failure.reason,
            targetId: failure.targetId,
            npcId: failure.npcId,
            resolves: failure.resolves,
            targetKills: failure.targetKills,
            nextStrategy: nextPlan?.strategy
        }
    };
}

// A plan the member's row takes in place of its own: neither its clan-locked plan
// stands against it (GearAcquisitionPlanner.clanPlanKeptAgainst) nor does it serve
// another clan's goal (ClanMembershipPolicy.foreignGoal). A clan write landing after
// the worker read moves the member's revision: the commit carrying the plan is refused.
let GearAcquisitionPlannerMod = null, ClanMembershipPolicyMod = null, GearPlanSelectionMod = null, PartyRequestPlannerMod = null, PartyStayMod = null;
function mayHold(member, plan) {
    return !(GearAcquisitionPlannerMod ||= require('../AI/GearAcquisitionPlanner')).clanPlanKeptAgainst(member, plan)
        && !(ClanMembershipPolicyMod ||= require('../../Clan/ClanMembershipPolicy')).foreignGoal(member, plan);
}

// The member's plan at its party's re-plan: the selection's, unless the member may
// not hold it; then its current plan stands (nothing to write, the party's objective
// follows the plans held). A refused selection carries no replan context: its failure
// belongs to the plan not taken.
function plan(state, options) {
    const current = state.stats?.equipmentPlan;
    const selection = (GearPlanSelectionMod ||= require('../AI/GearPlanSelection')).selectAcquisitionPlan(state, current, options);
    return mayHold(state, selection.acquisitionPlan) ? selection : { acquisitionPlan: current };
}

// The party's objective after its members' re-plan: the one of the first member whose
// plan needs a party, else of the first holding one (PartyRequestPlanner.memberObjective:
// its open request, its clan's call, its plan); none when no member holds one.
// acquisitionGoal: that member's active plan.
function partyObjective(members, current = null) {
    const Request = (PartyRequestPlannerMod ||= require('./PartyRequestPlanner')), Stay = (PartyStayMod ||= require('./PartyStay'));
    const owner = members.find(member => Stay.needsParty(member.stats?.equipmentPlan) && Request.memberObjective(member))
        || members.find(member => Request.memberObjective(member));
    // Joining cleared the volunteers' individual LFPs. Keep the shared
    // room until a real duty replaces it or the party route ends it.
    const training = current?.reason === require('./SevenSignsHunt').LEVELING ? current : null;
    return { objective: owner ? Request.memberObjective(owner) : training,
        acquisitionGoal: owner?.stats?.equipmentPlan?.status === 'active' ? owner.stats.equipmentPlan : null };
}

module.exports = { acquisitionRequirementKey, acquisitionFallbackEvent, mayHold, plan, partyObjective };
