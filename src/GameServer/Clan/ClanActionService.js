const { DiagnosticMetricMap } = require('../Bot/Population/DiagnosticMetricMap');
const DiagnosticConfig = require('../Bot/Population/PopulationConfig');
const NativeAddon = require('../../NativeAddon');
const RealClock = require('../../RealClock');
const Database = invoke('Database');
const Config = invoke('GameServer/Clan/ClanSimulationConfig');
const Contracts = invoke('GameServer/Clan/ClanSimulationContracts');
const GoalService = invoke('GameServer/Clan/ClanGoalService');
const EconomyService = invoke('GameServer/Clan/ClanEconomyService');
const WarehouseService = invoke('GameServer/Clan/ClanWarehouseService');
const MarketService = invoke('GameServer/Clan/ClanMarketService');
const PartyService = invoke('GameServer/Clan/ClanPartyService');
const OrderService = invoke('GameServer/Clan/ClanOrderService');
const TitleService = invoke('GameServer/Clan/ClanTitleService');
const StageMetrics = invoke('GameServer/Clan/ClanStageMetrics');
const ReviewEvents = require('./ClanReviewEvents');
const Diagnostics = require('../Bot/Economy/EconomyDiagnostics');
const { randomUUID } = require('node:crypto');

const loadNative = typeof NativeAddon?.createRequiredLoader === 'function'
    ? NativeAddon.createRequiredLoader([
        'clanSvcAgReviewDelayFor', 'clanSvcAgPlanReviewSchedule', 'clanSvcAgPlanBootstrap',
        'clanSvcAgPlanTitleReview', 'clanSvcAgPlanScheduleNext', 'clanSvcAgComputeBatchParams',
        'clanSvcAgComputeExecutionWindow', 'clanSvcAgPlanGoalExecution',
        'clanSvcAgEvaluateActionOutcome', 'clanSvcAgPlanActionFollowUp'
    ])
    : null;
let cachedAddon = null;
const requireNative = () => {
    if (!loadNative) throw new Error('NativeAddon.createRequiredLoader is required');
    return (cachedAddon ||= loadNative());
};

const ACTION_TYPES = Object.freeze({
    PLAN: 'goal_plan',
    CONTRIBUTION: 'contribution',
    WAREHOUSE: 'warehouse',
    MARKET: 'market',
    PARTY: 'party',
    TITLES: 'member_titles',
    SUPPLIES: 'supplies',
    PRODUCTION: 'production'
});
// Bump when a deploy adds a recovery behavior that must revisit durable goals
// whose previous bootstrap action already succeeded under older code.
const BOOTSTRAP_RECOVERY_VERSION = 5;

const metrics = {
    bootstraps: 0,
    planned: 0,
    claimed: 0,
    resolved: 0,
    running: 0,
    succeeded: 0,
    failed: 0,
    retried: 0,
    deferred: 0,
    budgetStops: 0,
    budgetOverruns: 0,
    releasedUnstarted: 0,
    releaseConflicts: 0,
    leaseRecoveries: 0,
    durationMs: 0,
    durationSamples: 0,
    durationMaxMs: 0,
    queueAgeMs: 0,
    queueAgeSamples: 0,
    queuePending: 0,
    queueReady: 0,
    queueRunning: 0,
    queueExpiredRunning: 0,
    queueOldestPendingAgeMs: 0,
    queueOldestReadyAgeMs: 0,
    queueOldestRunningAgeMs: 0,
    queueMaxAttempt: 0,
    queueObservedAt: 0,
    stages: new DiagnosticMetricMap(),
    actionCounts: new DiagnosticMetricMap(),
    reasonCounts: new DiagnosticMetricMap()
};

let bootstrapped = false;
let bootstrapRetryAt = 0;

const str = (value) => (value ? String(value) : '');
const optNum = (value) => (value === undefined ? undefined : Number(value));
const delayConfig = () => ({
    actionRetryMs: Number(Config.actionRetryMs),
    equipmentReviewMs: Number(Config.equipmentReviewMs),
    goalReviewMs: Number(Config.goalReviewMs)
});
const packResult = (r) => ({
    ok: r?.ok !== false, changed: r?.changed === true, purchased: r?.purchased === true,
    started: r?.started === true, resolved: r?.resolved === true, succeeded: r?.succeeded === true,
    pending: r?.pending === true, retryable: r?.retryable === true, skipped: r?.skipped === true,
    warehousePending: r?.warehousePending === true, advancedOk: r?.advanced?.ok === true || r?.advanced === true,
    hasProduction: Boolean(r?.production), deposited: optNum(r?.deposited), exchanged: optNum(r?.exchanged),
    warehouseDeposited: optNum(r?.warehouse?.deposited), code: str(r?.code), reason: str(r?.reason)
});

function number(value, fallback = 0) {
    const parsed = Number(value);
    return Number.isFinite(parsed) ? parsed : fallback;
}

function parseJson(value, fallback = {}) {
    if (value && typeof value === 'object') return value;
    try {
        const parsed = JSON.parse(value || '{}');
        return parsed && typeof parsed === 'object' ? parsed : fallback;
    } catch {
        return fallback;
    }
}

function record(map, value) {
    if (!DiagnosticConfig.developerDiagnostics) return;
    if (value) map.set(String(value), (map.get(String(value)) || 0) + 1);
}

