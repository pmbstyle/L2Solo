'use strict';

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPartyGoalDeclaration', 'botPartyGoalDeclarations', 'botPartyGoalPeerKey',
    'botPartyGoalParticipation', 'botPartyGoalVerdictFree', 'botPartyGoalJoint'
])();
const TendencyRoll = require('../AI/TendencyRoll');
const PartyProgressComparison = require('./PartyProgressComparison');
const CraftMaterialParty = require('./CraftMaterialParty');
const ColdEconomyDecision = require('./ColdEconomyDecision');
const PartyStay = require('./PartyStay');
const Expedition = require('../../Clan/ClanRaidExpedition');
const Roles = invoke('GameServer/Bot/AI/BotRoles');

const positive = value => Math.max(0, Number(value) || 0);
const strOrUndef = v => (v ? String(v) : undefined);
function goalInput(state) {
    const plan = state.stats?.equipmentPlan, req = state.stats?.partyRequest || state.stats?.clanPartyObjective;
    return { characterId: Number(state.characterId), wishFocus0: strOrUndef(state.stats?.wishFocus?.[0]),
        requestSpotId: strOrUndef(req?.spotId), planNextSpotId: strOrUndef(plan?.next?.spotId), stateSpotId: strOrUndef(state.spotId),
        requestNpcId: Number(req?.npcId || 0), planNextNpcId: Number(plan?.next?.npcId || 0),
        requestItemId: Number(req?.itemId || 0), planNextItemId: Number(plan?.next?.itemId || 0),
        requestReason: strOrUndef(req?.reason), planStatus: strOrUndef(plan?.status) };
}
const mapGoal = (raw, stateSpotId) => ({ characterId: raw.characterId, wish: raw.wish ?? null,
    spotId: raw.spotId ?? stateSpotId, npcId: raw.npcId ?? null, itemId: raw.itemId ?? null, need: raw.need });
const declaration = state => mapGoal(addon.botPartyGoalDeclaration(goalInput(state)), state.spotId);
const purseMembers = (party, members) => Expedition.partyMembers(members, party, party.leaderId);

function groupContext(party, members, deps = {}) {
    const purse = purseMembers(party, members);
    return invoke('GameServer/Bot/Economy/EconomyContext').forGroup({ ...party,
        adena: purse.reduce((sum, member) => sum + positive(member.adena), 0) }, purse, deps);
}

function decide(state, peers, options = {}) {
    const economic = PartyProgressComparison.compare(state, peers, options);
    if (economic) return { ...economic, probability: economic.accept ? 1 : 0,
        roll: options.roll ?? 0.5, goal: declaration(state) };
    return participation(state, peers, { ...options,
        persona: options.persona || invoke('GameServer/Bot/AI/BotPersona').of(state),
        roll: options.roll ?? TendencyRoll.roll('party', state.characterId, peerKey(peers),
            state.stats?.partyRequest?.requestedAt || state.spotId || state.updatedAt) });
}

const peerKey = peers => addon.botPartyGoalPeerKey(peers.map(peer => Number(peer.characterId)));

function pending(party, members) {
    const goals = addon.botPartyGoalDeclarations(members.map(goalInput));
    return { objective: party.stats?.objective, memberGoals: goals.map((g, i) => mapGoal(g, members[i].spotId)) };
}

function joint(party, members, { context = null } = {}) {
    if (CraftMaterialParty.isObjective(party.stats?.objective)) return CraftMaterialParty.joint(party, members);
    const previous = party.stats?.objective, activity = context?.network?.activity;
    const res = addon.botPartyGoalJoint({
        memberInputs: members.map(goalInput),
        previousSpotId: strOrUndef(previous?.spotId),
        previousKeepExisting: Boolean(previous?.reason === require('./SevenSignsHunt').LEVELING || previous?.clanGoalKey || previous?.sourceKind === 'raid' || previous?.helpDeal),
        previousPriority: strOrUndef(previous?.priority),
        activity: activity ? { isHunting: activity.activity === 'hunting', spotId: strOrUndef(activity.spotId),
            npcId: Number(activity.npcId || 0), itemId: Number(activity.itemId || 0),
            nodeIndex: Number(String(activity.nodeKey).split(':')[0]) } : undefined
    });
    const memberGoals = res.memberGoals.map((g, i) => mapGoal(g, members[i].spotId));
    const objective = res.keepPrevious ? previous : res.objective ? { ...previous,
        ...(res.objective.characterId !== undefined ? { characterId: res.objective.characterId, wish: res.objective.wish ?? null, need: res.objective.need } : {}),
        spotId: res.objective.spotId ?? null, npcId: res.objective.npcId ?? null, itemId: res.objective.itemId ?? null,
        status: res.objective.status, priority: res.objective.priority, objectiveKey: res.objective.objectiveKey } : previous;
    return { objective, memberGoals, ...(context?.statsPacket || {}) };
}

function participation(state, peers, { persona, roll = 0.5, bonus = 0 } = {}) {
    const traits = persona?.traits || {};
    const res = addon.botPartyGoalParticipation({ declaration: goalInput(state),
        sociability: Number(traits.sociability ?? 0.5), empathy: Number(traits.empathy ?? 0.5),
        commitment: Number(traits.commitment ?? 0.5), roll: Number(roll), bonus: Number(bonus || 0) });
    return { accept: res.accept, probability: res.probability, roll: res.roll, goal: mapGoal(res.goal, state.spotId) };
}

