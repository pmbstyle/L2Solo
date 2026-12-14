'use strict';

const NativeAddon = require('../../NativeAddon');
const loadNative = typeof NativeAddon?.createRequiredLoader === 'function' ? NativeAddon.createRequiredLoader([
    'clanStrategyPolicyLabels', 'clanStrategyPolicyReasons', 'clanStrategyPolicySha256Hex24', 'clanStrategyPolicyUpgradeKey',
    'clanStrategyPolicyTargetKey', 'clanStrategyPolicyTrialReady', 'clanStrategyPolicyLeader',
    'clanStrategyPolicySummary', 'clanStrategyPolicySnapshot', 'clanStrategyPolicyProgress', 'clanStrategyPolicyShouldReview',
    'clanStrategyPolicyFallbackIndex', 'clanStrategyPolicySpendingAllowed', 'clanStrategyPolicySelection'
]) : null;
let cachedAddon = null;
const requireNative = () => { if (!loadNative) throw new Error('NativeAddon.createRequiredLoader is required'); return (cachedAddon ||= loadNative()); };
const Config = require('./ClanSimulationConfig'), Roles = require('./ClanSimulationPolicy');
const Equipment = require('./ClanEquipmentPolicy'), Capabilities = require('./ClanCandidateCapabilities');
let AllianceRules = null, ItemTemplateIndex = null, ClanHallPolicy = null, ContributionPolicy = null, RaidFailurePolicy = null;

const LABELS = Object.freeze(loadNative ? loadNative().clanStrategyPolicyLabels() : {
    advance_clan: 'Develop the clan', equip_roster: 'Strengthen member equipment', raid_preparation: 'Prepare a raid upgrade',
    recruit: 'Strengthen the roster', treasury: 'Build the treasury', clan_hall: 'Secure a clan hall', maintain: 'Consolidate the clan'
});
const REASONS = loadNative ? loadNative().clanStrategyPolicyReasons()
    : ['progression', 'readiness', 'leader_preference', 'member_welfare', 'opportunity', 'recovery', 'keep_course'];
const n = (value) => Math.max(0, Number(value) || 0);
const id = (member) => Number(member.characterId ?? member.id);
const optStr = (v) => (v === undefined || v === null ? undefined : String(v));
const optNum = (v) => (v === undefined || v === null ? undefined : Number(v));
const optJsonNum = (v) => (v === undefined ? undefined : v === null ? NaN : Number(v));
const hash = (value) => requireNative().clanStrategyPolicySha256Hex24(JSON.stringify(value));
const upgradeKey = (target) => requireNative().clanStrategyPolicyUpgradeKey(Number(target.memberId), Number(target.itemId), Number(target.slot));

function targetKey(strategy) {
    const t = strategy?.target;
    return requireNative().clanStrategyPolicyTargetKey({
        objective: optStr(strategy?.objective),
        upgrades: t?.upgrades ? t.upgrades.map((u) => ({ memberId: Number(u.memberId), itemId: Number(u.itemId), slot: Number(u.slot) })) : undefined,
        rawTargetJson: t?.upgrades ? undefined : (t === undefined ? 'null' : JSON.stringify(t)),
        targetIsNull: t === undefined || t === null, targetLevel: optJsonNum(t?.level),
        targetRoles: Array.isArray(t?.roles) ? t.roles.map(String) : undefined,
        targetMembers: optJsonNum(t?.members), targetAdena: optJsonNum(t?.adena), targetHallId: optJsonNum(t?.hallId)
    });
}

function trialReady(clan) {
    const level = (AllianceRules ||= require('./ClanAllianceRules')).BOT_LEVEL, members = clan.members || [];
    return requireNative().clanStrategyPolicyTrialReady(
        Number(clan.leaderId), Float64Array.from(members, (m) => id(m)), Float64Array.from(members, (m) => Number(m.level)), Number(level)
    );
}

const active = (clan) => (Config.strategicManagementEnabled !== false
    && clan?.state?.mode === 'autonomous'
    && Number(clan?.state?.strategy?.version) === 1 ? clan.state.strategy : null);

const packTraits = (t = {}) => ({
    sociability: optNum(t.sociability), commitment: optNum(t.commitment), caution: optNum(t.caution),
    ambition: optNum(t.ambition), assertiveness: optNum(t.assertiveness), empathy: optNum(t.empathy), resilience: optNum(t.resilience)
});