function recordAction(action, field = 'claimed') {
    if (!DiagnosticConfig.developerDiagnostics) return;
    record(metrics.actionCounts, `${action.actionType}:${field}`);
}

function actionPayload(action) {
    return parseJson(action?.payloadJson, {});
}

function recordQueueStats(stats = {}) {
    DiagnosticConfig.developerDiagnostics && (metrics.queuePending = number(stats.pending));
    DiagnosticConfig.developerDiagnostics && (metrics.queueReady = number(stats.ready));
    DiagnosticConfig.developerDiagnostics && (metrics.queueRunning = number(stats.running));
    DiagnosticConfig.developerDiagnostics && (metrics.queueExpiredRunning = number(stats.expiredRunning));
    DiagnosticConfig.developerDiagnostics && (metrics.queueOldestPendingAgeMs = number(stats.oldestPendingAgeMs));
    DiagnosticConfig.developerDiagnostics && (metrics.queueOldestReadyAgeMs = number(stats.oldestReadyAgeMs));
    DiagnosticConfig.developerDiagnostics && (metrics.queueOldestRunningAgeMs = number(stats.oldestRunningAgeMs));
    DiagnosticConfig.developerDiagnostics && (metrics.queueMaxAttempt = number(stats.maxAttempt));
    DiagnosticConfig.developerDiagnostics && (metrics.queueObservedAt = number(stats.observedAt, Date.now()));
}

async function refreshQueueStats() {
    const startedAt = DiagnosticConfig.developerDiagnostics ? RealClock.now() : 0;
    try {
        const stats = await Database.fetchClanActionQueueStats();
        recordQueueStats(stats);
        return stats;
    } finally {
        DiagnosticConfig.developerDiagnostics && StageMetrics.record(metrics.stages, 'queue_stats', RealClock.now() - startedAt);
    }
}

function reviewDelayFor(actionType, goal, result = {}, ok = true, productive = undefined) {
    return requireNative().clanSvcAgReviewDelayFor(
        str(actionType), str(goal?.type), packResult(result),
        Boolean(ok), productive === undefined ? undefined : Boolean(productive), delayConfig()
    );
}

async function scheduleProduction(clan) {
    if (require('./ClanStrategyPolicy').active(clan)) return;
    if (number(clan.level) >= 3) return;
    if (clan.state?.goal?.controlledBy === 'player' && clan.state.goal.status !== 'completed') return;
    const [active] = await Database.execute([`SELECT id FROM clan_actions WHERE clanId = ?
        AND actionType = 'production' AND status IN ('pending', 'running') LIMIT 1`, [clan.id]]);
    if (active) return;
    await Database.enqueueClanAction({ clanId: clan.id,
        actionType: ACTION_TYPES.PRODUCTION, priority: 30,
        actionKey: `clan:${clan.id}:production:${randomUUID()}` });
}

async function resolveProduction(clan, options = {}) {
    const strategy = require('./ClanStrategyPolicy').active(clan);
    if (strategy) return { ok: true, skipped: true, reason: 'strategy_focus' };
    if (clan.state?.goal?.controlledBy === 'player' && clan.state.goal.status !== 'completed') {
        return { ok: true, skipped: true, reason: 'player_order_active' };
    }
    if (number(clan.level) >= 3) return { ok: true, skipped: true };
    const service = invoke('GameServer/Clan/ClanEquipmentService');
    let result;
    try { result = await service.resolveClan(clan, clan.state?.productionGoal || null, { ...options, ownerSection: 'productionGoal' }); }
    catch (error) {
        if (error.code !== 'clan_planning_deferred') throw error;
        return { ok: true, retryable: true, reason: 'clan_planning_deferred' };
    }
    if (!result.ok || result.persistedGoal) return result;
    if (!result.goal && !result.recruitmentScan) return result;
    const saved = await Database.updateAutonomousClanGoal({ clanId: clan.id, ownerSection: 'productionGoal',
        goal: result.goal || clan.state?.productionGoal || null,
        expectedUpdatedAt: result.expectedUpdatedAt ?? number(clan.state?.updatedAt),
        recruitmentDemand: result.recruitmentDemand, recruitmentScan: result.recruitmentScan, eventType: null });
    if (!saved.ok) return { ...saved, reason: saved.code };
    return { ...result, ok: true, goal: saved.goal, retryable: !!result.continuation,
        ...(result.continuation ? { reason: 'clan_planning_deferred' } : {}) };
}

// A clan whose review met an action still leased by an earlier process: its
// review waits for the lease end (`until`), the event that ends this wait,
// instead of being raised again on every pass until the lease runs out.
const leaseWaits = new Map();

function releaseLeaseWaits(at = Date.now()) {
    for (const [clanId, until] of leaseWaits) {
        if (until > at) continue;
        leaseWaits.delete(clanId);
        ReviewEvents.changed(clanId, 'pending_review');
    }
}

// The other end of the wait: this process resolved an action of the clan
// before its lease ran out.
function endLeaseWait(clanId) {
    if (!leaseWaits.delete(number(clanId))) return;
    Diagnostics.count('clan_review', 'lease_wait', 'resolved');
    ReviewEvents.changed(number(clanId), 'pending_review');
}

