'use strict';
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPartyReqSeeksParty', 'botPartyReqSeeksProgress', 'botPartyReqMeetsAtSpot',
    'botPartyReqMeetingKey', 'botPartyReqIsClosed', 'botPartyReqFormingSkips',
    'botPartyReqLimitsForObjective', 'botPartyReqObjectiveSpot', 'botPartyReqObjectiveForPlan',
    'botPartyReqProgressAskKey', 'botPartyReqEligible', 'botPartyReqFinalizeRequest',
    'botPartyReqSelectStateObjective', 'botPartyReqTraceCommit'
])();
const Config = invoke('GameServer/Bot/Population/PopulationConfig');
const Material = require('./CraftMaterialParty');
const Diagnostics = require('../Economy/EconomyDiagnostics');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const Dungeon = require('./SevenSignsHunt');
const Trace = require('../DecisionTrace');

const NO_SOLO_GROUND = 'no_solo_ground';
const PARTY_PROGRESS = 'party_progress';
const optStr = value => (value == null ? undefined : String(value));
const optNum = value => (value == null ? undefined : Number(value));

function supportWithoutGround(state, spots, earning = state?.stats?.earning, plan = state?.stats?.equipmentPlan) {
    if (!earning || !(Roles.isHealer(state) || Roles.canBuff(state))) return false;
    if (plan?.status === 'active' && plan.next?.spotId) return false;
    const spot = earning.spotId ? invoke('GameServer/Bot/AI/SpotIndex').spotById(spots, earning.spotId) : null;
    return !spot || !invoke('GameServer/Bot/Population/BotRoute').soloLevelFits(state, spot,
        invoke('GameServer/Bot/AI/LevelingRoutes').targetLevelForState(state, { mode: 'solo' }));
}

const seeksParty = state => addon.botPartyReqSeeksParty(
    optStr(state?.stats?.partyRequest?.status), optStr(state?.stats?.partyRequest?.reason));

function seekObjective(state, previous, { spots, timestamp, economy = null, plan }) {
    if (state?.party?.partyId || !supportWithoutGround(state, spots, economy?.statsPacket?.earning || state?.stats?.earning, plan)) return null;
    const held = previous?.reason === NO_SOLO_GROUND && previous.status === 'open' ? previous.spotId : null;
    const searched = held ? null : invoke('GameServer/Bot/Population/SpotProfiles').findForState({ ...state, spotId: null,
        stats: Object.fromEntries(Object.entries(state.stats || {}).filter(([key]) => key !== 'equipmentPlan')) },
    { profiles: spots, mode: 'party', timestamp });
    const spotId = held || searched?.id || null;
    if (!spotId) return null;
    return { status: 'open', priority: 'preferred', objectiveKey: `spot:${spotId}`, reason: NO_SOLO_GROUND,
        spotId, npcId: null, itemId: null, targetId: null };
}

function progressAskKey(state, earning) {
    const stats = state.stats || {}, traits = invoke('GameServer/Bot/AI/BotPersona').of(state)?.traits || {};
    const goal = row => (row ? {
        spotId: optStr(row.spotId), npcId: optNum(row.npcId), itemId: optNum(row.itemId),
        stratOrKind: optStr(row.strategy ?? row.kind), amount: optNum(row.amount)
    } : undefined);
    return addon.botPartyReqProgressAskKey({
        classId: optNum(stats.classId ?? state.classId), level: Number(state.level),
        earningAt: optNum(earning.at), earningSpotId: optStr(earning.spotId),
        sociability: optNum(traits.sociability), caution: optNum(traits.caution),
        resilience: optNum(traits.resilience), understanding: optNum(traits.understanding),
        affordAt: optNum(stats.wishSections?.affordAt?.at), affordKind: optStr(stats.wishSections?.affordAt?.kind),
        wishFocus: optStr(stats.wishFocus?.[0]), planNext: goal(stats.equipmentPlan?.next),
        reqGoal: goal(meetsAtSpot(stats.partyRequest) ? null : stats.partyRequest)
    });
}

