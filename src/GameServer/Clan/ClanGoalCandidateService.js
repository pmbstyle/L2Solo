const loadNative = require('../../NativeAddon').createRequiredLoader([
    'botPopCbCandidateFingerprint', 'botPopCbGoalStallAssessment',
    'botPopCbRankedCandidates', 'botPopCbNetworkCandidates', 'botPopCbAssembleSnapshot'
]);
const DiagnosticConfig = require('../Bot/Population/PopulationConfig');
const EquipmentService = invoke('GameServer/Clan/ClanEquipmentService');
const EquipmentPolicy = invoke('GameServer/Clan/ClanEquipmentPolicy');
const ClanPolicy = invoke('GameServer/Clan/ClanSimulationPolicy');
const Config = invoke('GameServer/Clan/ClanSimulationConfig');

const CACHE_TTL_MS = 30 * 1000;
const MAX_CACHE_ENTRIES = 128;
const DEFAULT_LIMIT = 8;
const cache = new Map();
const cacheGroups = new Map();
const metrics = { builds: 0, cacheHits: 0, buildMs: 0, buildMaxMs: 0, candidates: 0 };

function removeCache(key) {
    const entry = cache.get(key);
    if (!entry) return;
    cache.delete(key);
    const group = cacheGroups.get(entry.clanId);
    group?.delete(key);
    if (!group?.size) cacheGroups.delete(entry.clanId);
}

require('./ClanReviewEvents').subscribe((clanId) => {
    const group = cacheGroups.get(clanId);
    if (!group) return;
    for (const key of group) cache.delete(key);
    cacheGroups.delete(clanId);
});

const number = (value, fallback = 0) => { const p = Number(value); return Number.isFinite(p) ? p : fallback; };
const memberId = (member) => number(member?.characterId ?? member?.id);

function prune(now = Date.now()) {
    for (const [key, entry] of cache) if (now - entry.createdAt > CACHE_TTL_MS) removeCache(key);
    while (cache.size > MAX_CACHE_ENTRIES) removeCache(cache.keys().next().value);
}

function packMemberPlan(member, plan) {
    const hasPlan = Boolean(plan);
    const role = ClanPolicy.rosterRole(member);
    const isAcquisition = hasPlan && EquipmentPolicy.isAcquisitionPlan(plan);
    return {
        memberId: memberId(member),
        memberName: String(member?.name || member?.memberName || ''),
        level: number(member?.level),
        hasLevel: member?.level !== undefined && member?.level !== null && Number.isFinite(Number(member.level)),
        phase: String(member?.phase || ''),
        role: String(role || ''),
        hasPlan,
        isAcquisition,
        priority: isAcquisition ? EquipmentPolicy.equipmentPriority(member, plan, { roleFor: ClanPolicy.rosterRole }) : 0,
        planPriority: isAcquisition ? EquipmentPolicy.planPriority(plan) : 0,
        routeKind: hasPlan ? String(EquipmentPolicy.routeFor(plan) || 'prepare') : 'prepare',
        targetSelfId: number(plan?.target?.selfId),
        targetName: String(plan?.target?.name || ''),
        targetSlot: number(plan?.target?.slot),
        grade: String(plan?.grade || 'none'),
        planStatus: String(plan?.status || ''),
        expectedKills: number(plan?.expectedKills),
        expectedEffort: plan?.expectedEffort !== undefined && Number.isFinite(Number(plan.expectedEffort))
            ? Number(plan.expectedEffort) : undefined,
        partyNeed: String(plan?.partyNeed || (plan?.requiresParty ? 'required' : 'solo_ok')),
        reason: String(plan?.reason || ''),
        partyNeedReason: String(plan?.partyNeedReason || ''),
        source: plan?.next ? {
            spotId: String(plan.next.spotId || ''),
            npcId: number(plan.next.npcId),
            npcName: String(plan.next.npcName || ''),
            sourceKind: String(plan.next.sourceKind || plan.next.kind || ''),
            raidBoss: plan.next.raidBoss === true,
            raidRosterSize: number(plan.next.raidRosterSize)
        } : undefined,
        market: plan?.market ? {
            town: String(plan.market.town || ''),
            price: number(plan.market.price),
            sourceType: String(plan.market.sourceType || '')
        } : undefined
    };
}