// The open plan and supplies actions of the drained clans, one read per
// drain. A pending action takes the change (it reads its input when it
// runs); otherwise a running one, with its lease end.
async function openReviewActions(clanIds) {
    const types = [ACTION_TYPES.PLAN, ACTION_TYPES.SUPPLIES];
    const rows = await Database.execute([`SELECT a.clanId, a.actionType, a.status, a.leaseUntil, a.availableAt, s.mode FROM clan_actions a
        JOIN clan_simulation_clans s ON s.clanId = a.clanId
        WHERE a.clanId IN (${clanIds.map(() => '?').join(',')}) AND a.actionType IN (?, ?) AND a.status IN ('pending','running')`,
    [...clanIds, ...types]], 'clan-review:active');
    Diagnostics.count('clan_review', 'active_read', 'batched');
    Diagnostics.count('clan_review', 'active_read', 'replaced', clanIds.length * types.length);
    return (rows || []).map((row) => ({
        clanId: optNum(row.clanId), actionType: str(row.actionType), status: str(row.status),
        leaseUntil: optNum(row.leaseUntil), availableAt: optNum(row.availableAt)
    }));
}

async function reviewClanLevels(clanIds) {
    const rows = await Database.execute(
        [`SELECT id, level FROM clans WHERE id IN (${clanIds.map(() => '?').join(',')})`, clanIds],
        'clan-review:levels'
    );
    const levels = [];
    for (const row of rows || []) {
        const id = number(row?.id);
        if (id > 0 && row.level !== undefined && row.level !== null
            && String(row.level).trim() !== '' && Number.isFinite(Number(row.level))) {
            levels.push({ clanId: id, level: number(row.level) });
        }
    }
    return levels;
}

async function scheduleReviews() {
    const at = Date.now();
    releaseLeaseWaits(at);
    const events = await ReviewEvents.drain(Database);
    if (!events.length) return;
    const clanIds = events.map(event => event.clanId);
    let openRows, levels;
    try {
        openRows = await openReviewActions(clanIds);
        levels = await reviewClanLevels(clanIds);
    } catch (error) {
        for (const event of events) for (const cause of event.causes) ReviewEvents.changed(event.clanId, cause);
        throw error;
    }
    const plan = requireNative().clanSvcAgPlanReviewSchedule(
        at, [...leaseWaits].map(([clanId, until]) => ({ clanId, until })), events, openRows, levels
    );
    for (const u of plan.leaseWaitUpdates) {
        leaseWaits.set(u.clanId, u.until);
        Diagnostics.count('clan_review', 'lease_wait', 'parked');
    }
    for (const clanId of plan.requeuePendingReviewClans) ReviewEvents.changed(clanId, 'pending_review');
    for (const step of plan.enqueues) {
        const event = events[step.eventIndex];
        try {
            await Database.enqueueClanAction({
                clanId: step.clanId, actionType: step.actionType, priority: step.priority,
                coalescePending: step.coalescePending,
                actionKey: `clan:${step.clanId}:event:${randomUUID()}:${step.actionType}`, payload: { reasons: event.causes }
            });
        } catch (error) {
            ReviewEvents.changed(event.clanId, 'review_retry');
            for (const rest of events.slice(step.eventIndex)) for (const cause of rest.causes) ReviewEvents.changed(rest.clanId, cause);
            throw error;
        }
    }
}

async function bootstrap() {
    if (bootstrapped || Date.now() < bootstrapRetryAt) return { attempted: 0, created: 0 };
    bootstrapped = true;
    // The flag only keeps one bootstrap in flight: a failed one is rerun by the
    // first resolve pass after one normal clan interval, not by every
    // continuation pass (a lasting fault would rerun all its reads each second).
    try { return await bootstrapOnce(); } catch (error) {
        bootstrapped = false;
        bootstrapRetryAt = Date.now() + Config.resolveIntervalMs;
        throw error;
    }
}

async function bootstrapOnce() {
    let afterId = 0, coalesced = 0;
    for (;;) {
        const page = await Database.repairClanProgressionQueue({ afterId });
        coalesced += page.cancelled;
        if (!page.scanned) break;
        afterId = page.afterId;
        // The repair also runs with players online; never hold main's DB
        // queue for the whole saved backlog (64 actions / 8 ms per transaction,
        // yielding at the next action boundary).
        await new Promise(resolve => setImmediate(resolve));
    }
    if (coalesced) utils.infoSuccess('ClanAction', 'coalesced %d obsolete progression actions', coalesced);
    const playerManaged = await Database.ensurePlayerManagedClans();
    const clans = await Database.fetchClansNeedingAction(Config.resolveBatchSize * 4);
    const { recoveryPlans } = requireNative().clanSvcAgPlanBootstrap(
        clans.map((c) => ({ clanId: optNum(c.clanId), updatedAt: optNum(c.updatedAt) })), [], BOOTSTRAP_RECOVERY_VERSION
    );
    let created = 0;
    for (const plan of recoveryPlans) {
        const result = await Database.enqueueClanAction({
            clanId: plan.clanId, actionKey: plan.actionKey, actionType: ACTION_TYPES.PLAN,
            coalescePending: true, priority: 75, payload: { reason: 'runtime_bootstrap', clanId: plan.clanId }
        });
        if (result.created) created += 1;
    }
    let titleCreated = 0, titleAttempted = 0;
    if (Config.llmTitleManagementEnabled !== false && TitleService.available()) {
        const titleClans = await Database.fetchAutonomousClansNeedingTitles(Math.max(64, Config.maxBotClans));
        titleAttempted = titleClans.length;
        const { titlePlans } = requireNative().clanSvcAgPlanBootstrap([], titleClans.map((c) => ({
            clanId: optNum(c.clanId), memberCount: optNum(c.memberCount),
            memberIdSum: optNum(c.memberIdSum), maxMemberId: optNum(c.maxMemberId)
        })), BOOTSTRAP_RECOVERY_VERSION);
        for (const plan of titlePlans) {
            const result = await Database.enqueueClanAction({
                clanId: plan.clanId, actionKey: plan.actionKey, actionType: ACTION_TYPES.TITLES,
                priority: 20, coalescePending: true, payload: { reason: 'untitled_members', rosterKey: plan.rosterKey }
            });
            if (result.created) titleCreated += 1;
        }
    }
    DiagnosticConfig.developerDiagnostics && (metrics.bootstraps += 1);
    DiagnosticConfig.developerDiagnostics && (metrics.planned += created + titleCreated);
    return { attempted: clans.length, created, playerManaged, titleAttempted, titleCreated, coalesced };
}