function progressObjective(state, { spots, timestamp, economy = null, memo = null }) {
    const earning = economy?.statsPacket?.earning || state?.stats?.earning;
    const spotId = earning?.spotId;
    if (!spotId) return null;
    const asked = earning === state.stats.earning ? state : { ...state, stats: { ...state.stats, earning } };
    const key = progressAskKey(asked, earning);
    let held = memo?.progressAsk;
    if (held?.key === key && held.spots === spots) Diagnostics.count('party_ask', 'held', held.accept ? 'party' : 'solo');
    else {
        const Progress = require('./PartyProgressComparison');
        const partner = Progress.partnerFor(asked);
        const verdict = partner && Progress.compare(asked, [partner], { spots, timestamp, objective: { spotId } });
        held = { key, spots, accept: !!verdict?.accept };
        if (memo) memo.progressAsk = held;
        Diagnostics.count('party_ask', 'decided', verdict?.reason || 'no_partner');
    }
    if (!held.accept) return null;
    return { status: 'open', priority: 'preferred', objectiveKey: `spot:${spotId}`, reason: PARTY_PROGRESS,
        spotId, npcId: null, itemId: null, targetId: null };
}

const seeksProgress = state => addon.botPartyReqSeeksProgress(
    optStr(state?.stats?.partyRequest?.status), optStr(state?.stats?.partyRequest?.reason), Dungeon.LEVELING);

function meetingKey(objective, level, spots) {
    if (objective?.status !== 'open' || (objective.reason !== NO_SOLO_GROUND && objective.reason !== PARTY_PROGRESS)) return null;
    const center = invoke('GameServer/Bot/AI/SpotIndex').spotById(spots, objective.spotId)?.center;
    const region = center ? invoke('GameServer/World/TownRespawn').getRegionGroup(center.locX, center.locY, center.locZ) : null;
    const range = invoke('GameServer/Bot/Population/BackgroundPartyComposition').DEFAULT_LEVEL_RANGE;
    return addon.botPartyReqMeetingKey(optStr(objective.status), optStr(objective.reason),
        optStr(region), Number(level), Number(range)) ?? null;
}

const meetsAtSpot = objective => addon.botPartyReqMeetsAtSpot(
    optStr(objective?.reason), optStr(objective?.kind), Dungeon.LEVELING);

const closed = state => addon.botPartyReqIsClosed(optStr(state?.stats?.partyRequest?.status));

const formingSkips = state => addon.botPartyReqFormingSkips(
    optStr(state?.stats?.equipmentPlan?.strategy),
    Boolean(invoke('GameServer/Bot/AI/BotServiceIdentity').isStaticService(state)));

function limitsForObjective(objective = null, defaults = {}) {
    const fullRosterCapacity = !objective?.opportunisticRaid && objective?.fullRoster
        ? Number(require('../../Clan/ClanRaidExpedition').capacity(objective.fullRoster)) : undefined;
    const res = addon.botPartyReqLimitsForObjective({
        opportunisticRaid: objective?.opportunisticRaid === true,
        fullRosterCapacity, clanOperation: optStr(objective?.clanOperation),
        clanId: Number(objective?.clanId || 0),
        objMaxPartySize: Number(objective?.maxPartySize), objMinPartySize: Number(objective?.minPartySize),
        objLevelRange: Number(objective?.levelRange),
        defaultMaxSize: optNum(defaults.maxSize), defaultMinSize: optNum(defaults.minSize),
        defaultLevelRange: optNum(defaults.levelRange),
        configMaxSize: Number(Config.partyMaxSize), configMinSize: Number(Config.partyMinSize)
    });
    const clanEquipment = objective?.clanOperation === 'equipment' && Number(objective?.clanId || 0) > 0;
    const levelRange = !objective?.opportunisticRaid && !objective?.fullRoster && !clanEquipment
        ? defaults.levelRange : (res.levelRange ?? null);
    return { maxSize: res.maxSize, minSize: res.minSize, levelRange };
}

const objectiveSpot = (state, objective = null) => addon.botPartyReqObjectiveSpot(
    optStr(objective?.spotId), optStr(state?.stats?.equipmentPlan?.status),
    optStr(state?.stats?.equipmentPlan?.next?.spotId), optStr(state?.spotId)) ?? null;

