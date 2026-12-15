const loadNative = require('../../NativeAddon').createRequiredLoader([
    'clanSvcPsOperationRoster',
    'clanSvcPsPlanReclaimParties',
    'clanSvcPsPlanRefreshRoster',
    'clanSvcPsPlanSupportJoins',
    'clanSvcPsPlanGuestRoster',
    'clanSvcPsEvaluateClanGate',
    'clanSvcPsOperationFightParams',
    'clanSvcPsOperationCompletionOutcome'
]);
const { DiagnosticMetricMap } = require('../Bot/Population/DiagnosticMetricMap');
const DiagnosticConfig = require('../Bot/Population/PopulationConfig');
const RealClock = require('../../RealClock');
const Database = invoke('Database');
const Config = invoke('GameServer/Clan/ClanSimulationConfig');
const Contracts = invoke('GameServer/Clan/ClanSimulationContracts');
const GoalService = invoke('GameServer/Clan/ClanGoalService');
const ClanPolicy = invoke('GameServer/Clan/ClanSimulationPolicy');
const ClanService = invoke('GameServer/Clan/ClanService');
const BackgroundDropResolver = invoke('GameServer/Bot/Population/BackgroundDropResolver');
const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const BackgroundPartyState = invoke('GameServer/Bot/Population/BackgroundPartyState');
const ClanCrestService = invoke('GameServer/Clan/ClanCrestService');
const ClanOrderService = invoke('GameServer/Clan/ClanOrderService');
const ClanRules = invoke('GameServer/Clan/ClanRules');

const metrics = {
    resolves: 0,
    operationsStarted: 0,
    operationsResolved: 0,
    operationsSucceeded: 0,
    operationsFailed: 0,
    drops: 0,
    levelUps: 0,
    catastrophicFailures: 0,
    memberReservationConflicts: 0,
    supportPartiesReclaimed: 0,
    supportMembersReleased: 0,
    supportClanJoins: 0,
    supportGuestsUsed: 0,
    budgetStops: 0,
    reasonCounts: new DiagnosticMetricMap()
};

function number(value, fallback = 0) {
    const parsed = Number(value);
    return Number.isFinite(parsed) ? parsed : fallback;
}

function recordReason(code) {
    if (code) DiagnosticConfig.developerDiagnostics && metrics.reasonCounts.set(code, (metrics.reasonCounts.get(code) || 0) + 1);
}

function parseIds(value) {
    if (Array.isArray(value)) return Float64Array.from(value.map(Number).filter(Boolean));
    try {
        const parsed = JSON.parse(value || '[]');
        return Float64Array.from(Array.isArray(parsed) ? parsed.map(Number).filter(Boolean) : []);
    } catch {
        return new Float64Array(0);
    }
}

function packMembers(list) {
    return (list || []).filter(Boolean).map((m) => {
        const phase = String(m.phase || '');
        const partyId = String(m.partyId || '');
        return {
            id: number(m.characterId ?? m.id),
            role: phase === 'cold' ? ClanPolicy.rosterRole(m) : '',
            level: number(m.level),
            available: phase === 'cold' && !partyId,
            phase,
            partyId,
            clanId: number(m.clanId)
        };
    });
}

function rosterArgs(clan, goal) {
    return {
        clanMembers: packMembers(clan?.members),
        assignedIds: parseIds(goal?.assignedMemberIds),
        playerControlled: String(goal?.controlledBy || '') === 'player',
        sourceLevel: number(goal?.target?.sourceLevel ?? goal?.plan?.sourceLevel, 1),
        maxTargetLevelGap: number(Config.operationMaxTargetLevelGap),
        maxMembers: number(Config.operationMaxMembers, 9),
        minMembers: Math.max(0, Math.floor(number(Config.operationMinMembers, 3))) >>> 0
    };
}