async function scheduleTitleReview(clan) {
    const plan = requireNative().clanSvcAgPlanTitleReview(
        Boolean(clan), optNum(clan?.id), optNum(clan?.level), str(clan?.state?.mode),
        Boolean(TitleService.available()),
        (clan?.members || []).map((m) => ({ characterId: optNum(m.characterId || m.id), hasTitle: Boolean(String(m.title || '').trim()) }))
    );
    if (!plan.shouldSchedule) return { ok: true, scheduled: false, reason: plan.reason };
    const queued = await Database.enqueueClanAction({
        clanId: clan.id, actionKey: plan.actionKey, actionType: ACTION_TYPES.TITLES,
        priority: 20, coalescePending: true,
        payload: { reason: 'untitled_members', memberIds: plan.missingIds, rosterKey: plan.rosterKey }
    });
    if (queued.created) DiagnosticConfig.developerDiagnostics && (metrics.planned += 1);
    return queued;
}

async function scheduleNext(clan, goal, parentAction, delayMs = 0) {
    const playerType = goal?.controlledBy === 'player' ? OrderService.actionTypeForGoal(goal) : undefined;
    const plan = requireNative().clanSvcAgPlanScheduleNext({
        hasClan: Boolean(clan), clanId: optNum(clan?.id), clanLevelRaw: optNum(clan?.level),
        clanMode: str(clan?.state?.mode), hasGoal: Boolean(goal), goalType: str(goal?.type),
        goalStatus: str(goal?.status), goalControlledBy: str(goal?.controlledBy),
        goalTargetLevelRaw: optNum(goal?.target?.level), goalPlanKind: str(goal?.plan?.kind),
        goalUpdatedAtRaw: optNum(goal?.updatedAt), playerActionType: playerType ?? undefined,
        parentActionIdRaw: optNum(parentAction?.id), delayMsRaw: optNum(delayMs), now: Date.now()
    });
    if (!plan.shouldSchedule) return { ok: true, scheduled: false, reason: 'goal_completed_or_missing' };
    const queued = await Database.enqueueClanAction({
        clanId: clan.id, actionKey: plan.actionKey, actionType: plan.actionType,
        coalescePending: true, priority: plan.priority, availableAt: plan.availableAt,
        payload: {
            parentActionId: plan.parentActionId, goalUpdatedAt: plan.goalUpdatedAt,
            goalType: plan.goalType, plan: plan.planKind
        }
    });
    if (queued.created) DiagnosticConfig.developerDiagnostics && (metrics.planned += 1);
    return queued;
}

async function schedulePlanAfterLevelUp(clan, parentAction) {
    const actionKey = `clan:${Number(clan.id)}:after:${Number(parentAction.id)}:goal_plan:level_up`;
    const queued = await Database.enqueueClanAction({
        clanId: clan.id,
        actionKey,
        actionType: ACTION_TYPES.PLAN,
        priority: 100,
        payload: {
            parentActionId: Number(parentAction.id),
            reason: 'level_up'
        }
    });
    if (queued.created) DiagnosticConfig.developerDiagnostics && (metrics.planned += 1);
    return queued;
}

async function schedulePlanAfterMarketMiss(clan, parentAction) {
    const actionKey = `clan:${Number(clan.id)}:after:${Number(parentAction.id)}:goal_plan:market_replan`;
    const queued = await Database.enqueueClanAction({
        clanId: clan.id,
        actionKey,
        actionType: ACTION_TYPES.PLAN,
        priority: 100,
        payload: {
            parentActionId: Number(parentAction.id),
            reason: Contracts.REASON_CODES.MARKET_NO_OFFER
        }
    });
    if (queued.created) DiagnosticConfig.developerDiagnostics && (metrics.planned += 1);
    return queued;
}

async function loadClan(clanId) {
    const clan = await GoalService.clanProjectionById(clanId);
    if (clan) ReviewEvents.track(clan);
    else ReviewEvents.untrack(clanId);
    return clan;
}