const verdictFree = requested => addon.botPartyGoalVerdictFree(Boolean(requested?.clanGoalKey), strOrUndef(requested?.sourceKind));

function formingMembers(members, requested, options = {}) {
    if (verdictFree(requested)) return members;
    const roster = acceptedMembers(members, requested, options);
    return roster.every(member => Roles.isHealer(member)) ? [] : roster;
}

function acceptedMembers(members, requested, options) {
    members = members.filter(member => PartyStay.joins(member, { now: options.timestamp, bridgeReason: options.bridgeReason }));
    const filter = roster => {
        const prepared = PartyProgressComparison.prepare(roster, { objective: requested, ...options });
        return roster.filter(member => {
            const adventurer = invoke('GameServer/Bot/AI/PersonalGearProgression').adventurer(member);
            if (!adventurer && member.stats?.partyRequest?.priority === 'required') return true;
            if (adventurer && member.spotId && Number.isFinite(Number(member.stats?.classId ?? member.classId))
                && member.stats?.earning === undefined) {
                invoke('GameServer/Bot/Economy/EconomyDiagnostics').count('party_solo', 'none');
                return false;
            }
            const decision = decide(member, roster.filter(peer => peer !== member), { prepared, objective: requested, solo: options.solo });
            options.onReview?.(member, decision);
            return decision.accept;
        });
    };
    const accepted = filter(members);
    if (requested?.helpDeal && !accepted.some(member => Number(member.characterId) === Number(requested.helpDeal.payerId))) return [];
    if (accepted.length === members.length || accepted.length < 2 || members.every(member => !member.spotId)) return accepted;
    const confirmed = filter(accepted);
    return confirmed.length === accepted.length ? confirmed : [];
}

function formingVerdict(members, requested, { spots, timestamp = Date.now(), bridgeReason = null } = {}) {
    if (!verdictFree(requested)) spots ||= invoke('GameServer/Bot/Population/SpotProfiles').ensure();
    return judgeForming(members, requested, { spots, timestamp, bridgeReason });
}

function judgeForming(members, requested, { spots, timestamp, solo, bridgeReason }) {
    const Hunt = require('./SevenSignsHunt');
    const training = requested?.reason === Hunt.LEVELING;
    if (training) {
        members = members.filter(m => PartyStay.joins(m, { now: timestamp, bridgeReason }));
        if (members.length < 2) return { formingAccepted: [] };
    }
    const dungeon = Hunt.formation(members, requested, spots, timestamp);
    if (dungeon) {
        const roster = formingMembers(members, { ...requested, spotId: dungeon.id }, { spots, timestamp, solo, bridgeReason });
        if (roster.length === members.length || training && roster.length >= 2
            && Hunt.formation(roster, requested, [dungeon], timestamp)) return { formingSpotId: dungeon.id,
            formingAccepted: roster.map(member => Number(member.characterId)) };
    }
    if (training) return { formingAccepted: [] };
    if (!CraftMaterialParty.isObjective(requested)) return { formingAccepted: formingMembers(members, requested,
        { spots, timestamp, solo, bridgeReason }).map(member => Number(member.characterId)) };
    const decisions = new Map();
    const formed = new Set(formingMembers(members, requested, { spots, timestamp, solo, bridgeReason,
        onReview: (member, decision) => decisions.set(Number(member.characterId), decision) })
        .map(member => Number(member.characterId)));
    return { formingAccepted: members.map(member => Number(member.characterId))
        .filter(id => formed.has(id) && decisions.get(id)?.at === timestamp) };
}

function recruitment(party, members, { spots, timestamp = Date.now() } = {}) {
    const objective = party.stats?.objective;
    const prepared = PartyProgressComparison.prepare(members, { party, objective, spots, timestamp });
    const goals = CraftMaterialParty.isObjective(objective) ? CraftMaterialParty.needs(members, objective, party.stats.agreement) : null;
    return { objective, memberGoals: members.map(member => goals
        ? { characterId: Number(member.characterId), ...goals.find(goal => goal.characterId === Number(member.characterId)) }
        : declaration(member)),
    progressReviews: members.map(member => ({ characterId: Number(member.characterId),
        ...(PartyProgressComparison.compare(member, members.filter(peer => peer !== member), { prepared, party, objective })
            || { ...PartyProgressComparison.evaluate(), at: timestamp, soloSource: null, partySource: null }) })) };
}

const looked = new WeakMap();
function itemNeed(state, item, projected) {
    const bag = projected?.get(Number(state.characterId)) || state.inventory;
    let economy = looked.get(bag);
    if (!economy) looked.set(bag, economy = ColdEconomyDecision.economyFor({ ...state, inventory: bag }, { caller: 'item_need' }));
    return positive(economy.itemUsefulness(Number(item.selfId)));
}

module.exports = { declaration, pending, joint, participation, purseMembers, groupContext, decide, verdictFree, formingMembers, formingVerdict,
    recruitment, itemNeed };