function evaluateGate(clan, goal) {
    return loadNative().clanSvcPsEvaluateClanGate({
        hasClan: Boolean(clan),
        clanId: number(clan?.id),
        clanLevel: number(clan?.level),
        mode: String(clan?.state?.mode || ''),
        hasGoal: Boolean(goal),
        goalType: String(goal?.type || ''),
        planKind: String(goal?.plan?.kind || ''),
        controlledBy: String(goal?.controlledBy || ''),
        progress: number(goal?.progress),
        required: number(goal?.required),
        partyId: String(goal?.partyId || ''),
        updatedAt: number(goal?.updatedAt),
        catastrophicFailures: number(goal?.catastrophicFailures),
        planSourceId: number(goal?.plan?.sourceId),
        bloodMarkSourceNpcId: number(Config.bloodMarkSourceNpcId)
    });
}

async function reclaimParties(clan, goal, playerControlled) {
    const members = packMembers(clan?.members);
    const seen = new Set();
    const parties = [];
    for (const m of members) {
        if (!m.partyId || seen.has(m.partyId)) continue;
        seen.add(m.partyId);
        const party = BackgroundPartyState.find(m.partyId);
        if (party) {
            parties.push({
                partyId: m.partyId,
                active: party.status === 'active',
                protected: Number(party.stats?.objective?.clanId || party.stats?.acquisitionGoal?.clanGoal?.clanId || 0) > 0
            });
        }
    }
    const partyIds = loadNative().clanSvcPsPlanReclaimParties({
        playerControlled,
        assignedIds: parseIds(goal.assignedMemberIds),
        members,
        parties
    });
    const reason = playerControlled ? 'player_clan_order_reclaimed' : 'clan_operation_reclaimed';
    let releasedMembers = 0;
    const reclaimedPartyIds = [];
    for (const partyId of partyIds) {
        if (!await BackgroundPartyState.setStatus(partyId, 'dissolved', reason)) continue;
        releasedMembers += number(await LifeState.releaseDissolvedPartyMembers(partyId, reason));
        reclaimedPartyIds.push(partyId);
    }
    if (DiagnosticConfig.developerDiagnostics) {
        metrics.supportPartiesReclaimed += reclaimedPartyIds.length;
        metrics.supportMembersReleased += releasedMembers;
    }
    return { reclaimedPartyIds, releasedMembers };
}

async function refreshOperationRoster(clan, goal) {
    const { changed, projected } = loadNative().clanSvcPsPlanRefreshRoster(rosterArgs(clan, goal));
    if (!changed) return { changed: false, goal };
    const nextGoal = { ...goal, assignedMemberIds: projected, updatedAt: Date.now() };
    const persisted = await Database.updateAutonomousClanGoal({
        clanId: clan.id,
        goal: nextGoal,
        expectedUpdatedAt: number(clan.state?.updatedAt) || null,
        eventType: 'party_roster_refreshed',
        reasonCode: Contracts.REASON_CODES.PARTY_NOT_READY
    });
    return { ...persisted, changed: !!persisted.ok, goal: persisted.goal || nextGoal };
}

async function prepareOperationRoster(clan, goal) {
    const args = rosterArgs(clan, goal);
    if (args.playerControlled) {
        return {
            clan,
            goal,
            roster: loadNative().clanSvcPsOperationRoster({ ...args, guests: [], allowRoleFallback: false }),
            joinedMemberIds: []
        };
    }

    let currentClan = clan;
    let currentGoal = goal;
    const minimumLevel = Math.max(1, Math.floor(args.sourceLevel - Math.max(0, args.maxTargetLevelGap)));
    const sourceLevel = Math.max(minimumLevel, args.sourceLevel);
    let candidates = await LifeState.clanOperationCandidates({
        targetClanId: clan.id,
        minLevel: minimumLevel,
        targetLevel: sourceLevel,
        limit: 64
    });

    const joinIds = loadNative().clanSvcPsPlanSupportJoins({
        ...args,
        candidates: packMembers(candidates)
    });
    const joinedMemberIds = [];
    for (const characterId of joinIds) {
        const joined = await Database.joinAutonomousClan({
            clanId: currentClan.id,
            characterId,
            memberLimit: ClanRules.memberLimit(currentClan.level),
            maxBotMemberShare: Config.maxBotMemberShare
        });
        if (joined.ok) joinedMemberIds.push(characterId);
    }

    if (joinedMemberIds.length) {
        DiagnosticConfig.developerDiagnostics && (metrics.supportClanJoins += joinedMemberIds.length);
        await ClanService.reload();
        const projected = await GoalService.clanProjectionById(currentClan.id);
        if (projected?.state?.goal) {
            currentClan = projected;
            currentGoal = projected.state.goal;
            const refreshed = await refreshOperationRoster(currentClan, currentGoal);
            if (!refreshed.ok && refreshed.code) return { clan: currentClan, goal: currentGoal, error: refreshed };
            if (refreshed.changed) {
                currentGoal = refreshed.goal;
                currentClan = {
                    ...currentClan,
                    state: {
                        ...(currentClan.state || {}),
                        goal: currentGoal,
                        updatedAt: number(refreshed.updatedAt, number(currentClan.state?.updatedAt))
                    }
                };
            }
        }
        candidates = await LifeState.clanOperationCandidates({
            targetClanId: currentClan.id,
            minLevel: minimumLevel,
            targetLevel: sourceLevel,
            limit: 64
        });
    }

    const roster = loadNative().clanSvcPsPlanGuestRoster({
        ...rosterArgs(currentClan, currentGoal),
        candidates: packMembers(candidates)
    });
    return { clan: currentClan, goal: currentGoal, roster, joinedMemberIds };
}

