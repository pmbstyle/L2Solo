const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPartyBreakFloorNeed', 'botPartyBreakIsFloorReason', 'botPartyBreakCleanupFree',
    'botPartyBreakPendingIndexes', 'botPartyBreakCanMeet', 'botPartyBreakDepartureUntil',
    'botPartyBreakSameObjective', 'botPartyBreakTraceCommit'
])();
const SurvivalFloor = require('./SurvivalFloor');
const BotErrands = require('./BotErrands');
const CLEANUP_BUSY_FLAGS = ['marketReturn'];
const FLOOR_REASONS = ['inventory_capacity', 'inventory_overweight'];
const strOrUndef = v => (v ? String(v) : undefined);

const floorNeed = floor => {
    const reason = addon.botPartyBreakFloorNeed(strOrUndef(floor?.action), strOrUndef(floor?.reason));
    return reason ? { ...floor, reason } : null;
};
const countNeed = (member, now) => invoke('GameServer/Bot/Economy/ItemDisposition').inventoryCleanupNeed(member, { now });
const bagFact = (state, kitHashes = null) => SurvivalFloor.bagFloor(state, kitHashes)?.action === 'unload'
    ? 2 : Number(invoke('GameServer/Bot/Economy/ItemDisposition').cleanupCounted(state));
const cleanupDecision = (state, now) => (state.party?.partyId || state.partyId ? null : bagNeed(state, now));
function bagNeed(state, now) {
    const fact = bagFact(state);
    return fact === 2 ? floorNeed(SurvivalFloor.bagFloor(state)) : fact === 1 ? countNeed(state, now) : null;
}
function applyClear(state) {
    const clear = state?.stats?.bagClear;
    if (!clear) return state;
    require('../Situations').note('bag_clear:cold');
    return { ...state, inventory: require('./RoundLoot').removeFrom(state.inventory, clear.items),
        stats: { ...state.stats, bagClear: null } };
}
const cleanupFree = state => addon.botPartyBreakCleanupFree({
    hasState: Boolean(state), phase: strOrUndef(state?.phase), hasPartyId: Boolean(state?.party?.partyId || state?.partyId),
    partyMarketReturnReason: strOrUndef(state?.stats?.partyMarketReturn?.cleanupReason),
    hasTravel: Boolean(state?.stats?.travel), busyWithMarketReturn: Boolean(BotErrands.busyWith(state, CLEANUP_BUSY_FLAGS)),
    activity: strOrUndef(state?.activity)
});
const heldCleanup = state => (cleanupFree(state) ? state.stats?.cleanupDue || null : null);
const withoutStartedTrip = (before, resolved) => (before.activity === 'traveling' || resolved.activity !== 'traveling'
    ? resolved : { ...resolved, activity: before.activity, stats: { ...(resolved.stats || {}), travel: null } });
const cleanupGoal = need => invoke('GameServer/Bot/Goals/NeedsEvaluator').cleanupGoal(need);
const clanDuty = party => party?.stats?.objective?.priority === 'required' && !!party?.stats?.objective?.clanGoalKey;
const held = (token, now) => Number(token?.until) > now;
const sameTicket = (a, b) => String(a.partyId) === String(b.partyId) && a.startedAt === b.startedAt;

function pending(party, now = Date.now(), stateFor = () => null) {
    const values = Object.values(party?.stats?.marketAbsences || {});
    if (!values.length) return [];
    const entries = values.map(value => {
        const current = value?.cleanupReason === 'trade_meeting' ? stateFor(value.characterId)?.stats?.partyMarketReturn : null;
        return { until: Number(value?.until), cleanupReason: strOrUndef(value?.cleanupReason),
            hasCurrentTicket: Boolean(current), samePartyId: String(value?.partyId) === String(current?.partyId),
            sameStartedAt: value?.startedAt === current?.startedAt };
    });
    return addon.botPartyBreakPendingIndexes(entries, Number(now)).map(i => values[i]);
}

function canMeet(party, member, members, now, meetingId = null, stateFor = () => null) {
    const obj = party?.stats?.objective, id = Number(member?.characterId), roster = party?.memberIds || [];
    if (party?.status !== 'active' || Number(party.leaderId) === id
        || obj?.priority === 'required' || obj?.clanGoalKey || obj?.raidBoss || obj?.opportunisticRaid
        || ['raid', 'war'].includes(obj?.sourceKind) || require('./CraftMaterialParty').isObjective(obj)
        || party.stats?.forming || party.stats?.travel || party.stats?.warOperation || party.stats?.raidEncounter || party.stats?.pendingRecruits
        || party.stats?.agreement?.help?.status === 'funded' || !roster.includes(id) || (members || []).length !== roster.length
        || pending(party, now, stateFor).length > 0) return false;
    const { roleForState } = require('./BackgroundPartyComposition');
    return addon.botPartyBreakCanMeet({
        partyStatus: party.status, leaderId: Number(party.leaderId), memberId: id,
        memberRole: roleForState(member), objectivePriority: strOrUndef(obj?.priority),
        hasClanGoalKey: false, hasRaidBoss: false, hasOpportunisticRaid: false,
        objectiveSourceKind: strOrUndef(obj?.sourceKind), isMaterialObjective: false,
        hasForming: false, hasTravel: false, hasWarOperation: false, hasRaidEncounter: false,
        hasPendingRecruits: false, helpStatus: strOrUndef(party.stats?.agreement?.help?.status),
        hasPendingAbsence: false, memberInRoster: true, rosterLen: roster.length,
        partyMinSize: Number(invoke('GameServer/Bot/Population/PopulationConfig').partyMinSize),
        members: members.map(s => ({ exists: Boolean(s), characterId: Number(s?.characterId),
            samePartyId: Boolean(s) && (s.party?.partyId || s.partyId) === party.partyId,
            phase: strOrUndef(s?.phase), hp: Number(s?.vitals?.hp ?? s?.hp), activity: strOrUndef(s?.activity),
            hasTravel: Boolean(s?.stats?.travel), hasPvpEncounter: Boolean(s?.stats?.pvpEncounter),
            hasPlayerPartyTakeover: Boolean(s?.stats?.playerPartyTakeover), hasPartyMarketReturn: Boolean(s?.stats?.partyMarketReturn),
            hasTradeMeeting: Boolean(s?.stats?.tradeMeeting), sameMeetingId: s?.stats?.partyMeeting === meetingId,
            role: s ? roleForState(s) : 'dps' }))
    });
}