function partyObjectiveForPlan(plan) {
    if (!plan) return null;
    const out = addon.botPartyReqObjectiveForPlan({
        status: optStr(plan.status), nextSpotId: optStr(plan.next?.spotId),
        clanPartyNeed: optStr(plan.clanGoal?.partyNeed), planPartyNeed: optStr(plan.partyNeed),
        requiresParty: Boolean(plan.requiresParty), strategy: optStr(plan.strategy),
        nextItemId: Number(plan.next?.itemId), targetSelfId: Number(plan.target?.selfId),
        nextNpcId: Number(plan.next?.npcId), partyNeedReason: optStr(plan.partyNeedReason),
        clanId: Number(plan.clanGoal?.clanId), clanGoalKey: optStr(plan.clanGoal?.goalKey),
        partyPreference: optStr(plan.clanGoal?.partyPreference)
    });
    if (!out) return null;
    return {
        status: out.status, priority: out.priority, objectiveKey: out.objectiveKey, reason: out.reason,
        partyNeedReason: out.partyNeedReason ?? null, strategy: out.strategy, spotId: out.spotId,
        npcId: out.npcId ?? null, itemId: out.itemId ?? null, targetId: out.targetId ?? null,
        clanId: out.clanId ?? null, clanGoalKey: out.clanGoalKey ?? null, partyPreference: out.partyPreference ?? null,
        ...(plan.clanGoal?.fullRoster ? { fullRoster: plan.clanGoal.fullRoster,
            minPartySize: plan.clanGoal.fullRoster.memberIds.length, maxPartySize: plan.clanGoal.fullRoster.memberIds.length } : {})
    };
}

const partyRequestEligible = state => addon.botPartyReqEligible(
    Boolean(require('./RaidSupplyPolicy').held(state)), Boolean(state?.party?.partyId), optStr(state?.activity));

function clanPartyObjectiveForState(state) {
    const objective = state?.stats?.clanPartyObjective;
    return objective && ['open', 'deferred'].includes(objective.status) ? objective : null;
}

function partyRequestForPlan(state, plan, timestamp = Date.now(), options = {}) {
    const previous = state?.stats?.partyRequest;
    const supplyPause = Material.supplyPause(state, plan, { ...options, timestamp });
    if (supplyPause) return supplyPause;
    if (plan?.levelingRecovery || !partyRequestEligible(state)) return previous?.status === 'closed' ? previous : null;
    const sharedTarget = previous?.reason === 'shared_target' && ['open', 'closed'].includes(previous.status)
        && plan?.status === 'active' && previous.spotId === plan.next?.spotId
        && Number(previous.npcId) === Number(plan.next?.npcId || plan.targetNpcId)
        ? { ...previous, status: 'open' } : null;
    let objective = clanPartyObjectiveForState(state) || partyObjectiveForPlan(plan)
        || Material.request(state, plan, { ...options, timestamp }) || sharedTarget
        || (!formingSkips(state) && !(plan?.status === 'active' && plan.next?.spotId)
            && !(previous?.reason === Dungeon.LEVELING && previous.status === 'closed')
            && Dungeon.request(state, options.spots, timestamp))
        || seekObjective(state, previous, { spots: options.spots, timestamp, economy: options.economy, plan })
        || progressObjective(state, { spots: options.spots, timestamp, economy: options.economy, memo: options.memo });
    if (!objective) return null;
    const needHelp = objective.priority === 'required' && objective.itemId && !objective.clanGoalKey && !objective.helpDeal;
    const spendable = needHelp ? Number(invoke('GameServer/Bot/Economy/PurchaseFunding').spendable(state, 0, { itemId: objective.itemId })) : 0;
    const itemWorth = needHelp ? Number(options.economy.worth(objective.itemId)) : 0;
    const fin = addon.botPartyReqFinalizeRequest({
        objPriority: optStr(objective.priority), objItemId: Number(objective.itemId),
        hasClanGoalKey: Boolean(objective.clanGoalKey), hasHelpDeal: Boolean(objective.helpDeal),
        rawAmount: Number(objective.materialParty ? objective.amount : plan?.next?.amount || 1),
        spendable, itemWorth, objObjectiveKey: String(objective.objectiveKey || ''),
        objTargetId: Number(objective.targetId), objReason: optStr(objective.reason),
        objIsMaterial: Boolean(Material.isObjective(objective)),
        prevStatus: optStr(previous?.status), prevObjectiveKey: optStr(previous?.objectiveKey),
        prevItemId: Number(previous?.itemId), prevTargetId: Number(previous?.targetId),
        prevIsMaterial: Boolean(Material.isObjective(previous)), prevAttempts: Number(previous?.attempts),
        prevRequestedAt: Number(previous?.requestedAt), prevLastMatchedAt: optNum(previous?.lastMatchedAt),
        timestamp: Number(timestamp)
    });
    if (fin.addHelpDeal) {
        objective = { ...objective, helpDeal: { payerId: Number(state.characterId),
            itemId: Number(objective.itemId), count: fin.helpCount, fee: fin.helpFee } };
    }
    if (fin.countSeekMetric) Diagnostics.count('party_seek', NO_SOLO_GROUND, 'seeking');
    return {
        ...objective, status: 'open', requestedAt: fin.requestedAt,
        planKey: options.planKey ?? null, attempts: fin.attempts,
        lastMatchedAt: fin.lastMatchedAt ?? null
    };
}