function leader(clan) {
    const persona = (clan.members || []).find((m) => id(m) === Number(clan.leaderId))?.persona || {};
    return requireNative().clanStrategyPolicyLeader(Number(clan.leaderId), optStr(persona.primaryDrive), packTraits(persona.traits || {}));
}

function equipped(member, target) {
    const Gear = invoke('GameServer/Bot/AI/GearAcquisitionPlanner'), catalog = invoke('GameServer/DataCache').items;
    return Equipment.targetFulfilled(member, { target }, Gear.equippedSlotsFor, (itemId) => (ItemTemplateIndex ||= require('../Item/ItemTemplateIndex')).findFinite(catalog, itemId));
}

const hallRows = (inputs) => (inputs.halls || []).map((hall) => ({ ...(ClanHallPolicy ||= require('../ClanHall/Policy')).definition(hall.id), ...hall }));

function packSummaryInput(clan, inputs = {}) {
    const members = clan.members || [], halls = hallRows(inputs);
    const hall = halls.find((row) => Number(row.ownerId) === Number(clan.id));
    const maintenance = hall ? (ClanHallPolicy ||= require('../ClanHall/Policy')).reserve(hall, hall.functions || {}) : 0;
    const leaderMember = members.find((m) => id(m) === Number(clan.leaderId));
    return {
        halls,
        summaryInput: {
            clanLevelRaw: n(clan.level), clanCapacityLevel: typeof clan.level === 'number' ? clan.level : (clan.level <= 0 ? 0 : 4),
            leaderId: Number(clan.leaderId), leaderDrive: optStr(leaderMember?.persona?.primaryDrive),
            leaderTraits: packTraits(leaderMember?.persona?.traits || {}),
            members: members.map((m) => ({
                id: id(m), classId: Number(m.classId), level: n(m.level), role: Roles.rosterRole(m),
                isAvailable: m.phase === 'cold' && !m.partyId && !m.stats?.playerPartyTakeover && !m.stats?.tradeMeeting,
                capTank: Boolean(Capabilities.contextualCapability(m, 'tank', { beneficiaries: members })),
                capHealer: Boolean(Capabilities.contextualCapability(m, 'healer', { beneficiaries: members })),
                capBuffer: Boolean(Capabilities.contextualCapability(m, 'mainBuffer', { beneficiaries: members })),
                equipped: Object.values(m.inventory || {}).filter((i) => i.equipped).map((i) => ({ selfId: Number(i.selfId), slot: Number(i.slot) })),
                planTargetSelfId: Number(m.stats?.equipmentPlan?.target?.selfId || 0)
            })),
            warehouse: (inputs.warehouse || []).map((r) => ({ selfId: Number(r.selfId), name: optStr(r.name), amount: n(r.amount), reservedAmount: n(r.reservedAmount) })),
            hallId: Number(hall?.id) || undefined, maintenance: Number(maintenance), income: n(inputs.income),
            failureCounts: Object.values(clan.state?.raidFailures || {}).map((f) => n(f.consecutiveFailures))
        }
    };
}

const unpackSummary = (s) => ({
    ...s, roles: Object.fromEntries(s.roles.map(({ key, count }) => [key, count])), hallId: s.hallId ?? null,
    roster: s.roster.map((r) => [r.id, r.classId, r.levelBand, r.equipped.map((e) => [e.selfId, e.slot]), r.planTargetSelfId])
});

const summary = (clan, inputs = {}) => unpackSummary(requireNative().clanStrategyPolicySummary(packSummaryInput(clan, inputs).summaryInput));

function unpackTarget(objective, t) {
    const upg = () => (t.upgrades || []).map((u) => ({ ...u, sourceId: u.sourceId ?? null }));
    if (objective === 'advance_clan') return { level: t.level };
    if (objective === 'equip_roster') return { upgrades: upg() };
    if (objective === 'raid_preparation') return { upgrades: upg(), sourceId: t.sourceId ?? null };
    if (objective === 'recruit') return { roles: t.roles || [], members: t.members };
    if (objective === 'treasury') return { adena: t.adena };
    if (objective === 'clan_hall') return { hallId: t.hallId, adena: t.adena };
    return {};
}