function meetingDeparture(party, member, now) {
    return {
        token: { partyId: party.partyId, characterId: member.characterId, until: addon.botPartyBreakDepartureUntil(now),
            objective: party.stats?.objective, startedAt: now, cleanupReason: 'trade_meeting' },
        marketReturn: { loc: member.loc, regionName: member.currentRegion, spotId: member.spotId }
    };
}
function goal(party, member, now, need = undefined) {
    const bag = need === undefined ? bagNeed(member, now) : need;
    return addon.botPartyBreakIsFloorReason(strOrUndef(bag?.reason)) ? { ...cleanupGoal(bag), status: 'active' } : null;
}
function departure(party, member, travel, now, given = undefined) {
    const need = given === undefined ? bagNeed(member, now) : given;
    const token = { partyId: party.partyId, characterId: member.characterId, until: addon.botPartyBreakDepartureUntil(now),
        objective: { ...party.stats.objective }, startedAt: now, cleanupReason: need?.reason, slots: need?.slots, limit: need?.limit };
    return { ...travel, stats: { ...travel.stats, partyMarketReturn: token, clanPartyObjective: token.objective } };
}
const sameObjective = (party, token) => addon.botPartyBreakSameObjective({
    cleanupReason: strOrUndef(token?.cleanupReason), samePartyId: party?.partyId === token?.partyId,
    partyObjectiveKey: String(party?.stats?.objective?.objectiveKey || ''),
    tokenObjectiveKey: String(token?.objective?.objectiveKey || ''),
    sameClanGoalKey: party?.stats?.objective?.clanGoalKey === token?.objective?.clanGoalKey
});

function traceCommitted(previous, state, now = Date.now()) {
    const before = previous.stats?.partyMarketReturn || null, after = state.stats?.partyMarketReturn || null;
    if (!before && !after || before && after && sameTicket(before, after)) return;
    const Trace = require('../DecisionTrace'), bot = Number(state.characterId);
    const party = before ? invoke('GameServer/Bot/Population/BackgroundPartyState').find(before.partyId) : null;
    const res = addon.botPartyBreakTraceCommit({
        hasBefore: Boolean(before), hasAfter: Boolean(after), sameTicket: Boolean(before && after && sameTicket(before, after)),
        beforeUntil: Number(before?.until), beforeStartedAt: Number(before?.startedAt),
        beforePartyId: String(before?.partyId || ''), afterPartyId: String(after?.partyId || ''),
        afterCleanupReason: strOrUndef(after?.cleanupReason),
        stateSamePartyAsBefore: Boolean(before && String(state.party?.partyId || state.partyId || '') === String(before.partyId)),
        stateActivity: strOrUndef(state.activity), partyExists: Boolean(party), partyStatus: strOrUndef(party?.status),
        sameObjective: Boolean(before && party && sameObjective(party, before)), now: Number(now)
    });
    if (res.traceBefore) {
        if (res.expired) require('../Situations').note('party:stay_trip:expired');
        Trace.record({ kind: 'party', bot, party: String(before.partyId), phase: 'stay_trip',
            outcome: res.beforeOutcome, reason: res.beforeReason ?? undefined, durationMs: res.beforeDurationMs ?? undefined });
    }
    if (res.traceAfter) Trace.record({ kind: 'party', bot, party: String(after.partyId), phase: 'stay_trip', outcome: 'left', reason: after.cleanupReason });
}
function stats(party, departed) {
    const token = departed?.stats?.partyMarketReturn;
    return token ? { marketAbsences: { ...party.stats?.marketAbsences, [departed.characterId]: token } } : {};
}
const ready = state => !!state?.stats?.partyMarketReturn && !state.party?.partyId && !state.partyId
    && !state.stats?.travel && !state.stats?.marketReturn && ['hunting', 'party_wait', 'grouped'].includes(state.activity);

module.exports = { bagNeed, bagFact, cleanupDecision, applyClear, cleanupFree, heldCleanup, withoutStartedTrip, clanDuty, held, pending,
    goal, departure, canMeet, meetingDeparture, sameObjective, traceCommitted, stats, ready, FLOOR_REASONS };