function partyObjectiveForState(state) {
    const request = state?.stats?.partyRequest;
    const clanObjective = clanPartyObjectiveForState(state);
    const kind = addon.botPartyReqSelectStateObjective(
        closed(state), Boolean(state?.stats?.equipmentPlan?.levelingRecovery),
        optStr(clanObjective?.status), optStr(clanObjective?.clanGoalKey),
        optStr(request?.status), optStr(request?.clanGoalKey));
    if (kind === 'merged') return { ...request, ...clanObjective, requestedAt: request.requestedAt || clanObjective.requestedAt };
    if (kind === 'clan') return clanObjective;
    if (kind === 'request') return request;
    return null;
}

function memberObjective(state) {
    const asked = partyObjectiveForState(state);
    if (asked || closed(state) || state?.stats?.equipmentPlan?.levelingRecovery || state?.stats?.partyRequest) return asked;
    return partyObjectiveForPlan(state?.stats?.equipmentPlan) || clanPartyObjectiveForState(state);
}

function traceCommitted(previous, next) {
    const was = previous?.stats?.partyRequest, now = next?.stats?.partyRequest;
    const res = addon.botPartyReqTraceCommit({
        prevStatus: optStr(was?.status), prevObjectiveKey: optStr(was?.objectiveKey), prevRequestedAt: Number(was?.requestedAt),
        nowStatus: optStr(now?.status), nowObjectiveKey: optStr(now?.objectiveKey), nowRequestedAt: Number(now?.requestedAt),
        nowSuspendedFor: optStr(now?.suspendedFor), nowLastReason: optStr(now?.lastReason), nowReason: optStr(now?.reason),
        hasPartyId: Boolean(next?.party?.partyId), hasBgPartyId: Boolean(next?.stats?.backgroundPartyId),
        nextActivity: optStr(next?.activity)
    });
    if (!res.changed) return;
    const bot = Number(next.characterId);
    if (res.closeReason) Trace.record({ kind: 'party', bot, phase: 'request', outcome: 'closed', reason: res.closeReason });
    if (res.openReason !== undefined) Trace.record({ kind: 'party', bot, phase: 'request', outcome: 'open', reason: res.openReason });
}

module.exports = {
    NO_SOLO_GROUND, DUNGEON_LEVELING: Dungeon.LEVELING, PARTY_PROGRESS,
    supportWithoutGround, seeksParty, seeksProgress, meetsAtSpot, meetingKey,
    closed, formingSkips, limitsForObjective, objectiveSpot,
    partyObjectiveForPlan, clanPartyObjectiveForState, partyRequestForPlan,
    partyObjectiveForState, memberObjective, traceCommitted
};