function packPrevGoal(prev) {
    return {
        isEquipment: prev?.type === 'equipment',
        status: String(prev?.status || ''),
        key: String(prev?.goalKey || ''),
        memberId: number(prev?.target?.memberId),
        itemId: number(prev?.target?.itemId),
        slot: number(prev?.target?.slot),
        progressAt: number(prev?.progressAt),
        createdAt: number(prev?.createdAt),
        updatedAt: number(prev?.updatedAt),
        assignedMemberIds: (prev?.assignedMemberIds || []).map((v) => number(v))
    };
}

function packStallMembers(clan) {
    return (clan?.members || []).map((m) => {
        const obj = m?.stats?.clanPartyObjective;
        return {
            memberId: memberId(m),
            partyId: String(m?.partyId || ''),
            spotId: String(m?.spotId || ''),
            hasObjective: Boolean(obj),
            hasObjectiveGoalKey: typeof obj?.clanGoalKey === 'string',
            objectiveGoalKey: String(obj?.clanGoalKey || ''),
            objectivePriority: String(obj?.priority || ''),
            objectiveStatus: String(obj?.status || ''),
            objectiveLastMatchedAt: number(obj?.lastMatchedAt)
        };
    });
}

function normalizeCandidate(c) {
    const r = c.route;
    r.source = r.source ? { ...r.source, spotId: r.source.spotId ?? null, npcId: r.source.npcId ?? null, npcName: r.source.npcName ?? null, sourceKind: r.source.sourceKind ?? null } : null;
    r.market = r.market ? { ...r.market, town: r.market.town ?? null, sourceType: r.market.sourceType ?? null } : null;
    return c;
}

function normalizeStall(s) {
    const out = { ...s, reason: s.reason ?? null };
    if (out.hasSourceSpotId) out.sourceSpotId = out.sourceSpotId ?? null;
    delete out.hasSourceSpotId;
    return out;
}

function fingerprint(clan, previousGoal = null) {
    return loadNative().botPopCbCandidateFingerprint({
        clanId: number(clan?.id),
        clanLevel: number(clan?.level),
        stateUpdatedAt: number(clan?.state?.updatedAt),
        warehouseRevision: number(clan?.state?.warehouseRevision),
        prevGoalKey: String(previousGoal?.goalKey || ''),
        prevGoalStatus: String(previousGoal?.status || ''),
        prevGoalUpdatedAt: number(previousGoal?.updatedAt),
        members: (clan?.members || []).map((member) => ({
            memberId: memberId(member),
            level: number(member?.level),
            simulationRevision: number(member?.simulationRevision),
            phase: String(member?.phase || ''),
            partyId: String(member?.partyId || ''),
            equipped: Object.values(member?.inventory || {})
                .filter((item) => item?.equipped === true)
                .map((item) => ({ selfId: number(item.selfId), slot: number(item.slot), rank: String(item.rank || item.etc?.rank || '') }))
        }))
    });
}

function goalStallAssessment(clan, previousGoal, candidates, options = {}) {
    if (!previousGoal || previousGoal.type !== 'equipment' || previousGoal.status !== 'executing') {
        return { stalled: false, reason: null };
    }
    const current = (candidates || []).find((c) => c.assessment?.current) || null;
    return normalizeStall(loadNative().botPopCbGoalStallAssessment({
        hasPrevGoal: true,
        prevGoalType: 'equipment',
        prevGoalStatus: 'executing',
        prevGoalKey: String(previousGoal.goalKey || ''),
        prevGoalProgressAt: number(previousGoal.progressAt),
        prevGoalCreatedAt: number(previousGoal.createdAt),
        prevGoalUpdatedAt: number(previousGoal.updatedAt),
        prevGoalAssignedMemberIds: (previousGoal.assignedMemberIds || []).map((v) => number(v)),
        now: number(options.now, Date.now()),
        hardStallMs: number(options.hardStallMs, Config.equipmentHardStallMs),
        partyStallMs: number(options.partyStallMs, Config.equipmentPartyStallMs),
        members: packStallMembers(clan),
        currentCandidate: current ? {
            routeAvailable: Boolean(current.route?.available),
            partyNeed: String(current.route?.partyNeed || ''),
            sourceSpotId: String(current.route?.source?.spotId || '')
        } : undefined
    }));
}