async function execute(action, options = {}) {
    const projectionStartedAt = DiagnosticConfig.developerDiagnostics ? RealClock.now() : 0;
    const clan = await loadClan(action.clanId).finally(() => {
        DiagnosticConfig.developerDiagnostics && StageMetrics.record(metrics.stages, 'projection', RealClock.now() - projectionStartedAt);
    });
    if (!clan) return { ok: false, code: 'target_not_autonomous' };
    const payload = actionPayload(action);
    const { deadlineAt } = requireNative().clanSvcAgComputeExecutionWindow(
        RealClock.now(), optNum(options.deadlineAt), RealClock.isAccelerated(),
        RealClock.scale(), Number(Config.actionLeaseMs)
    );
    const actionType = String(action.actionType);
    const executeStartedAt = DiagnosticConfig.developerDiagnostics ? RealClock.now() : 0;
    let result;
    try {
        switch (actionType) {
            case ACTION_TYPES.PLAN: {
                const productionRequest = clan.state?.recruitmentDemand || clan.state?.recruitmentScan;
                const execPlan = requireNative().clanSvcAgPlanGoalExecution(
                    optNum(clan.level), str(clan.state?.mode), str(clan.state?.goal?.controlledBy),
                    str(clan.state?.goal?.status), str(productionRequest?.ownerSection),
                    str(payload.reason), (payload.reasons || []).map(str), Contracts.REASON_CODES.MARKET_NO_OFFER
                );
                if (execPlan.mode === 'below3_production_chain') {
                    const main = await GoalService.resolveClan(clan, { actionId: Number(action.id), reviewCauses: payload.reasons || [] });
                    if (!main.ok || main.advanced?.ok) { result = main; break; }
                    const fresh = await loadClan(clan.id);
                    await scheduleNext(fresh, fresh.state?.goal, action);
                    if (ReviewEvents.cashLevelGoal(fresh) && fresh.state.goal.status === 'completed') { result = main; break; }
                    const production = await resolveProduction(fresh, { reviewCauses: payload.reasons || [] });
                    result = { ...main, ok: production.ok !== false, retryable: !!production.retryable || !!production.continuation,
                        reason: production.reason || main.reason,
                        production: { ownerSection: 'productionGoal', goalKey: production.goal?.goalKey || null,
                            reason: production.reason, joined: production.joined?.accepted || null } };
                    break;
                }
                result = execPlan.mode === 'player_order'
                    ? await OrderService.resolveClan(clan, {
                        actionId: Number(action.id),
                        reasonCode: execPlan.marketNoOffer ? Contracts.REASON_CODES.MARKET_NO_OFFER : ''
                    })
                    : await GoalService.resolveClan(clan, { actionId: Number(action.id), reviewCauses: payload.reasons || [] });
                break;
            }
            case ACTION_TYPES.CONTRIBUTION:
                result = await EconomyService.resolveClan(clan, { deadlineAt });
                break;
            case ACTION_TYPES.PRODUCTION:
                result = await resolveProduction(clan, { reviewCauses: payload.reasons || [] });
                break;
            case ACTION_TYPES.SUPPLIES:
                result = await WarehouseService.resolveClan(clan, { deadlineAt,
                    batchSize: Config.warehouseDepositBatchSize });
                if (number(clan.level) >= 1 && result?.reason !== 'warehouse_level_unavailable') {
                    const exchange = await invoke('GameServer/Clan/ClanWarehouseEquipmentService').resolveClan(clan.id, { deadlineAt });
                    result.exchanged = number(exchange.exchanged); result.warehousePending = exchange.pending === true;
                }
                await scheduleProduction(clan);
                break;
            case ACTION_TYPES.WAREHOUSE:
                result = await WarehouseService.resolveClan(clan, {
                    batchSize: 1,
                    deadlineAt,
                    actionId: Number(action.id)
                });
                {
                    const exchange = await invoke('GameServer/Clan/ClanWarehouseEquipmentService').resolveClan(clan.id, { deadlineAt });
                    result.exchanged = number(exchange.exchanged); result.warehousePending = exchange.pending === true;
                }
                break;
            case ACTION_TYPES.MARKET:
                result = await MarketService.resolveClan(clan, { actionId: Number(action.id) });
                break;
            case ACTION_TYPES.PARTY:
                result = await PartyService.resolveClan(clan, {
                    actionId: Number(action.id),
                    rng: Math.random
                });
                break;
            case ACTION_TYPES.TITLES:
                result = await TitleService.resolveClan(clan);
                break;
            default:
                return { ok: false, code: 'unknown_clan_action_type' };
        }
    } finally {
        const durationMs = DiagnosticConfig.developerDiagnostics ? RealClock.now() - executeStartedAt : 0;
        DiagnosticConfig.developerDiagnostics && StageMetrics.record(metrics.stages, 'execute', durationMs);
        DiagnosticConfig.developerDiagnostics && StageMetrics.record(metrics.stages, `execute:${actionType}`, durationMs);
    }
    return result || { ok: true };
}

function settledOutcome(action, { resolved, result, ok, reasonCode }, startedAt) {
    if (ok) {
        DiagnosticConfig.developerDiagnostics && (metrics.succeeded += 1);
        recordAction(action, 'succeeded');
    } else {
        DiagnosticConfig.developerDiagnostics && (metrics.failed += 1);
        recordAction(action, 'failed');
        record(metrics.reasonCounts, reasonCode);
    }
    return { ...resolved, result, durationMs: RealClock.now() - startedAt };
}