async function startOperation(clan, goal, roster) {
    if (!roster.ready) {
        recordReason(Contracts.REASON_CODES.PARTY_NOT_READY);
        return { ok: false, code: Contracts.REASON_CODES.PARTY_NOT_READY, skipped: true };
    }
    const gate = evaluateGate(clan, goal);
    const result = await Database.startAutonomousClanOperation({
        clanId: clan.id,
        operationKey: gate.operationKey,
        operationType: 'farm',
        targetNpcId: gate.targetNpcId,
        leaderId: number(clan.leaderId),
        memberIds: roster.clanMemberIds,
        guestMemberIds: roster.guestMemberIds,
        expectedGoalUpdatedAt: number(clan.state?.updatedAt) || null
    });
    if (result.ok && !result.idempotent) {
        metrics.operationsStarted += 1;
        DiagnosticConfig.developerDiagnostics && (metrics.supportGuestsUsed += roster.guestMemberIds.length);
    }
    if (!result.ok && result.code === Contracts.REASON_CODES.PARTY_MEMBER_RESERVATION_CONFLICT) {
        DiagnosticConfig.developerDiagnostics && (metrics.memberReservationConflicts += 1);
    }
    recordReason(result.code);
    return { ...result, memberIds: roster.selected, guestMemberIds: roster.guestMemberIds };
}