function rankedCandidates(clan, previousGoal, planning, limit = DEFAULT_LIMIT) {
    const entries = (clan?.members || []).filter((m) => m?.phase === 'cold')
        .map((m) => packMemberPlan(m, planning?.plans?.get(memberId(m))));
    return loadNative().botPopCbRankedCandidates(number(clan?.id), entries, packPrevGoal(previousGoal), number(limit, DEFAULT_LIMIT))
        .map(normalizeCandidate);
}

function networkCandidates(clan, previousGoal, planning) {
    const entries = (clan?.members || []).map((m) => packMemberPlan(m, planning?.plans?.get(memberId(m))));
    const wishes = (planning?.economy?.network?.queue || []).map((w) => ({
        kind: String(w.object?.kind || ''),
        memberId: number(w.object?.memberId),
        itemId: number(w.object?.itemId)
    }));
    return loadNative().botPopCbNetworkCandidates(number(clan?.id), entries, wishes, packPrevGoal(previousGoal))
        .map(normalizeCandidate);
}

async function snapshotFor(clan, previousGoal = null, options = {}) {
    const startedAt = Date.now();
    const key = fingerprint(clan, previousGoal);
    prune(startedAt);
    const cached = cache.get(key);
    if (cached && startedAt - cached.createdAt <= CACHE_TTL_MS && !(options.reviewCauses || []).includes('recruitment_input')) {
        DiagnosticConfig.developerDiagnostics && (metrics.cacheHits += 1);
        return { ...cached.value, cacheHit: true };
    }
    const clanId = number(clan.id);
    const group = cacheGroups.get(clanId) || new Set();
    cacheGroups.set(clanId, group);
    const planning = await EquipmentService.planningForClan(clan, previousGoal, options);
    const entries = (planning.economy ? (clan?.members || []) : (clan?.members || []).filter((m) => m?.phase === 'cold'))
        .map((m) => packMemberPlan(m, planning.plans.get(memberId(m))));
    const wishes = (planning.economy?.network?.queue || []).map((w) => ({
        kind: String(w.object?.kind || ''),
        memberId: number(w.object?.memberId),
        itemId: number(w.object?.itemId)
    }));
    const assembled = loadNative().botPopCbAssembleSnapshot({
        clanId,
        hasEconomy: Boolean(planning.economy),
        previousFulfilled: Boolean(planning.previousFulfilled),
        limit: number(options.limit, DEFAULT_LIMIT),
        now: number(options.now, Date.now()),
        hardStallMs: number(options.hardStallMs, Config.equipmentHardStallMs),
        partyStallMs: number(options.partyStallMs, Config.equipmentPartyStallMs),
        prev: packPrevGoal(previousGoal),
        entries,
        wishes,
        selection: planning.selection?.member ? packMemberPlan(planning.selection.member, planning.selection.plan) : undefined,
        stallMembers: packStallMembers(clan)
    });
    const candidates = assembled.candidates.map(normalizeCandidate);
    const value = {
        key,
        planning,
        candidates,
        deterministicCandidateId: assembled.deterministicCandidateId ?? null,
        stall: normalizeStall(assembled.stall),
        decisionReason: assembled.decisionReason,
        decisionNeeded: assembled.decisionNeeded
    };
    if (cacheGroups.get(clanId) === group && !planning.recruitment?.continuation && !clan.state?.recruitmentDemand) {
        cache.set(key, { clanId, createdAt: Date.now(), value });
        group.add(key);
    }
    const durationMs = DiagnosticConfig.developerDiagnostics ? Date.now() - startedAt : 0;
    DiagnosticConfig.developerDiagnostics && (metrics.builds += 1);
    DiagnosticConfig.developerDiagnostics && (metrics.buildMs += durationMs);
    DiagnosticConfig.developerDiagnostics && (metrics.buildMaxMs = Math.max(metrics.buildMaxMs, durationMs));
    DiagnosticConfig.developerDiagnostics && (metrics.candidates += candidates.length);
    return { ...value, cacheHit: false };
}

module.exports = {
    CACHE_TTL_MS,
    DEFAULT_LIMIT,
    fingerprint,
    goalStallAssessment,
    rankedCandidates,
    networkCandidates,
    snapshotFor,
    metrics() {
        if (!DiagnosticConfig.developerDiagnostics) return { enabled: false };
        return { ...metrics, buildAvgMs: metrics.builds ? metrics.buildMs / metrics.builds : 0, cacheEntries: cache.size };
    },
    reset() {
        cache.clear();
        cacheGroups.clear();
        Object.keys(metrics).forEach((key) => { metrics[key] = 0; });
    }
};