async function resolveAction(action, options = {}) {
    const startedAt = RealClock.now();
    let resolutionRecorded = false;
    let settled = null;
    DiagnosticConfig.developerDiagnostics && (metrics.running += 1);
    recordAction(action, 'running');
    try {
        const result = await execute(action, options);
        const actionType = str(action.actionType);
        const partyClan = actionType === ACTION_TYPES.PARTY
            && str(result?.code || result?.reason) === Contracts.REASON_CODES.PARTY_NOT_READY
            ? await loadClan(action.clanId) : null;
        const outcome = requireNative().clanSvcAgEvaluateActionOutcome(
            actionType, packResult(result), str(partyClan?.state?.mode) === 'autonomous',
            Contracts.REASON_CODES.PARTY_NOT_READY, delayConfig()
        );
        const { ok, reasonCode, retryDelay, deferReasonCode } = outcome;
        if (retryDelay !== null && retryDelay !== undefined) {
            const deferStartedAt = DiagnosticConfig.developerDiagnostics ? RealClock.now() : 0;
            const released = await Database.releaseClanAction({
                actionId: action.id, availableAt: Date.now() + retryDelay,
                expectedAttempt: action.attempt, expectedLeaseUntil: action.leaseUntil,
                continuation: true, reasonCode: deferReasonCode ?? null
            }).finally(() => {
                DiagnosticConfig.developerDiagnostics && StageMetrics.record(metrics.stages, 'defer', RealClock.now() - deferStartedAt);
            });
            if (!released.ok) {
                DiagnosticConfig.developerDiagnostics && (metrics.releaseConflicts += 1);
                return released;
            }
            DiagnosticConfig.developerDiagnostics && (metrics.deferred += 1);
            DiagnosticConfig.developerDiagnostics && (metrics.retried += 1);
            recordAction(action, 'deferred');
            record(metrics.reasonCounts, reasonCode);
            return { ...released, deferred: true, result, durationMs: RealClock.now() - startedAt };
        }
        const settleStartedAt = DiagnosticConfig.developerDiagnostics ? RealClock.now() : 0;
        const resolved = await Database.resolveClanAction({
            actionId: action.id, status: ok ? 'succeeded' : 'failed', result, reasonCode
        }).finally(() => {
            DiagnosticConfig.developerDiagnostics && StageMetrics.record(metrics.stages, 'settle', RealClock.now() - settleStartedAt);
        });
        if (!resolved.ok) {
            DiagnosticConfig.developerDiagnostics && (metrics.releaseConflicts += 1);
            return resolved;
        }
        if (!resolved.idempotent) metrics.resolved += 1;
        resolutionRecorded = true;
        if (resolved.idempotent) return resolved;
        settled = { resolved, result, ok, reasonCode };

        const followUpStartedAt = DiagnosticConfig.developerDiagnostics ? RealClock.now() : 0;
        try {
            const clan = await loadClan(action.clanId);
            const goal = clan?.state?.goal || null;
            const activeStrategy = clan ? require('./ClanStrategyPolicy').active(clan) : null;
            const playerActionType = goal?.controlledBy === 'player' ? OrderService.actionTypeForGoal(goal) : undefined;
            const followUp = requireNative().clanSvcAgPlanActionFollowUp({
                actionType, ok, hasClan: Boolean(clan), clanLevelRaw: optNum(clan?.level),
                clanMode: str(clan?.state?.mode), hasGoal: Boolean(goal), goalType: str(goal?.type),
                goalStatus: str(goal?.status), goalControlledBy: str(goal?.controlledBy),
                goalTargetLevelRaw: optNum(goal?.target?.level), goalPlanKind: str(goal?.plan?.kind),
                goalPolicyStrategy: str(goal?.policy?.strategy), strategyActive: Boolean(activeStrategy),
                strategyLastDecisionAt: optNum(activeStrategy?.lastDecisionAt),
                playerOrderActionType: playerActionType ?? undefined,
                marketNoOfferCode: Contracts.REASON_CODES.MARKET_NO_OFFER,
                result: packResult(result), cfg: delayConfig()
            });
            if (followUp.scheduleTitleReview) await scheduleTitleReview(clan);
            if (followUp.scheduleProduction) await scheduleProduction(clan);
            if (followUp.followUpKind === 'plan_after_level_up') {
                await schedulePlanAfterLevelUp(clan, action);
            } else if (followUp.followUpKind === 'strategy_review') {
                await scheduleNext(clan, { type: 'strategy', status: 'executing', updatedAt: followUp.strategyReviewUpdatedAt }, action, followUp.followUpDelayMs);
                if (followUp.strategyAlsoScheduleGoal) await scheduleNext(clan, goal, action);
            } else if (followUp.followUpKind === 'next_goal') {
                await scheduleNext(clan, goal, action, followUp.followUpDelayMs);
                if (followUp.retried) DiagnosticConfig.developerDiagnostics && (metrics.retried += 1);
            } else if (followUp.followUpKind === 'plan_after_market_miss') {
                await schedulePlanAfterMarketMiss(clan, action);
            }
        } finally {
            DiagnosticConfig.developerDiagnostics && StageMetrics.record(metrics.stages, 'follow_up', RealClock.now() - followUpStartedAt);
        }
        return settledOutcome(action, settled, startedAt);
    } catch (error) {
        const reasonCode = error?.message || 'clan_action_exception';
        if (settled) {
            // The action itself is already settled; only its follow-up
            // scheduling failed, so report the stored status, not a failure.
            record(metrics.reasonCounts, 'clan_follow_up_exception');
            utils.infoWarn('ClanAction', 'follow-up of %s action %d failed: %s', String(action.actionType), Number(action.id), reasonCode);
            return { ...settledOutcome(action, settled, startedAt), followUpError: reasonCode };
        }
        const settleStartedAt = DiagnosticConfig.developerDiagnostics ? RealClock.now() : 0;
        const resolved = await Database.resolveClanAction({
            actionId: action.id,
            status: 'failed',
            result: { error: reasonCode },
            reasonCode: 'clan_action_exception'
        }).finally(() => {
            DiagnosticConfig.developerDiagnostics && StageMetrics.record(metrics.stages, 'settle', RealClock.now() - settleStartedAt);
        });
        if (resolved?.ok) {
            if (!resolved.idempotent && !resolutionRecorded) metrics.resolved += 1;
            resolutionRecorded = true;
        } else {
            DiagnosticConfig.developerDiagnostics && (metrics.releaseConflicts += 1);
        }
        DiagnosticConfig.developerDiagnostics && (metrics.failed += 1);
        record(metrics.reasonCounts, 'clan_action_exception');
        return { ok: false, code: 'clan_action_exception', error: reasonCode };
    } finally {
        const durationMs = DiagnosticConfig.developerDiagnostics ? Math.max(0, RealClock.now() - startedAt) : 0;
        DiagnosticConfig.developerDiagnostics && (metrics.durationMs += durationMs);
        DiagnosticConfig.developerDiagnostics && (metrics.durationSamples += 1);
        DiagnosticConfig.developerDiagnostics && (metrics.durationMaxMs = Math.max(metrics.durationMaxMs, durationMs));
        DiagnosticConfig.developerDiagnostics && StageMetrics.record(metrics.stages, 'total', durationMs);
        if (Number.isFinite(Number(options.deadlineAt)) && RealClock.now() > Number(options.deadlineAt)) {
            DiagnosticConfig.developerDiagnostics && (metrics.budgetOverruns += 1);
        }
        DiagnosticConfig.developerDiagnostics && (metrics.running = Math.max(0, metrics.running - 1));
    }
}