async function resolveActiveOperation(clan, goal, operation, options = {}) {
    const memberIds = parseIds(operation.memberIdsJson);
    const operationStates = await LifeState.statesByIds(Array.from(memberIds));
    const goalPlayerControlled = String(goal.controlledBy || '') === 'player';
    const fightParams = loadNative().clanSvcPsOperationFightParams({
        operationMemberIds: memberIds,
        hydratedLevels: Float64Array.from(operationStates, (state) => number(state.level)),
        clanMembers: packMembers(clan?.members),
        operationTargetNpcId: number(operation.targetNpcId),
        goalPlayerControlled,
        bloodMarkSourceNpcId: number(Config.bloodMarkSourceNpcId),
        goalSourceLevel: number(goal.target?.sourceLevel || goal.plan?.sourceLevel, 60)
    });
    const forceFailure = options.forceFailure === true;
    const drops = forceFailure ? [] : BackgroundDropResolver.rollForFight({
        spot: {
            npcSelfIds: [fightParams.targetNpcId].filter(Boolean),
            avgLevel: fightParams.spotAvgLevel
        },
        killerLevel: fightParams.killerLevel,
        npcSelfId: fightParams.targetNpcId,
        rng: typeof options.rng === 'function' ? options.rng : Math.random,
        maxItems: 1
    });
    const success = !forceFailure;
    const completion = await Database.completeAutonomousClanOperation({
        operationId: operation.id,
        success,
        drops,
        reasonCode: success ? Contracts.REASON_CODES.PARTY_OPERATION_SUCCEEDED : Contracts.REASON_CODES.PARTY_CATASTROPHIC_FAILURE
    });
    if (!completion.ok) {
        recordReason(completion.code);
        return completion;
    }
    if (completion.idempotent) return completion;

    const outcome = loadNative().clanSvcPsOperationCompletionOutcome({
        clanId: number(clan.id),
        clanLevel: number(clan.level),
        goalPlayerControlled,
        success,
        bloodMarkItemId: number(Config.bloodMarkItemId),
        dropSelfIds: Float64Array.from(drops, (drop) => number(drop.selfId)),
        dropAmounts: Float64Array.from(drops, (drop) => number(drop.amount))
    });

    metrics.operationsResolved += 1;
    if (success) {
        metrics.operationsSucceeded += 1;
        metrics.drops += outcome.totalDrops;
        recordReason(Contracts.REASON_CODES.PARTY_OPERATION_SUCCEEDED);
    } else {
        metrics.operationsFailed += 1;
        recordReason(Contracts.REASON_CODES.PARTY_CATASTROPHIC_FAILURE);
        const replanned = await GoalService.recordCatastrophicFailure(
            clan.id,
            Contracts.REASON_CODES.PARTY_CATASTROPHIC_FAILURE
        );
        if (replanned.ok) metrics.catastrophicFailures += 1;
    }

    if (goalPlayerControlled) {
        const progress = await ClanOrderService.syncProgress(clan, 0, success ? 'party_reward_applied' : Contracts.REASON_CODES.PARTY_CATASTROPHIC_FAILURE);
        return { ...completion, drops, order: progress.order, goal: progress.goal, advanced: false };
    }
    if (outcome.shouldAdvanceLevel2) {
        await Database.upsertClanMarketDemand({
            clanId: clan.id,
            itemId: Config.bloodMarkItemId,
            amount: 1,
            maxPrice: Config.bloodMarkMaxPrice,
            goalKey: outcome.demandKey,
            status: 'fulfilled'
        });
        await LifeState.syncClanMarketDemandSignal({
            clanId: clan.id,
            itemId: Config.bloodMarkItemId,
            amount: 1,
            maxPrice: Config.bloodMarkMaxPrice,
            goalKey: outcome.demandKey,
            status: 'fulfilled'
        });
        const advanced = await Database.advanceAutonomousClanLevel({
            clanId: clan.id,
            fromLevel: 2,
            toLevel: 3,
            requiredAmount: 1,
            requiredItemId: Config.bloodMarkItemId,
            requiredItemAmount: 1
        });
        if (advanced.ok) {
            metrics.levelUps += 1;
            await ClanCrestService.ensureAutonomousCrest(clan.id);
            recordReason(Contracts.REASON_CODES.CONTRIBUTION_LEVEL_UP);
            await ClanService.reload();
        } else {
            recordReason(advanced.code);
        }
    }
    return { ...completion, drops, advanced: outcome.advanced ?? null };
}

async function resolveClan(clan, options = {}) {
    let currentClan = clan;
    let goal = clan?.state?.goal;
    const gate = evaluateGate(currentClan, goal);
    if (gate.skipReason) return { ok: true, skipped: true, reason: gate.skipReason };

    let reclaimed = { reclaimedPartyIds: [], releasedMembers: 0 };
    let prepared = null;
    if (gate.needsRosterPrep) {
        reclaimed = await reclaimParties(currentClan, goal, gate.modePlayerControlled);
        if (reclaimed.reclaimedPartyIds.length) {
            const projected = await GoalService.clanProjectionById(currentClan.id);
            if (projected?.state?.goal) {
                currentClan = projected;
                goal = projected.state.goal;
            }
        }
        const refreshed = await refreshOperationRoster(currentClan, goal);
        if (!refreshed.ok && refreshed.code) return refreshed;
        if (refreshed.changed) {
            goal = refreshed.goal;
            currentClan = {
                ...currentClan,
                state: {
                    ...(currentClan.state || {}),
                    goal,
                    updatedAt: number(refreshed.updatedAt, number(currentClan.state?.updatedAt))
                }
            };
        }
        prepared = await prepareOperationRoster(currentClan, goal);
        if (prepared.error) return prepared.error;
        currentClan = prepared.clan;
        goal = prepared.goal;
        if (!prepared.roster.ready) {
            recordReason(Contracts.REASON_CODES.PARTY_NOT_READY);
            return { ok: false, code: Contracts.REASON_CODES.PARTY_NOT_READY, skipped: true };
        }
    }

    const active = await Database.fetchActiveAutonomousClanOperation(currentClan.id);
    if (!active) {
        prepared = prepared || await prepareOperationRoster(currentClan, goal);
        if (prepared.error) return prepared.error;
        const started = await startOperation(currentClan, goal, prepared.roster);
        return {
            ...started,
            joinedMemberIds: prepared.joinedMemberIds,
            rosterRefreshed: currentClan !== clan,
            reclaimedPartyIds: reclaimed.reclaimedPartyIds,
            releasedMembers: reclaimed.releasedMembers,
            started: !!started.ok && !started.idempotent
        };
    }
    return resolveActiveOperation(currentClan, goal, active, options);
}