function snapshot(clan, inputs = {}) {
    const { halls, summaryInput } = packSummaryInput(clan, inputs), members = clan.members || [];
    const plans = inputs.plans || new Map(members.map((m) => [id(m), m.stats?.equipmentPlan]));
    const equipCandidates = [];
    for (const [memberId, plan] of plans) {
        const member = members.find((m) => id(m) === Number(memberId));
        if (!member || !Equipment.isAcquisitionPlan(plan)) continue;
        equipCandidates.push({
            memberId: Number(memberId), itemId: Number(plan.target.selfId), slot: Number(plan.target.slot),
            role: Roles.rosterRole(member), planStatus: String(plan.status || ''), planStrategy: String(plan.strategy || ''),
            costRaw: n(plan.market?.price || plan.bridgeCost), effortRaw: n(plan.expectedEffort || plan.expectedKills),
            sourceId: optStr(plan.next?.spotId), raid: plan.next?.raidBoss === true,
            alreadyEquipped: Boolean(equipped(member, { itemId: Number(plan.target?.selfId), slot: Number(plan.target?.slot) }))
        });
    }
    const HallPolicy = (ClanHallPolicy ||= require('../ClanHall/Policy'));
    const openRaw = !summaryInput.hallId && summaryInput.clanLevelRaw >= 2 ? halls.filter((h) => !Number(h.ownerId)) : [];
    const current = active(clan);
    const out = requireNative().clanStrategyPolicySnapshot({
        summaryInput, botLevel: Number((AllianceRules ||= require('./ClanAllianceRules')).BOT_LEVEL),
        advanceAdenaCost: summaryInput.clanLevelRaw < 2 ? (ContributionPolicy ||= require('./ClanContributionPolicy')).scaledAdenaRequirement(clan.level) : 0,
        equipCandidates,
        openHalls: openRaw.map((h) => ({ hallId: Number(h.id), grade: n(h.grade), town: String(h.town || ''),
            price: n(h.minimumBid) + HallPolicy.reserve(h, HallPolicy.desired(h, members)), tieBreak: HallPolicy.lotTieBreak(clan.id, h.id) })),
        memberTowns: openRaw.length ? members.map(HallPolicy.memberTown) : [], preferredHallId: Number(inputs.preferredHallId) || 0,
        hasActiveStrategy: Boolean(current), activeTargetAdena: optNum(current?.target?.adena)
    });
    const state = unpackSummary(out.state), compact = { ...state };
    delete compact.roster;
    const candidates = out.candidates.map((c) => ({
        id: c.id, objective: c.objective, target: unpackTarget(c.objective, c.target), benefit: c.benefit, cost: c.cost, label: c.label
    }));
    return {
        state, candidates, key: out.key, leaderKey: out.leaderKey,
        context: {
            ...compact, wallet: out.walletRounded,
            current: current ? { objective: current.objective, progress: current.progress, required: current.required } : null,
            recent: (current?.history || []).slice(-3),
            options: candidates.map(({ id: cid, target, benefit, cost }) => ({ id: cid, target, benefit, cost }))
        }
    };
}

function progress(strategy, clan, inputs = {}) {
    const target = strategy.target || {}, members = clan.members || [];
    return requireNative().clanStrategyPolicyProgress({
        objective: String(strategy.objective || ''), summaryInput: packSummaryInput(clan, inputs).summaryInput,
        botLevel: Number((AllianceRules ||= require('./ClanAllianceRules')).BOT_LEVEL),
        targetLevel: optNum(target.level), targetAdena: n(target.adena), targetMembers: n(target.members),
        targetRoles: (target.roles || []).map(String), targetHallId: Number(target.hallId), targetSourceId: optStr(target.sourceId),
        upgrades: (target.upgrades || []).map((row) => {
            const member = members.find((m) => id(m) === row.memberId);
            return { memberPresent: Boolean(member), equipped: Boolean(member && equipped(member, row)) };
        }),
        contributed: n(inputs.contributed),
        scaledAdenaReq: strategy.objective === 'advance_clan' && n(clan.level) < 2
            ? (ContributionPolicy ||= require('./ClanContributionPolicy')).scaledAdenaRequirement(clan.level) : 0,
        goalIsAllianceTrial: clan.state?.goal?.plan?.kind === 'alliance_trial',
        goalProgress: n(clan.state?.goal?.progress), goalRequired: n(clan.state?.goal?.required),
        blockedSpotIds: strategy.objective === 'raid_preparation'
            ? [...(RaidFailurePolicy ||= require('./ClanRaidFailurePolicy')).blockedSpotIds(null, clan.state)] : [],
        openHallIds: (inputs.halls || []).filter((r) => !Number(r.ownerId)).map((r) => Number(r.id))
    });
}