const ClanActionService = {
    config: Config,
    actionTypes: ACTION_TYPES,
    bootstrap,
    startEvents(onWake) { return ReviewEvents.start(invoke('GameServer/Bot/Population/BotLifeState'), invoke('GameServer/AfkTrade/AfkTradeService'), onWake); },
    stopEvents() { leaseWaits.clear(); ReviewEvents.stop(); },
    hasEvents: () => ReviewEvents.pending() > 0,
    scheduleReviews,
    scheduleTitleReview,
    reviewDelayFor,
    resolveAction,

    resolveBatch(options = {}) {
        if (!Config.enabled) return Promise.resolve({ attempted: 0, claimed: 0, resolved: 0, released: 0, succeeded: 0, failed: 0, leftRunning: 0, budgetStopped: false });
        const { budgetMs, safeLimit } = requireNative().clanSvcAgComputeBatchParams(
            optNum(options.limit), optNum(options.budgetMs), Number(Config.actionBatchSize), Number(Config.resolveBudgetMs)
        );
        const batchStartedAt = DiagnosticConfig.developerDiagnostics ? RealClock.now() : 0;
        const bootstrapStartedAt = DiagnosticConfig.developerDiagnostics ? RealClock.now() : 0;
        return bootstrap().catch((error) => {
            // Recovery is retried by the next pass; the queued actions still run.
            utils.infoWarn('ClanAction', 'bootstrap failed: %s', error?.message || error);
            return { attempted: 0, created: 0, error: error?.message || String(error) };
        }).finally(() => {
            DiagnosticConfig.developerDiagnostics && StageMetrics.record(metrics.stages, 'bootstrap', RealClock.now() - bootstrapStartedAt);
        }).then(async (boot) => {
            const summary = {
                bootstrap: boot,
                attempted: 0,
                claimed: 0,
                resolved: 0,
                released: 0,
                succeeded: 0,
                failed: 0,
                leftRunning: 0,
                budgetStopped: false
            };
            await scheduleReviews();
            if (DiagnosticConfig.developerDiagnostics) await refreshQueueStats();
            // Bootstrap and queue telemetry are admission overhead, not clan
            // work. Starting the execution budget before those reads caused a
            // live queue to claim and release the same oldest action forever
            // whenever SQLite needed more than the 80ms idle budget.
            const deadlineAt = RealClock.now() + budgetMs;
            let drained = false;
            while (summary.attempted < safeLimit) {
                if (RealClock.now() >= deadlineAt) {
                    summary.budgetStopped = true;
                    DiagnosticConfig.developerDiagnostics && (metrics.budgetStops += 1);
                    break;
                }
                const claimStartedAt = DiagnosticConfig.developerDiagnostics ? RealClock.now() : 0;
                const { effectiveLeaseMs } = requireNative().clanSvcAgComputeExecutionWindow(
                    0, undefined, RealClock.isAccelerated(), RealClock.scale(), Number(Config.actionLeaseMs)
                );
                const claim = await Database.claimClanAction({
                    leaseMs: effectiveLeaseMs
                }).finally(() => {
                    DiagnosticConfig.developerDiagnostics && StageMetrics.record(metrics.stages, 'claim', RealClock.now() - claimStartedAt);
                });
                DiagnosticConfig.developerDiagnostics && (metrics.leaseRecoveries += number(claim?.recovered));
                const action = claim?.action || null;
                if (!action) { drained = true; break; }
                DiagnosticConfig.developerDiagnostics && (metrics.claimed += 1);
                summary.claimed += 1;
                DiagnosticConfig.developerDiagnostics && (metrics.queueAgeMs += Math.max(0, Date.now() - number(action.createdAt, Date.now())));
                DiagnosticConfig.developerDiagnostics && (metrics.queueAgeSamples += 1);
                recordAction(action);

                if (RealClock.now() >= deadlineAt) {
                    const releaseStartedAt = DiagnosticConfig.developerDiagnostics ? RealClock.now() : 0;
                    const released = await Database.releaseClanAction({
                        actionId: action.id,
                        expectedAttempt: action.attempt,
                        expectedLeaseUntil: action.leaseUntil,
                        unstarted: true
                    }).finally(() => {
                        DiagnosticConfig.developerDiagnostics && StageMetrics.record(metrics.stages, 'release', RealClock.now() - releaseStartedAt);
                    });
                    if (released.ok) {
                        DiagnosticConfig.developerDiagnostics && (metrics.releasedUnstarted += 1);
                        summary.released += 1;
                    } else {
                        DiagnosticConfig.developerDiagnostics && (metrics.releaseConflicts += 1);
                    }
                    summary.budgetStopped = true;
                    DiagnosticConfig.developerDiagnostics && (metrics.budgetStops += 1);
                    break;
                }

                const resolvedBefore = metrics.resolved;
                const result = await resolveAction(action, { deadlineAt });
                endLeaseWait(action.clanId);
                summary.attempted += 1;
                if (result.status === 'succeeded') summary.succeeded += 1;
                if (result.status === 'failed' || result.ok === false) summary.failed += 1;
                if (metrics.resolved > resolvedBefore) summary.resolved += 1;
            }
            // The caller reads only queue.ready, and only to continue soon: a
            // drained queue (no claimable action) has none ready, and a budget
            // stop continues anyway. Read the stats only when the batch limit
            // stopped the loop (the same path with the diagnostics on).
            const readStats = !drained && !summary.budgetStopped;
            Diagnostics.count('clan_actions', 'queue_stats', readStats ? 'read' : 'skipped');
            const queue = readStats ? await refreshQueueStats() : { ready: 0 };
            summary.leftRunning = number(queue.running);
            summary.queue = queue;
            return summary;
        }).finally(() => {
            DiagnosticConfig.developerDiagnostics && StageMetrics.record(metrics.stages, 'batch_total', RealClock.now() - batchStartedAt);
        });
    },

    metrics() {
        if (!DiagnosticConfig.developerDiagnostics) return { enabled: false };
        return {
            bootstraps: metrics.bootstraps,
            planned: metrics.planned,
            claimed: metrics.claimed,
            resolved: metrics.resolved,
            running: metrics.running,
            succeeded: metrics.succeeded,
            failed: metrics.failed,
            retried: metrics.retried,
            deferred: metrics.deferred,
            budgetStops: metrics.budgetStops,
            budgetOverruns: metrics.budgetOverruns,
            releasedUnstarted: metrics.releasedUnstarted,
            releaseConflicts: metrics.releaseConflicts,
            leaseRecoveries: metrics.leaseRecoveries,
            durationAvgMs: metrics.durationSamples ? Math.round(metrics.durationMs / metrics.durationSamples) : 0,
            durationMaxMs: metrics.durationMaxMs,
            queueAgeMs: metrics.queueAgeMs,
            queueAgeSamples: metrics.queueAgeSamples,
            queueAgeAvgMs: metrics.queueAgeSamples ? Math.round(metrics.queueAgeMs / metrics.queueAgeSamples) : 0,
            queuePending: metrics.queuePending,
            queueReady: metrics.queueReady,
            queueRunning: metrics.queueRunning,
            queueExpiredRunning: metrics.queueExpiredRunning,
            queueOldestPendingAgeMs: metrics.queueOldestPendingAgeMs,
            queueOldestReadyAgeMs: metrics.queueOldestReadyAgeMs,
            queueOldestRunningAgeMs: metrics.queueOldestRunningAgeMs,
            queueMaxAttempt: metrics.queueMaxAttempt,
            queueObservedAt: metrics.queueObservedAt,
            stages: StageMetrics.snapshot(metrics.stages),
            actionCounts: Object.fromEntries(metrics.actionCounts.entries()),
            reasonCounts: Object.fromEntries(metrics.reasonCounts.entries())
        };
    },

    resetMetrics() {
        bootstrapped = false;
        bootstrapRetryAt = 0;
        Object.keys(metrics).forEach((key) => {
            if (metrics[key] instanceof Map) metrics[key].clear();
            else metrics[key] = 0;
        });
    }
};

module.exports = ClanActionService;