const ClanPartyService = {
    config: Config,
    resolveClan,

    resolveBatch(limit = Config.resolveBatchSize, options = {}) {
        if (!Config.enabled) return Promise.resolve({ attempted: 0, budgetStopped: false });
        const deadlineAt = RealClock.now() + Math.max(1, number(options.budgetMs, Config.resolveBudgetMs));
        return GoalService.clanProjection().then(async (clans) => {
            const summary = {
                attempted: 0,
                started: 0,
                resolved: 0,
                succeeded: 0,
                failed: 0,
                drops: 0,
                levelUps: 0,
                catastrophicFailures: 0,
                budgetStopped: false
            };
            for (const clan of clans.slice(0, Math.max(1, number(limit, Config.resolveBatchSize)))) {
                if (RealClock.now() >= deadlineAt) {
                    summary.budgetStopped = true;
                    DiagnosticConfig.developerDiagnostics && (metrics.budgetStops += 1);
                    break;
                }
                const before = { ...metrics };
                const result = await resolveClan(clan, {
                    ...options,
                    budgetMs: Math.max(1, deadlineAt - RealClock.now())
                });
                summary.attempted += 1;
                summary.started += result.started ? 1 : 0;
                summary.resolved += Math.max(0, metrics.operationsResolved - number(before.operationsResolved));
                summary.succeeded += Math.max(0, metrics.operationsSucceeded - number(before.operationsSucceeded));
                summary.failed += Math.max(0, metrics.operationsFailed - number(before.operationsFailed));
                summary.drops += Math.max(0, metrics.drops - number(before.drops));
                summary.levelUps += Math.max(0, metrics.levelUps - number(before.levelUps));
                summary.catastrophicFailures += Math.max(0, metrics.catastrophicFailures - number(before.catastrophicFailures));
            }
            DiagnosticConfig.developerDiagnostics && (metrics.resolves += summary.attempted);
            return summary;
        });
    },

    metrics() {
        if (!DiagnosticConfig.developerDiagnostics) return { enabled: false };
        return {
            resolves: metrics.resolves,
            operationsStarted: metrics.operationsStarted,
            operationsResolved: metrics.operationsResolved,
            operationsSucceeded: metrics.operationsSucceeded,
            operationsFailed: metrics.operationsFailed,
            drops: metrics.drops,
            levelUps: metrics.levelUps,
            catastrophicFailures: metrics.catastrophicFailures,
            memberReservationConflicts: metrics.memberReservationConflicts,
            supportPartiesReclaimed: metrics.supportPartiesReclaimed,
            supportMembersReleased: metrics.supportMembersReleased,
            supportClanJoins: metrics.supportClanJoins,
            supportGuestsUsed: metrics.supportGuestsUsed,
            budgetStops: metrics.budgetStops,
            reasonCounts: Object.fromEntries(metrics.reasonCounts.entries())
        };
    },

    resetMetrics() {
        Object.keys(metrics).forEach((key) => {
            if (metrics[key] instanceof Map) metrics[key].clear();
            else metrics[key] = 0;
        });
    }
};

module.exports = ClanPartyService;