const shouldReview = (strategy, snap, status, timestamp) => requireNative().clanStrategyPolicyShouldReview({
    hasStrategy: Boolean(strategy),
    strategyLeaderKey: strategy?.leaderKey === undefined ? undefined : String(strategy.leaderKey),
    snapLeaderKey: snap?.leaderKey === undefined ? undefined : String(snap.leaderKey),
    statusStatus: optStr(status?.status), retryAt: Number(strategy?.retryAt), lastDecisionFailed: Boolean(strategy?.lastDecisionFailed),
    strategyStatus: optStr(strategy?.status), executionBlockedAt: strategy?.executionBlockedAt ? Number(strategy.executionBlockedAt) : 0,
    selectedAt: n(strategy?.selectedAt), progressAt: strategy?.progressAt ? n(strategy.progressAt) : 0,
    lastStallReviewAt: n(strategy?.lastStallReviewAt), timestamp: Number(timestamp),
    strategyRetryMs: Number(Config.strategyRetryMs), strategyStallMs: Number(Config.strategyStallMs), strategyMinHoldMs: Number(Config.strategyMinHoldMs)
});

function fallback(snap) {
    const idx = requireNative().clanStrategyPolicyFallbackIndex(
        String(snap.state.leader.drive || ''), packTraits(snap.state.leader.traits),
        snap.candidates.map((c) => ({ id: String(c.id), objective: String(c.objective) }))
    );
    return idx !== null && idx !== undefined ? snap.candidates[idx] : { id: 'maintain', objective: 'maintain', target: {}, label: LABELS.maintain };
}

const spendingAllowed = (clan, kind) => requireNative().clanStrategyPolicySpendingAllowed(
    Config.strategicManagementEnabled !== false, optStr(clan?.state?.mode), optNum(clan?.state?.strategy?.version),
    optStr(clan?.state?.strategy?.status), optStr(clan?.state?.strategy?.objective), String(kind)
);

function selection(clan, plans, original) {
    const strategy = active(clan), members = clan?.members || [];
    const upgrades = strategy && ['equip_roster', 'raid_preparation'].includes(strategy.objective) ? (strategy.target?.upgrades || []) : [];
    const res = requireNative().clanStrategyPolicySelection(
        Config.strategicManagementEnabled !== false, optStr(clan?.state?.mode), optNum(strategy?.version), optStr(strategy?.objective),
        optStr(strategy?.target?.sourceId), strategy?.target?.sourceId === null,
        upgrades.map((target) => {
            const member = members.find((m) => id(m) === target.memberId), plan = plans.get(target.memberId);
            const planIsAcquisition = Boolean(member && Equipment.isAcquisitionPlan(plan));
            const planTargetSelfId = Number(plan?.target?.selfId);
            const spotMatch = strategy.objective !== 'raid_preparation' || plan?.next?.spotId === strategy.target?.sourceId;
            return {
                memberId: Number(target.memberId), targetItemId: Number(target.itemId), memberFound: Boolean(member),
                planIsAcquisition, planTargetSelfId, planSpotId: optStr(plan?.next?.spotId), planSpotIsNull: plan?.next?.spotId === null,
                alreadyEquipped: planIsAcquisition && planTargetSelfId === target.itemId && spotMatch ? Boolean(equipped(member, target)) : false
            };
        })
    );
    if (res.useOriginal) return original;
    if (res.selectedMemberId === undefined || res.selectedMemberId === null) return null;
    return { member: members.find((m) => id(m) === res.selectedMemberId), plan: plans.get(res.selectedMemberId), selectedBy: 'clan_strategy' };
}

module.exports = { LABELS, REASONS, active, leader, summary, snapshot, progress, shouldReview, fallback, spendingAllowed, selection,
    trialReady, hash, targetKey, upgradeKey, equipped };
