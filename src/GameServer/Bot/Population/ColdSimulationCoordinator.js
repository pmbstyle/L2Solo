const DiagnosticConfig = require('./PopulationConfig');
const { collectionPagesWithBytes, PAGE_BYTES } = require('./ColdMessagePages');
const StateWire = require('./ColdStateWire');
const path = require('path');
const fs = require('fs');
const { randomUUID } = require('crypto');
const { Worker } = require('worker_threads');
const { performance } = require('perf_hooks');

const Config = invoke('GameServer/Bot/Population/PopulationConfig');
const FailureLog = invoke('FailureLog');
const Database = invoke('Database');
const Metrics = invoke('GameServer/Bot/Population/PopulationMetrics');
const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const LifeEvents = invoke('GameServer/Bot/Population/BotLifeEvents');
const DataCache = invoke('GameServer/DataCache');
const NpcShopBuyLists = invoke('GameServer/World/Generics/NpcShopBuyLists');
const BotMarketPricing = invoke('GameServer/Bot/Economy/BotMarketPricing');
const SpotProfiles = invoke('GameServer/Bot/Population/SpotProfiles');
const ClanSocial = invoke('GameServer/Clan/ClanSocialRuntime');
const HuntEfficiency = invoke('GameServer/Bot/AI/BotHuntEfficiency');
const BackgroundPartyState = invoke('GameServer/Bot/Population/BackgroundPartyState');
const GlobalChat = invoke('GameServer/Bot/Population/BotGlobalChat');
const ColdSimulationOwner = invoke('GameServer/Bot/Population/ColdSimulationOwner');
const RaidEncounterScope = invoke('GameServer/RaidBoss/RaidEncounterScope');
const CraftShopService = invoke('GameServer/Bot/Economy/CraftShopService');
const CraftWorkshopService = invoke('GameServer/Bot/Economy/CraftWorkshopService');
const AfkMarket = invoke('GameServer/Bot/Economy/BotAfkMarketService');
const ColdBuffService = invoke('GameServer/Bot/Economy/ColdBuffService');
const World = invoke('GameServer/World/World');
const EconomyContext = invoke('GameServer/Bot/Economy/EconomyContext');
const Protocol = require('./ColdSimulationProtocol');
const { ColdEconomyDecisions, echoHolds } = require('./ColdEconomyDecision');
const { TTL_MS: COMPETITION_TTL_MS } = require('./ColdCompetitionActions');
const { STEP_MS: PVP_STEP_MS } = require('./PvpEncounterBudget');
const ColdStateDelta = require('./ColdStateDelta');
const InventorySummary = require('./InventorySummary');
const RestartBackoff = require('../../../WorkerRestartBackoff');
const RealClock = require('../../../RealClock');
const { ColdCommitQueue } = require('./ColdCommitQueue');
const StepLateness = require('./StepLateness');
const { ColdSnapshotQueue } = require('./ColdSnapshotQueue');
const ColdSafetyTransport = require('./ColdSafetyTransport');
const ColdNpcPlanningCatalog = require('./ColdNpcPlanningCatalog');
const TableChannel = require('./ColdTableChannel');
const TownNpcCatalog = require('../Economy/TownNpcCatalog');
const Trace = require('../DecisionTrace');
const EconomyCommit = require('../Economy/EconomyCommit');
const DecisionEvents = require('../AI/DecisionEvents');
const Situations = require('../Situations');
// An own lines' look refused for its authority: the row moved since the look (stale) or
// the body was handed over (fenced).
const STALE_LOOK = new Set(['stale_market_review', 'hot_handoff_fenced']);
const HOT_LINE_STALE_MAX_RETRIES = 3;
const HOT_LINE_STALE_WINDOW_MS = 10_000;
const HOT_LINE_STALE_BACKOFF_MS = 1_000;
const RecomputeGeneration = require('./RecomputeGeneration');

const ClanRaidRoster = require('../../Clan/ClanRaidRoster');
const GeodataEngine = require('../../Geodata/GeodataEngine');
require('../../Geodata/GeodataEngineNative').install(GeodataEngine);
const SpotValueTable = require('../AI/SpotValueTable');
// Private main-thread provenance survives the queue's shallow clone but is
// excluded from JSON/wire sizing and cannot be supplied by a Worker message.
const PROPOSAL_SOURCE = Symbol('cold-proposal-source');
const CLAN_BEFORE = Symbol('cold-clan-before');
// A command error that is not the bot's (the write queue it waits on failed).
const SHARED_FAILURE = Symbol('cold-command-shared-failure');
// Not the bot's fault: the database (busy, locked, any SQLite error) or a write
// it waited on. Quarantining every commanding bot for it would stall the world
// for minutes after a short outage, so it is a plain retry counted once on main.
function sharedCommandFailure(error) {
    return !!error?.[SHARED_FAILURE] || error?.code === 'ERR_SQLITE_ERROR'
        || /SQLITE_BUSY|database is locked/i.test(String(error?.message || ''));
}
// The promise, or `timedOut` after ms. The timer is cleared when the race
// settles: a pending one kept the process (shutdown, every cold-worker test)
// alive the full ms after the awaited work had ended.
function within(promise, ms, timedOut = undefined) {
    let timer = null;
    return Promise.race([promise, new Promise((resolve) => { timer = RealClock.setTimeout(() => resolve(timedOut), ms); })])
        .finally(() => RealClock.clearTimeout(timer));
}

// Longest stretch the initial full snapshot builds rows without yielding.
const SNAPSHOT_SLICE_MS = 50;
function snapshotRefreshMs() {
    return Math.max(2000, Number(Config.coldWorkerSnapshotRefreshMs) || 10000);
}

const yieldToLoop = require('../../EventLoopTurn');

// The worker's npc_offers catalogue: the town offers the gear planner buys from
// (ColdNpcPlanningCatalog) and main's NPC price table (BotMarketPricing.npcPriceRows,
// rows without a town), from which the worker prices every NPC-sold item as main
// does: a craft input's cost (FirstPrice) as much as gear. An offer never undercuts
// the table (same sellers, same rows), so the worker's cheapest is main's.
function npcPlanningCatalogRows() {
    return Object.freeze([...ColdNpcPlanningCatalog.buildRows({
        items: DataCache.items || [],
        townNpcSellers: TownNpcCatalog.sellersByTown(),
        fetchForNpc: (npcSelfId) => NpcShopBuyLists.fetchForNpc(npcSelfId)
    }), ...BotMarketPricing.npcPriceRows()]);
}

// Main's copy of the worker's planning lookup: the catalogue rows the worker was last
// sent (sendPlanningCatalog rebuilds it from them) over main's board, the table the
// worker's mirrors. A read main takes for a near bot (a party's funded-bridge read,
// PartyStay.joins) prices from the offers the worker's does for a far one. Built on
// first read only while no worker was sent a catalogue.
let npcLookup = null;
function npcLookupOver(rows) {
    return ColdNpcPlanningCatalog.createLookup(rows, () => {
        const AfkTrade = invoke('GameServer/AfkTrade/AfkTradeService');
        return AfkTrade.isBoardReady() ? AfkTrade.boardIndex() : null;
    });
}
function npcPlanningLookup() {
    return npcLookup ||= npcLookupOver(npcPlanningCatalogRows());
}

const HEAP_SNAPSHOT_DIR = path.join(__dirname, '..', '..', '..', '..', 'tmp', 'heap');

// Diagnostics (coldWorkerHeapSnapshot): Node writes one snapshot of the worker's heap as it nears
// its cap (Heap.<date>.<time>.<pid>.<thread>.<seq>.heapsnapshot). Armed until this process has
// written one, so a restarted worker does not write another. The worker's execArgv carries only
// these flags: the server's own --openssl-legacy-provider is process-wide and a worker rejects it.
function heapSnapshotOptions() {
    if (Config.coldWorkerHeapSnapshot !== true) return {};
    try {
        fs.mkdirSync(HEAP_SNAPSHOT_DIR, { recursive: true });
        const own = `.${process.pid}.`;
        if (fs.readdirSync(HEAP_SNAPSHOT_DIR).some(name => name.includes(own) && name.endsWith('.heapsnapshot'))) return {};
    } catch (error) {
        utils.infoWarn('ColdWorker', 'heap snapshot disabled: %s', error.message);
        return {};
    }
    return { execArgv: ['--heapsnapshot-near-heap-limit=1', `--diagnostic-dir=${HEAP_SNAPSHOT_DIR}`] };
}

const emptyBusyWindow = () => ({ activeMs: 0, idleMs: 0, maxElu: 0, lagMs: 0, lateMax: null });

function isNewerState(candidate, baseline) {
    if (!candidate) return false;
    if (!baseline) return true;
    const candidateRev = Number(candidate.simulation?.revision || 0);
    const baselineRev = Number(baseline.simulation?.revision || 0);
    if (candidateRev !== baselineRev) return candidateRev > baselineRev;
    return Number(candidate.updatedAt || 0) > Number(baseline.updatedAt || 0);
}

function extractFenceOption(options) {
    if (options && typeof options === 'object' && options.releaseFence === false) return { release: false };
    if (typeof options === 'symbol') return { release: true, hasToken: true, token: options };
    if (options && typeof options === 'object') {
        if (Object.hasOwn(options, 'fenceToken') && options.fenceToken !== undefined) {
            return { release: true, hasToken: true, token: options.fenceToken };
        }
        if (Object.hasOwn(options, 'ok') && options.ok === false) {
            return { release: true, hasToken: true, token: null };
        }
    }
    return { release: true, hasToken: false, token: undefined };
}

class ColdSimulationCoordinator {
    constructor(options = {}) {
        this.WorkerClass = options.WorkerClass || Worker;
        this.workerPath = options.workerPath || path.join(__dirname, 'ColdSimulationWorker.js');
        this.tableChannel = options.tableChannel || TableChannel.shared;
        this.worker = null;
        this.workerEpoch = null;
        this.safetyTransport = null;
        this.population = null;
        this.started = false;
        this.stopping = false;
        this.stopPromise = null;
        this.ready = false;
        this.snapshotsLoaded = false;
        this.lastHeartbeatAt = 0;
        this.busyWindow = emptyBusyWindow();
        // The worker's cumulative step lateness counts at the last health line, and that
        // line's window (StepLateness.summary plus its counts): the perf report reads it.
        this.stepLateTaken = null;
        this.stepLateWindow = null;
        this.lastWorkerMessage = null;
        this.terminateCause = null;
        this.lastWatchdogAt = 0;
        this.lastWorkerSnapshot = {};
        this.workerDiagnostics = null;
        this.workerDiagnosticsSeq = 0;
        this.diagnosticsResyncAt = 0;
        // Always on (PopulationStatus.nearText): the near decisions the bodies
        // took, refused as older than the held one, or dropped (the bot cooled
        // or has no body before its decision arrived).
        this.nearDecisions = { accepted: 0, refused: 0, dropped: 0, linesStale: 0 };
        this.hotLineStaleRetries = new Map();
        this.hotLineStaleTimers = new Map();
        this.workerMaxInFlight = null;
        this.workerPlayer = null;
        this.restartCount = 0;
        this.loadedAt = 0;
        this.restartTimer = null;
        this.watchdogTimer = null;
        this.reconcileTimer = null;
        this.snapshotContinuationTimer = null;
        this.historyCleanupTimer = null;
        this.historyCleanupInFlight = null;
        this.seen = new Set();
        this.economyDecisions = new ColdEconomyDecisions();
        this.unsubscribeWishRemovals = LifeState.subscribePublications(packet => {
            if (packet.kind === 'remove') {
                this.economyDecisions.forget(packet.characterId);
                EconomyContext.forget(packet.characterId);
                this.clearHotLineStaleRetry(packet.characterId);
                return;
            }
            if (packet.previousState?.phase === 'hot' && packet.state?.phase !== 'hot') {
                this.clearHotLineStaleRetry(packet.characterId);
            }
        });
        this.seenOrder = [];
        this.waiters = new Map();
        this.partyGoalRequests = 0;
        this.commandTail = Promise.resolve();
        this.competitionFrameAdmission = null;
        this.competitionActions = new (invoke('GameServer/Bot/Population/ColdCompetitionActions').ColdCompetitionActions)({
            life: LifeState, owner: ColdSimulationOwner,
            memory: invoke('GameServer/Social/InteractionMemoryRuntime'),
            parties: BackgroundPartyState,
            personaFor: state => invoke('GameServer/Bot/AI/BotPersona').of(state),
            conflictsEnabled: () => Config.coldCompetitionConflictsEnabled === true,
            pvpEnabled: () => Config.coldCompetitionPvpEnabled === true,
            incrementalPvp: true,
            onEncounter: encounter => invoke('GameServer/Bot/Population/PvpEncounterRuntime').register(encounter),
            contestContextAllowed: (state, event) => {
                const physical = invoke('GameServer/Bot/Population/BotRoute').physicalSpot(state.loc);
                const spot = SpotProfiles.findById(event.spotId);
                return physical?.id === event.spotId && (['revenge', 'clan_war'].includes(event.action) || !!spot?.npcEntries?.some(row => Number(row.selfId) === event.npcId));
            },
            participantAllowed: id => !this.isFenced(id),
            releaseForecasts: events => this.post('competition_release', { events: events.map(e => ({ at: e.at, action: e.action,
                actor: { id: e.actor.id, partyId: e.actor.partyId || null }, peer: { id: e.peer.id, partyId: e.peer.partyId || null } })) }),
            onState: id => {
                const state = LifeState.cachedState(id);
                if (state) this.markDirty(state, { critical: true, reason: 'competition_action' });
            },
            canRun: () => !this.stopping && this.ready && this.snapshotsLoaded && !this.pauseReasons.size
                && !this.queue?.flushing && !Database.pending()
                && Number(Metrics.currentEventLoopLag()) < 40
        });
        this.commandInflight = new Map();
        this.commitAcknowledgements = new Map();
        // characterId -> { startedAt, ack }: a leader whose ack waits for its deferred
        // party work (overdueReason reads the age; stop() waits for the acks).
        this.heldAcks = new Map();
        this.fenceLeases = new Map();
        this.fencedBots = new Set();
        this.deferredColdResync = new Map();
        this.pauseReasons = new Set();
        this.snapshotQueue = new ColdSnapshotQueue({
            pageSize: Config.coldWorkerSnapshotPageSize || 48,
            playerPageSize: Config.coldWorkerSnapshotPlayerPageSize || 32,
            maxDeferralMs: Config.coldWorkerSnapshotMaxDeferralMs || 5000,
            lagThrottleMs: Config.coldWorkerSnapshotLagThrottleMs || Config.schedulerLagThrottleMs || 40,
            lagAbortMs: Config.coldWorkerSnapshotLagAbortMs || Config.schedulerLagAbortMs || 120
        });
        this.snapshotInFlight = null;
        this.snapshotInFlightInitial = false;
        this.snapshotRefreshPending = false;
        this.snapshotBootstrapPending = false;
        this.criticalSnapshotInFlight = null;
        this.snapshotLast = {
            mode: 'none',
            rows: 0,
            pages: 0,
            durationMs: 0,
            deferred: false,
            error: null
        };
        this.counters = {
            workersStarted: 0,
            workerExits: 0,
            workerErrors: 0,
            workerRestarts: 0,
            invalidMessages: 0,
            invalidReasons: {},
            duplicateMessages: 0,
            messagesIn: 0,
            messagesOut: 0,
            bytesIn: 0,
            bytesOut: 0,
            fences: 0,
            fenceTimeouts: 0,
            commands: 0,
            commandErrors: 0,
            snapshotsSent: 0,
            snapshotPages: 0,
            snapshotFullRuns: 0,
            snapshotDirtyRuns: 0,
            snapshotCriticalRuns: 0,
            snapshotYields: 0,
            snapshotDeferrals: 0,
            afterCommitStepErrors: { partyCache: 0, raidCache: 0, raidSettlement: 0, economyDecision: 0,
                board: 0, boardLimits: 0, equipment: 0, training: 0, party: 0, metrics: 0, announce: 0,
                economyPlan: 0, clanEvents: 0, partyGoals: 0, partyPlans: 0, buff: 0 }
        };
        // Refused commits by reason and stale_command answers,
        // counted always (cheap): the live read of how often a main write
        // lands under a step or leaves the cached copy behind the row.
        // commandDbErrors: commands that failed on the database or a pending
        // write, not on the bot (sharedCommandFailure); the first is logged.
        this.refusals = { commitRefused: {}, staleCommand: 0, commandDbErrors: 0 };
        // Worker faults main sees itself, counted always (cheap): protocol/size faults (no bot or party
        // in the message) and the last fault of any kind. A bot's own faults are counted in the worker
        // (ColdSimulationKernel.fault: backoff, quarantine) and merged in snapshot().
        this.failures = { protocolFaults: 0, faultsByStage: {}, lastFault: null };
        // Review commands answered (always counted, like the refusals): how many
        // came, how they ended (refused by reason) and which steps they carried.
        this.reviews = { sent: 0, ok: 0, refused: {}, plan: 0, buff: 0, training: 0 };
        // Ok commit acks with the state and with the commit's numbers only
        // (ackNumbers), always counted.
        this.ackState = { with: 0, without: 0 };
        this.queue = new ColdCommitQueue({
            targetMs: Config.coldWorkerOrdinaryFlushMs || 2000,
            hardMs: Config.coldWorkerOrdinaryHardMaxMs || 5000,
            p1TargetMs: Config.coldWorkerCriticalFlushMs || 100,
            maxRows: Config.coldWorkerCommitBatchSize || 32,
            maxEntries: Config.coldWorkerQueueMaxEntries || 1024,
            maxBytes: Config.coldWorkerQueueMaxBytes || 4 * 1024 * 1024,
            prepare: (proposal) => this.prepareProposal(proposal),
            // The journal rides the commit transaction (the world outbox), not a write per bot after it.
            // The step commits on the revision it started from (entry.revision).
            commit: (entries) => ColdSimulationOwner.commitBatch(entries.map((entry) => ({ ...entry,
                lifeEvents: LifeEvents.resolvePayload(entry.nextState.characterId, entry.proposal.result?.events) }))),
            afterCommit: (entry, result) => this.afterCommit(entry, result),
            onResults: (results) => {
                // A party leader with deferred party work is acked when that work settles
                // (afterCommit ARCH-NOTE); every other result is acked now.
                const held = results.filter((result) => result.deferred), now = results.filter((result) => !result.deferred);
                const startedAt = Config.developerDiagnostics ? RealClock.now() : 0;
                this.handleCommitResults(now)
                    .catch((error) => { this.finishCommitAcknowledgements(now, false); this.recordError(error); })
                    .finally(() => { if (Config.developerDiagnostics) this.queue.recordStage('ackBuild', RealClock.now() - startedAt); });
                if (!held.length) return;
                // The flush is over here: the deferred party work starts now, not inside it.
                const ack = Promise.all(held.map((result) => result.deferred()))
                    .then(() => this.handleCommitResults(held))
                    .catch((error) => { this.finishCommitAcknowledgements(held, false); this.recordError(error); })
                    .finally(() => {
                        for (const result of held) {
                            const id = Number(result.characterId);
                            if (this.heldAcks.get(id)?.ack === ack) this.heldAcks.delete(id);
                        }
                        if (Config.developerDiagnostics) this.queue.recordStage('partyAck', RealClock.now() - startedAt);
                    });
                const holding = { startedAt: RealClock.now(), ack };
                for (const result of held) this.heldAcks.set(Number(result.characterId), holding);
            },
            onPause: () => this.setPauseReason('commit_queue_high_water', true),
            onResume: () => this.setPauseReason('commit_queue_high_water', false),
            // A full worker window commits at once only within the governor's budget (with a
            // player 80 ms/s): about 1.2-1.85 ms of main per row, so 40-50 steps/s would take 50-90 ms/s
            // of main. Asks one DB slice, admitted while a third of it is left, charged what it took;
            // it commits half the worker's window (windowRows), so one such commit is one short turn.
            admitWindowFlush: () => {
                const pressure = this.desiredWorkerPressure();
                if (pressure.lagMs >= Math.max(1, Number(Config.schedulerLagThrottleMs) || 40)) return null;
                const governor = invoke('GameServer/Bot/Population/BackgroundWorkGovernor');
                const requestedBudgetMs = Math.max(8, Number(Config.schedulerSliceMs) || 12);
                const admission = governor.admit({
                    job: 'cold_commit_window', resource: 'sqlite-heavy',
                    requestedBudgetMs, minimumBudgetMs: Math.ceil(requestedBudgetMs / 3),
                    playerProtected: pressure.player, lagMs: pressure.lagMs
                });
                return admission.ok ? admission.lease : null;
            },
            windowRows: () => Math.ceil((Number(this.workerMaxInFlight) || this.desiredWorkerPressure().maxInFlight) / 2),
            completeWindowFlush: (lease, durationMs) => {
                invoke('GameServer/Bot/Population/BackgroundWorkGovernor').complete(lease, { durationMs });
            }
        });
    }

    start(population = null) {
        if (this.stopPromise) return Promise.resolve(false);
        this.competitionActions.stopping = false;
        if (this.started || Config.enabled === false || Config.backgroundResolverEnabled === false) return Promise.resolve(false);
        this.population = population || this.population;
        this.started = true;
        this.stopping = false;
        return Promise.all([LifeState.init(), BackgroundPartyState.init()]).then(async ([lifeReady, partyReady]) => {
            if (this.stopping) {
                this.started = false;
                return false;
            }
            if (!lifeReady || !partyReady) {
                this.started = false;
                this.recordError(new Error(`cold_population_startup_unavailable:life=${lifeReady ? 'ready' : 'failed'}:party=${partyReady ? 'ready' : 'failed'}`));
                return false;
            }
            // LifeState startup has already released members of historical
            // dissolved parties. Only then is it safe to trim the rows.
            await BackgroundPartyState.purgeHistory();
            await invoke('GameServer/Bot/Population/ColdRaidAuthority').init();
            await ClanSocial.refresh(true);
            await invoke('GameServer/Clan/ClanWarRuntime').refresh(true);
            invoke('GameServer/Bot/Population/ColdOccupationSources').initialise();
            try {
                require('./ColdCombatProfileNative').install(invoke('GameServer/Bot/Population/ColdCombatProfile'));
                require('../AI/BotTargetMatchupNative').install(invoke('GameServer/Bot/AI/BotTargetMatchup'));
                require('../AI/GearAcquisitionPlannerNative').install(invoke('GameServer/Bot/AI/GearAcquisitionPlanner'));
            } catch { /* optional native accelerator fallback */ }
            this.queue.start();
            this.startWorker();
            this.watchdogTimer = RealClock.setInterval(() => this.watchdog(), 1000);
            const encounters = invoke('GameServer/Bot/Population/PvpEncounterRuntime');
            LifeState.everyState().forEach(s => encounters.register(s.stats?.pvpEncounter));
            this.pvpEncounterTimer = setInterval(() => {
                encounters.tick(this.competitionActions)?.catch(error => this.recordError(error));
            }, PVP_STEP_MS);
            this.reconcileTimer = setInterval(() => {
                // The hunted bosses' rows: players engaging or the boss dying.
                RaidEncounterScope.reviewBosses(BackgroundPartyState.raidBossKeys());
                this.tableChannel.flush();
                this.sendSnapshots(false).catch((error) => this.recordError(error));
            }, snapshotRefreshMs());
            this.historyCleanupTimer = setInterval(() => {
                if (this.stopping || this.historyCleanupInFlight) return;
                this.historyCleanupInFlight = BackgroundPartyState.purgeHistory()
                    .catch((error) => this.recordError(error))
                    .finally(() => {
                        this.historyCleanupInFlight = null;
                    });
            }, Math.max(30000, Number(Config.partyHistoryCleanupIntervalMs) || 60 * 60 * 1000));
            this.watchdogTimer.unref?.();
            this.reconcileTimer.unref?.();
            this.historyCleanupTimer.unref?.();
            return true;
        }).catch((error) => {
            this.started = false;
            this.recordError(error);
            return false;
        });
    }

    startWorker() {
        if (this.worker || this.stopping) return;
        this.workerEpoch = `cold-worker:${process.pid}:${randomUUID()}`;
        this.workerDiagnostics = null;
        this.workerDiagnosticsSeq = 0;
        this.diagnosticsResyncAt = 0;
        this.competitionFrameAdmission = null;
        this.ready = false;
        this.snapshotsLoaded = false;
        this.lastHeartbeatAt = RealClock.now();
        this.lastWorkerMessage = null;
        this.terminateCause = null;
        const worker = new this.WorkerClass(this.workerPath, {
            workerData: { workerEpoch: this.workerEpoch, developerDiagnostics: Config.developerDiagnostics === true,
                sharedGeodata: GeodataEngine.sharedDescriptor(), spotTable: SpotValueTable.sharedDescriptor() },
            name: 'l2node-cold-simulation',
            resourceLimits: Config.workerResourceLimits('coldWorkerHeapMb', 'coldWorkerYoungMb'),
            ...heapSnapshotOptions()
        });
        this.worker = worker;
        Metrics.beginColdSafetyEpoch(this.workerEpoch);
        this.attachSafetyTransport();
        DiagnosticConfig.developerDiagnostics && (this.counters.workersStarted += 1);
        const epoch = this.workerEpoch;
        worker.on('message', (message) => { this.onMessage(message, worker, epoch); });
        worker.on('error', (error) => {
            if (this.worker === worker && this.workerEpoch === epoch) this.onWorkerError(error);
        });
        worker.on('exit', (code) => this.onWorkerExit(code, worker, epoch));
    }

    remember(msgId) {
        if (this.seen.has(msgId)) return false;
        this.seen.add(msgId);
        this.seenOrder.push(msgId);
        if (this.seenOrder.length > 4096) this.seen.delete(this.seenOrder.shift());
        return true;
    }

    recordInvalid(reason = 'unknown') {
        DiagnosticConfig.developerDiagnostics && (this.counters.invalidMessages += 1);
        DiagnosticConfig.developerDiagnostics && (this.counters.invalidReasons[reason] = Number(this.counters.invalidReasons[reason] || 0) + 1);
    }

    // The worker's heartbeat carries only the counters changed since its last sent delta. This keeps the
    // table metrics() would give; readers take it from lastWorkerSnapshot.developerDiagnostics and must not modify it.
    mergeDiagnostics(delta) {
        if (delta?.enabled !== true) return;
        if (delta.full === true) {
            const { enabled, thread, counts, durations, detail } = delta;
            this.workerDiagnostics = { enabled, thread, counts: { ...counts }, durations: { ...durations }, detail };
        } else if (this.workerDiagnostics && delta.seq === this.workerDiagnosticsSeq + 1) {
            const table = this.workerDiagnostics;
            Object.assign(table.counts, delta.counts);
            Object.assign(table.durations, delta.durations);
            table.detail = delta.detail;
        } else {
            // A gap, a repeat, or a delta before any full table: ask for a full one, at most once per 5 s.
            if (RealClock.now() - this.diagnosticsResyncAt > 5000) {
                this.diagnosticsResyncAt = RealClock.now();
                this.post('diagnostics_resync', {});
            }
            return;
        }
        this.workerDiagnosticsSeq = delta.seq;
    }

    // The health line's worker numbers since its last line (PopulationStatus.goalText takes them):
    // the busy share as summed active / idle ms, the busiest beat and the longest loop delay.
    noteBusy(payload) {
        const window = this.busyWindow;
        window.activeMs += Number(payload.eluActiveMs) || 0;
        window.idleMs += Number(payload.eluIdleMs) || 0;
        window.maxElu = Math.max(window.maxElu, Number(payload.eventLoopUtilization) || 0);
        window.lagMs = Math.max(window.lagMs, Number(payload.eventLoopLagMaxMs) || 0);
        const late = payload.stepLateMax;
        if (Number(late?.maxMs) > Number(window.lateMax?.maxMs || 0)) window.lateMax = late;
    }

    // Also closes the window of step lateness (stepLateWindow): the steps committed since the last line,
    // the latest one's bot (maxBot) and main's event wait that came off its lateness.
    takeBusyWindow() {
        const window = this.busyWindow;
        this.busyWindow = emptyBusyWindow();
        const counts = this.lastWorkerSnapshot?.stepLate;
        if (Array.isArray(counts)) {
            const since = StepLateness.since(counts, this.stepLateTaken);
            this.stepLateTaken = counts.slice();
            this.stepLateWindow = { ...StepLateness.summary(since, window.lateMax?.maxMs), counts: since,
                maxBot: window.lateMax ? { characterId: window.lateMax.characterId, eventWaitMs: window.lateMax.eventWaitMs } : null };
        }
        window.due = this.stepLateWindow;
        return window;
    }

    // With diagnostics off the payload is stored as sent; with them on the kept table stands in for the delta,
    // also on a trimmed beat and on the "snapshots loaded" payload, which carry none.
    storeWorkerSnapshot(payload, heartbeat) {
        if (!DiagnosticConfig.developerDiagnostics) {
            this.lastWorkerSnapshot = payload;
            return;
        }
        if (heartbeat) this.mergeDiagnostics(payload.developerDiagnostics);
        this.lastWorkerSnapshot = { ...payload, developerDiagnostics: this.workerDiagnostics };
    }

    post(type, payload = {}, msgId = null, bytes = null) {
        if (!this.worker || !this.workerEpoch) return null;
        // The worker has no kernel before it reports `running`: a snapshot page sent earlier only faults
        // (kernel_not_initialized). Every page sender funnels here, so this is the one gate; dropped, not queued.
        if (type === 'snapshot_page' && !this.ready) return null;
        const entries = type === 'snapshot_page' ? payload.rows
            : ['commit_ack', 'command_ack'].includes(type) ? payload.results : [];
        // Table changes reach the worker before the states that read them
        // (parties, memory, recipes, the board's escrow).
        if (entries?.length) this.tableChannel.flush();
        const packed = StateWire.packPayload(type, payload);
        if (packed !== payload) { payload = packed; bytes = null; }
        const message = Protocol.envelope(type, this.workerEpoch, payload, msgId);
        const valid = Protocol.validateEnvelope(message, 'main', { workerEpoch: this.workerEpoch, bytes });
        if (!valid.ok) {
            this.recordInvalid(`out_${type}_${valid.reason}`);
            return null;
        }
        DiagnosticConfig.developerDiagnostics && (this.counters.messagesOut += 1);
        DiagnosticConfig.developerDiagnostics && (this.counters.bytesOut += valid.bytes);
        if (!['command_request', 'command_ack'].includes(type)
            || !(payload.requests || payload.results || []).some(row => row.kind === 'meeting')) message.bytes = valid.bytes;
        this.worker.postMessage(message);
        return message.msgId;
    }

    meetingTermsDigest(input) {
        const request = invoke('GameServer/AfkTrade/TradeMeeting').canonical(input);
        const immutable = [request.token, request.actorA, request.actorB, request.seqA, request.seqB, request.town,
            [request.point.locX, request.point.locY, request.point.locZ],
            request.parties.map(party => [party.phase, party.hotAt, party.revision, party.sequence]),
            request.lines.map(line => [line.payer, line.itemId, line.selfId, line.enchant, line.count, line.price, line.adId, line.adRevision])];
        return require('node:crypto').createHash('sha256').update(JSON.stringify(immutable)).digest('hex');
    }

    requestMeetingPreparation(characterId, request) {
        const id = Number(characterId), token = request?.token;
        if (!this.worker || !this.ready || this.stopping || !request || ![request.actorA, request.actorB].includes(id))
            return Promise.reject(Error('trade_meeting_worker_unavailable'));
        const held = this.commandInflight.get(id);
        if (held?.meetingToken === token) return held;
        if (held?.meetingPending?.meetingToken === token) return held.meetingPending;
        if (held?.meetingToken || held?.meetingPending) return Promise.reject(Error('trade_meeting_preparation_busy'));
        const worker = this.worker, epoch = this.workerEpoch;
        let resolve, reject;
        const promise = new Promise((yes, no) => { resolve = yes; reject = no; });
        Object.assign(promise, { meetingToken: token, epoch, worker, termsDigest: this.meetingTermsDigest(request), resolve, reject, frames: [], reservedPages: 0, reservedBytes: 0 });
        promise.timer = RealClock.setTimeout(() => {
            this.post('command_ack', { results: [{ kind: 'meeting', characterId: id, commandId: token,
                pageIndex: -1, ok: false, reason: 'preparation_timeout' }] });
            this.finishMeetingPreparation(id, promise, null, Error('trade_meeting_preparation_timeout'));
        }, 15000);
        promise.timer.unref?.();
        if (held) held.meetingPending = promise; else this.commandInflight.set(id, promise);
        // This call may originate inside a lifecycle command. Its ACK must
        // release the worker owner before the read-only preparation starts.
        // A postcommit market review can start consent before its resolver's
        // commit_ack clears in_flight in the worker. Wait for this owner's ACK,
        // independently of unrelated commits and the lifecycle command tail.
        const commitAck = this.commitAcknowledgements.get(id)?.promise;
        Promise.all([this.commandTail, commitAck]).then(async ([, acknowledged]) => {
            if (promise.settled) return;
            if (acknowledged === false) throw Error('trade_meeting_source_retired');
            // Shopping can raise its arrival and request consent on the same turn.
            // Let the body's coalesced post finish building before selecting the source.
            if (LifeState.cachedState(id)?.phase === 'hot' && World.registeredActorById(id)?.session?.nearPost) {
                await yieldToLoop();
                if (promise.settled) return;
            }
            if (!this.commandInflight.has(id)) this.commandInflight.set(id, promise);
            if (this.commandInflight.get(id) !== promise || this.worker !== worker || this.workerEpoch !== epoch || this.stopping)
                throw Error('trade_meeting_source_retired');
            const state = LifeState.cachedState(id);
            if (!state) throw Error('trade_meeting_missing_state');
            const queued = this.snapshotQueue.dirty.get(id)?.state;
            // An arrival post may still be waiting in the critical publisher. Put it
            // on this worker's FIFO before consent. The publisher still owns its queue
            // entry and any recipe or memory publications associated with delivery.
            const source = state.phase === 'hot' && queued?.nearSeq > (state.nearSeq || 0)
                && EconomyCommit.sameAuthority(EconomyCommit.authority(state), EconomyCommit.authority(queued)) ? queued : state;
            if (!this.post('snapshot_page', { rows: [StateWire.packEntry({ state: source })] }))
                throw Error('trade_meeting_send_failed');
            const codec = invoke('GameServer/AfkTrade/TradeMeetingCodec');
            const msgId = `meeting:${id}:${token}`;
            const envelope = frame => Protocol.envelope('command_request', epoch,
                { requests: [{ kind: 'meeting', characterId: id, commandId: token, frame }] }, `${msgId}:3`);
            const frames = codec.commandPages(request, envelope, null, { incoming: request.incoming || request.parties.map(party => party.acceptedIncoming || {}) });
            const bytes = frames.reduce((sum, frame) => sum + Buffer.byteLength(JSON.stringify(envelope(frame))), 0);
            // Reserve response headroom in the same global staging budget.
            invoke('GameServer/AfkTrade/TradeMeetingService').adjustTransportPages(4, Math.max(bytes, 4 * 768));
            promise.reservedPages = 4; promise.reservedBytes = Math.max(bytes, 4 * 768);
            for (const frame of frames) if (!this.post('command_request', { requests: [
                { kind: 'meeting', characterId: id, commandId: token, frame }] }, `${msgId}:${frame[2]}`))
                throw Error('trade_meeting_send_failed');
        }).catch(error => this.finishMeetingPreparation(id, promise, null, error));
        return promise;
    }

    finishMeetingPreparation(id, promise, proof, error) {
        const held = this.commandInflight.get(Number(id));
        if (promise.settled) return;
        promise.settled = true;
        RealClock.clearTimeout(promise.timer);
        if (held === promise) this.commandInflight.delete(Number(id)); else if (held?.meetingPending === promise) delete held.meetingPending;
        if (promise.reservedPages) invoke('GameServer/AfkTrade/TradeMeetingService')
            .adjustTransportPages(-promise.reservedPages, -promise.reservedBytes);
        promise.frames = null;
        if (error) promise.reject(error); else promise.resolve(proof);
    }

    cancelMeetingPreparation(token) {
        for (const [id, held] of this.commandInflight) {
            const promise = held.meetingToken === token ? held : held.meetingPending?.meetingToken === token ? held.meetingPending : null;
            if (!promise) continue;
            this.post('command_ack', { results: [{ kind: 'meeting', characterId: id, commandId: token,
                pageIndex: -1, ok: false, reason: 'preparation_discarded' }] });
            this.finishMeetingPreparation(id, promise, null, Error('trade_meeting_preparation_discarded'));
        }
    }

    // payer: the proof's side pays in the terms. A non-paying side's proof (its route and
    // standing offer) holds through its own steps while it keeps its phase; a payer's
    // holds only at the decision and board reads it was made on.
    meetingPreparationCurrent(proof, request, { payer = true } = {}) {
        if (!proof || proof.epoch !== this.workerEpoch || proof.worker !== this.worker || this.stopping) return false;
        const state = LifeState.cachedState(proof.characterId), now = state && EconomyCommit.authority(state);
        if (!now || !proof.authority || now.phase !== proof.authority.phase || now.hotAt !== proof.authority.hotAt) return false;
        if (!payer) return proof.token === request.token;
        if (now.revision !== proof.authority.revision) return false;
        const board = invoke('GameServer/AfkTrade/AfkTradeService').boardIndex();
        const Counters = invoke('GameServer/Bot/Economy/MarketCounters');
        if (!proof.dependencies?.every(([id, boardToken, marketToken, workshopToken]) => {
            const scope = Counters.counterOf(id), grouped = boardToken.startsWith('g:');
            return (grouped ? `g:${board.groupFingerprint(scope)}` : board.itemFingerprint(id)) === boardToken
                && Counters.meetingRevisionOf(scope) === marketToken
                && (grouped ? `g:${CraftWorkshopService.publicScopeDigest(scope)}` : String(CraftWorkshopService.publicRecipeDigest(id))) === workshopToken;
        })) return false;
        return proof.sources.every(([recordId, revision]) => {
            const rows = board.records.get(recordId);
            return rows?.length && rows.every(row => row.revision === revision);
        }) && proof.token === request.token;
    }

    handleMeetingRequest(message, worker, epoch) {
        for (const request of message.payload.requests || []) {
            const identity = Protocol.meetingIdentity(request);
            if (!identity || !request.frame) continue;
            const held = this.commandInflight.get(identity.characterId);
            if (!held || held.meetingToken !== identity.commandId || held.worker !== worker || held.epoch !== epoch) {
                this.post('command_ack', { results: [{ ...identity, pageIndex: request.frame[2], ok: true }] }, message.msgId);
                continue;
            }
            let ok = true, error;
            try {
                const previous = held.frames[request.frame[2]];
                if (previous && JSON.stringify(previous) !== JSON.stringify(request.frame)) throw Error('trade_meeting_consent_changed');
                held.frames[request.frame[2]] = request.frame;
                if (held.frames.filter(Boolean).length === request.frame[3]) {
                    const result = invoke('GameServer/AfkTrade/TradeMeetingCodec').fromPages(held.frames);
                    if (this.meetingTermsDigest(result) !== held.termsDigest) throw Error('trade_meeting_consent_changed');
                    const side = result.actorA === identity.characterId ? 0 : 1;
                    const own = result.parties[side];
                    const proof = { token: result.token, characterId: identity.characterId, sequence: own.sequence,
                        authority: { phase: own.phase, hotAt: own.hotAt, revision: own.revision },
                        route: own.route, survivalCost: own.survivalCost,
                        ...(own.wholeWallet === true ? { wholeWallet: true } : {}),
                        certificates: result.lines.map(line => line.payer === side ? line.certificate : null),
                        dependencies: result.dependencies || [], sources: result.lines.map(line => [line.adId, line.adRevision]), epoch, worker, approved: true };
                    this.finishMeetingPreparation(identity.characterId, held, proof);
                }
            } catch (caught) { ok = false; error = caught; this.finishMeetingPreparation(identity.characterId, held, null, caught); }
            this.post('command_ack', { results: [{ ...identity, pageIndex: request.frame[2], ok,
                ...(error ? { reason: error.message } : {}) }] }, message.msgId);
        }
    }

    requestEconomyLook(characterId) {
        const id = Number(characterId);
        if (this.stopping || !Number.isSafeInteger(id) || id <= 0
            || LifeState.cachedState(id)?.phase !== 'hot') return false;
        // A natural owner event requests its existing canonical worker row.
        // Empty rows retain neither an owner copy nor a snapshot/ACK cursor.
        return !!this.post('snapshot_page', { rows: [], economyOwnerId: id });
    }

    postCollections(type, collections = {}, msgId = null) {
        collections = StateWire.packPayload(type, collections);
        const pages = collectionPagesWithBytes(type, this.workerEpoch, collections, msgId, (value) => {
            this.recordInvalid(`out_${type}_single_item_too_large`);
            return value?.state ? {
                ...value, state: null,
                retryAfterMs: Math.max(1000, Number(value.retryAfterMs) || 10000),
                reason: value.reason || 'state_snapshot_too_large'
            } : null;
        });
        if (!Object.values(collections).some((values) => values?.length)) {
            return this.post(type, Object.fromEntries(Object.keys(collections).map((field) => [field, []])), msgId) ? 1 : 0;
        }
        let sent = 0;
        for (const page of pages) if (this.post(type, page.payload, msgId, page.bytes)) sent++;
        return sent;
    }

    releaseCompetitionForecasts(events, worker, epoch) {
        if (this.stopping || this.worker !== worker || this.workerEpoch !== epoch) return null;
        return this.post('competition_release', { events: events.map(e => ({ at: e.at, action: e.action,
            actor: { id: e.actor.id, partyId: e.actor.partyId || null }, peer: { id: e.peer.id, partyId: e.peer.partyId || null } })) });
    }

    handleCompetitionForecast(forecast, worker, epoch) {
        if (this.stopping || this.worker !== worker || this.workerEpoch !== epoch || !forecast) return;
        const releaseForecasts = events => this.releaseCompetitionForecasts(events, worker, epoch);
        const frame = forecast.frame;
        if (!frame) return;
        const reply = status => {
            if (this.stopping || this.worker !== worker || this.workerEpoch !== epoch) return;
            this.post('competition_release', { events: [], receipt: { frameId: frame.frameId, at: frame.at, status } });
        };
        const accepted = this.competitionFrameAdmission;
        if (accepted?.worker === worker && accepted.epoch === epoch) {
            if (accepted.frameId === frame.frameId && accepted.at === frame.at) {
                reply(accepted.status);
                return;
            }
            if (frame.frameId <= accepted.frameId) return;
        }
        const now = Date.now();
        if (frame.at > now) { reply('deferred'); return; }
        if (now - frame.at > COMPETITION_TTL_MS) { reply('expired'); return; }
        const status = Config.coldCompetitionActionsEnabled
            ? this.competitionActions.submit(frame, { framed: true, releaseForecasts }) ? 'accepted' : 'deferred'
            : 'observed';
        if (status === 'accepted' || status === 'observed') {
            // Install before sending: a lost receipt replays this admission,
            // even after TTL, without installing another action task.
            this.competitionFrameAdmission = { worker, epoch, frameId: frame.frameId, at: frame.at, status };
        }
        reply(status);
    }

    async onMessage(message, worker = this.worker, epoch = this.workerEpoch) {
        if (this.worker !== worker || this.workerEpoch !== epoch) return;
        if (message?.type === 'decision_trace' && Trace.on() && message.epoch === epoch) {
            if (!Number.isSafeInteger(message.id) || message.id <= 0) return;
            const accepted = Trace.accept(message.records);
            if (this.traceEpoch !== epoch) { this.traceEpoch = epoch; this.traceDropped = 0; }
            const dropped = Number(message.dropped);
            if (Number.isSafeInteger(dropped) && dropped >= this.traceDropped) {
                Trace.noteDropped(dropped - this.traceDropped); this.traceDropped = dropped;
            }
            worker.postMessage({ type: 'decision_trace_ack', epoch, id: message.id,
                accepted: Number.isSafeInteger(accepted) ? accepted : 0 }); return;
        }
        const valid = Protocol.validateEnvelope(message, 'worker', { workerEpoch: this.workerEpoch, bytes: message?.bytes });
        if (!valid.ok) {
            this.recordInvalid(`in_${valid.reason}`);
            return;
        }
        try {
            const payload = StateWire.unpackPayload(message.type, message.payload);
            if (payload !== message.payload) message = { ...message, payload };
            this.lastWorkerMessage = message.type === 'ready' ? `ready:${payload?.phase}` : message.type;
        } catch (error) {
            this.recordInvalid(`in_${message.type}_${error.message}`);
            return;
        }
        // A restarted worker numbers its messages from 1 again: a duplicate
        // is the same id from the same worker epoch.
        if (!this.remember(`${epoch}:${message.msgId}`)) {
            DiagnosticConfig.developerDiagnostics && (this.counters.duplicateMessages += 1);
            if (message.type === 'command_request' && message.payload.requests?.some(row => row.kind === 'meeting'))
                this.handleMeetingRequest(message, worker, epoch);
            return;
        }
        DiagnosticConfig.developerDiagnostics && (this.counters.messagesIn += 1);
        DiagnosticConfig.developerDiagnostics && (this.counters.bytesIn += valid.bytes);
        const payload = message.payload || {};
        switch (message.type) {
        case 'command_ack':
            for (const result of payload.results || []) {
                const held = this.commandInflight.get(result.characterId);
                if (held?.meetingToken === result.commandId && result.ok === false) {
                    const error = Error(result.reason || 'trade_meeting_preparation_refused');
                    if (result.reason === 'trade_meeting_purchase_price_changed') error.priceEvidence = result.priceEvidence;
                    if (result.reason === 'trade_meeting_sale_changed') error.saleFingerprint = result.saleFingerprint;
                    if (result.reason === 'trade_meeting_owner_changed') error.ownerChange = { ...result.ownerChange, actorId: result.characterId };
                    this.finishMeetingPreparation(result.characterId, held, null, error);
                }
            }
            break;
        case 'ready':
            if (payload.phase === 'loaded') {
                this.sendPlanningCatalog();
                this.post('init', { config: this.workerConfig(), catalogVersion: utils.buildNumber(),
                    recomputeGeneration: RecomputeGeneration.metadata() });
                try {
                    this.attachTableChannel();
                } catch (error) {
                    // Native source setup failed; use the existing Worker exit
                    // path rather than leave a running child without its feed.
                    this.onWorkerError(error);
                    this.terminateWorker('table_channel_setup_failed');
                }
            } else if (payload.phase === 'running') {
                this.ready = true;
                utils.infoSuccess('ColdWorker', 'running after a %d ms boot', RealClock.now() - this.lastHeartbeatAt);
                this.lastHeartbeatAt = RealClock.now();
                this.syncWorkerPressure();
                if (this.pauseReasons.size) this.post('pause', { reasons: [...this.pauseReasons] });
                await this.sendSnapshots(true);
            } else if (payload.phase === 'snapshots_loaded') {
                this.snapshotsLoaded = true;
                this.loadedAt = RealClock.now();
                this.storeWorkerSnapshot(payload, false);
                utils.infoSuccess('ColdWorker', 'ready states=%d queueHead=%s', Number(payload.states || 0), payload.queueHead?.kind || 'unknown');
            } else if (payload.phase === 'state_loaded') {
                const waiter = this.waiters.get(message.msgId);
                if (waiter) {
                    this.waiters.delete(message.msgId);
                    waiter.resolve(payload);
                }
            } else if (payload.phase === 'economy_plan_ready' && !this.stopping) {
                const id = Number(payload.characterId), state = LifeState.cachedState(id);
                if (state && EconomyCommit.sameAuthority(EconomyCommit.authority(state), payload.authority)) {
                    const beforeWrite = () => {
                        if (this.worker !== worker || this.workerEpoch !== epoch) throw Error('economy_refresh_source_retired');
                    };
                    const decision = payload.economyDecision;
                    if (!decision || decision.updatedAt !== Number(state.updatedAt || 0)
                        || !echoHolds(state, decision.echo)) break;
                    this.economyDecisions.hold(id, decision, state);
                    try {
                        // A plan whose bids could not stand raises its outcome (executePlan).
                        await AfkMarket.executePlan(state, payload.economyPlan, { beforeWrite, preparedState: state })
                            .catch(error => { this.recordError(error); return null; });
                    } finally { this.economyDecisions.release(id); }
                }
            } else if (payload.phase === 'economy_decided' && !this.stopping) {
                // A near bot's decision, taken on its post (payload.near.nearSeq).
                // The body keeps the newest one it got: an older post's decision
                // arriving after it is refused. It never authorizes native spending.
                const id = Number(payload.characterId), state = LifeState.cachedState(id);
                const session = World.registeredActorById(id)?.session;
                if (state?.phase !== 'hot' || !payload.economyDecision || !payload.near || !session?.actor) {
                    this.nearDecisions.dropped++; this.clearHotLineStaleRetry(id); this.relookOwnLines(id, payload.near?.market); break;
                }
                // A newer decision held: its own lines look again at their next situation.
                if (Number(payload.near.nearSeq || 0) < Number(session.heldNearSeq || 0)) {
                    this.nearDecisions.refused++; break;
                }
                this.nearDecisions.accepted++;
                // The held card is the one compact (accept) the body's view reads.
                const decision = this.economyDecisions.acceptNear(id, payload.economyDecision);
                DecisionEvents.receive(session, decision, payload.near);
                // Its own lines' look (own_lines, taken on this post): applied on the hot row
                // as it stands now (the look's lines carry their own revisions); a row moved
                // during the write reloads the hot revision and looks again (bounded/backed off).
                if (payload.near.market) {
                    const hotAuthority = { revision: Number(state.simulation?.revision || 0) };
                    AfkMarket.applyReview(id, payload.near.market, { hotAuthority, canCommitReview: () => {
                        const current = LifeState.cachedState(id);
                        return current?.phase === 'hot' && Number(current.simulation?.revision || 0) === hotAuthority.revision;
                    } }).then(() => {
                        this.clearHotLineStaleRetry(id);
                    }).catch(error => {
                        if (STALE_LOOK.has(error.message)) {
                            this.nearDecisions.linesStale++;
                            this.handleStaleHotOwnLines(id, payload.near.market, error.message);
                        } else FailureLog.note('situations.own_lines_hot', error);
                    });
                }
                // The body acts on its new decision at its next turn, not at its next tick.
                invoke('GameServer/Bot/BotAI').wakeup(session);
            }
            break;
        case 'proposal_batch':
            this.handleProposalBatch(message, worker, epoch);
            break;
        case 'autopilot_plan_result':
        case 'party_goal_result': {
            const waiter = this.waiters.get(message.msgId);
            if (waiter && (!waiter.expectedType || waiter.expectedType === message.type)) {
                this.waiters.delete(message.msgId);
                waiter.resolve(payload);
            }
            break;
        }
        case 'command_request':
            this.handleCommandRequest(message, worker, epoch);
            break;
        case 'spot_command':
            // Two bodies near a player met on a spot (enemy_met): the holder starts its fight
            // when its body may (BotRevenge.fromSpot, counted enemy_met:<outcome>); a far bot
            // displaced off a commanded spot tells its player (command_lost).
            // One failed command never drops the others: counted by site.
            for (const command of payload.commands) {
                try {
                    if (command.kind === 'command_lost') invoke('GameServer/Bot/AI/BotRemoteChat').commandLost(command);
                    else invoke('GameServer/Bot/AI/BotRevenge').fromSpot(command);
                }
                catch (error) { FailureLog.note('cold.spot_command', error); }
            }
            break;
        case 'heartbeat':
            this.lastHeartbeatAt = RealClock.now();
            this.noteBusy(payload);
            this.storeWorkerSnapshot(payload, true);
            if (!this.stopping) Metrics.recordColdSafetyTotals(epoch, payload.safety);
            this.handleCompetitionForecast(payload.competition, worker, epoch);
            break;
        case 'fence_ack':
        case 'drained': {
            const waiter = this.waiters.get(message.msgId);
            if (waiter) {
                this.waiters.delete(message.msgId);
                waiter.resolve(payload);
            }
            break;
        }
        case 'table_resync':
            this.tableChannel.resync(this, message.workerEpoch, payload.names || []);
            break;
        case 'fault':
            DiagnosticConfig.developerDiagnostics && (this.counters.workerErrors += 1);
            // A bot's fault comes once per message (with its stack) and once on
            // entering quarantine (ColdSimulationKernel.fault); repeats are counted there.
            if (payload.quarantined) {
                utils.infoWarn('ColdWorker', '%s quarantined for %d min after %d faults in a row (%s): %s',
                    payload.partyId ? `party ${payload.partyId}` : `bot ${payload.characterId}`, Math.round(Number(payload.holdMs || 0) / 60000), payload.faults, payload.stage, payload.reason);
            } else {
                utils.infoWarn('ColdWorker', 'worker fault%s: %s%s',
                    payload.partyId ? ` party ${payload.partyId} ${payload.stage}`
                        : payload.characterId ? ` bot ${payload.characterId} ${payload.stage}` : '',
                    payload.reason || 'unknown', payload.stack ? `\n${payload.stack}` : '');
            }
            this.failures.lastFault = { reason: payload.reason || 'unknown', stage: payload.stage || null,
                characterId: payload.characterId ?? null, partyId: payload.partyId ?? null, at: Date.now() };
            if (payload.characterId == null && payload.partyId == null) {
                this.failures.protocolFaults += 1;
                this.failures.faultsByStage[payload.stage || 'unknown'] = (this.failures.faultsByStage[payload.stage || 'unknown'] || 0) + 1;
            }
            // The worker will not answer this request (its reply refused by the worker's own
            // validator, or the request refused or failed there): its waiter ends now, as at its timeout.
            if (typeof payload.msgId === 'string' && this.waiters.has(payload.msgId)) {
                const waiter = this.waiters.get(payload.msgId);
                this.waiters.delete(payload.msgId);
                waiter.reject(new Error(String(payload.reason || 'worker_reply_refused')));
            }
            break;
        default:
            break;
        }
    }

    // A new worker epoch gets every table in full; later flushes send changes.
    attachTableChannel() {
        if (this.stopping) return;
        // ARCH-NOTE: no cold worker code reads hot actors. Keep its actor
        // recipient detached until a concrete worker reader needs this stream.
        const worker = this.worker;
        const epoch = this.workerEpoch;
        this.tableChannel.attach(this, epoch, (payload, payloadBytes) => {
            if (this.stopping || this.worker !== worker || this.workerEpoch !== epoch) return false;
            const bytes = Protocol.envelopeBytes(Protocol.envelope('table_page', epoch, {}), payloadBytes) + 256;
            return !!this.post('table_page', payload, null, bytes);
        });
    }

    workerConfig() {
        return {
            developerDiagnostics: Config.developerDiagnostics === true,
            decisionTrace: Trace.on(),
            pvpAggression: Config.pvpAggression,
            // A spot's PvP dispute is carried out here (competition actions, conflicts and PvP on).
            coldCompetitionPvp: Config.coldCompetitionActionsEnabled === true && Config.coldCompetitionConflictsEnabled === true
                && Config.coldCompetitionPvpEnabled === true,
            maxBatch: Math.max(1, Math.min(64, Number(Config.coldWorkerBatchSize) || 64)),
            maxInFlight: this.desiredWorkerPressure().maxInFlight,
            // Normal ambient parties keep their configured cap, while a clan
            // equipment operation may use the native C4 party limit of nine.
            maxAtomicPartySize: Math.max(9, Number(Config.partyMaxSize) || 5),
            flushTargetMs: Math.max(100, Number(Config.coldWorkerOrdinaryFlushMs) || 2000),
            flushHardMs: Math.max(1000, Number(Config.coldWorkerOrdinaryHardMaxMs) || 5000),
            heartbeatMs: Math.max(250, Number(Config.coldWorkerHeartbeatMs) || 1000),
            loopIntervalMs: Math.max(5, Number(Config.coldWorkerLoopIntervalMs) || 20)
        };
    }

    async requestAutopilotPlan(state, permissions) {
        if (!this.worker || !this.ready || !this.snapshotsLoaded || this.stopping) return null;
        const msgId = randomUUID();
        let timer;
        try {
            return await new Promise((resolve, reject) => {
                this.waiters.set(msgId, { resolve, reject, expectedType: 'autopilot_plan_result' });
                timer = RealClock.setTimeout(() => resolve(null), 10000).unref();
                if (!this.post('autopilot_plan_request', { state, permissions }, msgId)) resolve(null);
            });
        } finally {
            RealClock.clearTimeout(timer);
            this.waiters.delete(msgId);
        }
    }

    async requestPartyGoals(party, members, options = {}) {
        const Calculation = invoke('GameServer/Bot/Population/PartyGoalCalculation');
        if (!Calculation.validMembers(party, members)) return { ok: false, reason: 'invalid_party_members' };
        if (!this.worker || !this.ready || !this.snapshotsLoaded || this.stopping)
            return { ok: false, reason: 'worker_not_ready' };
        if (this.partyGoalRequests >= 2) return { ok: false, reason: 'party_goal_busy' };
        const worker = this.worker, epoch = this.workerEpoch;
        const timestamp = Number(options.timestamp || Date.now());
        const replyBy = RealClock.now() + Math.max(50, Math.min(5000, Number(options.timeoutMs) || 5000));
        const expected = Calculation.sources(members);
        const escrowFor = member => AfkMarket.buyOrderEscrow(member.characterId);
        const escrows = members.map(escrowFor);
        const msgId = randomUUID();
        let timer, waitStarted;
        this.partyGoalRequests++;
        try {
            const result = await new Promise((resolve, reject) => {
                this.waiters.set(msgId, { resolve, reject, expectedType: 'party_goal_result' });
                timer = RealClock.setTimeout(() => reject(new Error('party_goal_timeout')), Math.max(1, replyBy - RealClock.now()));
                const payload = { party, members, escrows, timestamp, replyBy };
                const bytes = Protocol.byteLength(Protocol.envelope('party_goal_request', epoch, payload, msgId));
                const pages = bytes <= Protocol.MAX_MESSAGE_BYTES ? [{ payload, bytes }]
                    : members.map((member, pageIndex) => {
                        const page = { ...(pageIndex === 0 ? { party } : { partyId: party.partyId }),
                            members: [member], escrows: [escrows[pageIndex]], timestamp, replyBy,
                            pageIndex, pageCount: members.length };
                        return { payload: page, bytes: Protocol.byteLength(Protocol.envelope('party_goal_request', epoch, page, msgId)) };
                    });
                if (pages.some(page => page.bytes > Protocol.MAX_MESSAGE_BYTES)
                    || pages.some(page => !this.post('party_goal_request', page.payload, msgId, page.bytes)))
                    reject(new Error('party_goal_send_failed'));
                waitStarted = performance.now();
            });
            if (options.onWorkerWait && waitStarted !== undefined) options.onWorkerWait(performance.now() - waitStarted);
            if (this.worker !== worker || this.workerEpoch !== epoch || this.stopping || RealClock.now() >= replyBy) {
                FailureLog.note('cold.party_goal_stale_worker', new Error('party_goal_stale_worker'));
                return { ok: false, reason: 'party_goal_stale_worker' };
            }
            if (!result.ok) return result;
            if (JSON.stringify(result.sources) !== JSON.stringify(expected)
                || JSON.stringify(members.map(escrowFor)) !== JSON.stringify(escrows))
                return { ok: false, reason: 'party_goal_source_changed' };
            return result;
        } catch (error) {
            // No answer by the deadline, or a request the channel refused: the party
            // survives it (it waits and asks again), so each is counted.
            if (error.message === 'party_goal_timeout' || error.message === 'party_goal_send_failed')
                FailureLog.note(`cold.${error.message}`, error);
            return { ok: false, reason: error.message };
        } finally {
            RealClock.clearTimeout(timer);
            this.waiters.delete(msgId);
            this.partyGoalRequests--;
        }
    }

    sendPlanningCatalog() {
        const npcRows = npcPlanningCatalogRows();
        npcLookup = npcLookupOver(npcRows);
        const catalogs = [
            { catalog: 'spots', rows: SpotProfiles.ensure() || [] },
            { catalog: 'npc_offers', rows: npcRows }
        ];
        catalogs.forEach(({ catalog, rows }) => {
            // Count each row once, as sendIncrementalEntries does, instead of
            // serialising every growing page prefix; post() trusts the count.
            const baseBytes = Protocol.byteLength(Protocol.envelope('catalog_page', this.workerEpoch, {
                catalog, rows: [], done: false
            })) + 256;
            let page = [];
            let pageBytes = baseBytes;
            const flush = (done = false) => {
                if (!page.length && !done) return;
                this.post('catalog_page', { catalog, rows: page, done }, null, pageBytes);
                page = [];
                pageBytes = baseBytes;
            };
            for (const row of rows) {
                const rowBytes = Protocol.byteLength([row]) - 2;
                if (page.length && pageBytes + rowBytes + 1 > PAGE_BYTES) flush(false);
                pageBytes += rowBytes + (page.length ? 1 : 0);
                page.push(row);
                if (page.length >= Protocol.MAX_BATCH) flush(false);
            }
            flush(true);
        });
    }

    // Loads a service crafter's recipes into main's cache; the first load
    // publishes its 'recipes' row (CraftWorkshopService), which the worker
    // plans the crafter from.
    async ensureCraftRecipes(state) {
        if (CraftShopService.isServiceCrafter(state)) {
            await CraftWorkshopService.knownFor(state.characterId);
        }
    }

    attachSafetyTransport() {
        if (!this.worker || !this.workerEpoch) return null;
        if (this.safetyTransport?.worker === this.worker && this.safetyTransport.epoch === this.workerEpoch
            && !this.safetyTransport.disposed) return this.safetyTransport;
        this.cancelSafety();
        this.safetyTransport = new ColdSafetyTransport({ worker: this.worker, epoch: this.workerEpoch,
            post: (type, payload, msgId) => this.post(type, payload, msgId),
            isCurrent: (worker, epoch) => this.worker === worker && this.workerEpoch === epoch
                && this.ready && this.snapshotsLoaded && !this.stopping,
            onTotals: (epoch, totals) => Metrics.recordColdSafetyTotals(epoch, totals),
            now: () => RealClock.now(), timeoutMs: Math.max(1000, Number(Config.coldOwnerResolveTimeoutMs) || 10000) });
        return this.safetyTransport;
    }

    safetyCurrent() {
        if (!this.worker || !this.workerEpoch || this.stopping) return null;
        this.attachSafetyTransport();
        return { worker: this.worker, epoch: this.workerEpoch, ready: this.ready && this.snapshotsLoaded };
    }

    safetyExcluded(characterId) {
        return !this.worker || !this.ready || !this.snapshotsLoaded || this.stopping || this.snapshotInFlightInitial
            || this.isFenced(characterId) || this.commandInflight.has(characterId)
            || this.snapshotQueue.dirty.has(characterId);
    }

    canRepairSafety(checkpoint) {
        if (this.safetyExcluded(checkpoint?.characterId) || checkpoint?.phase !== 'cold') return false;
        const state = LifeState.cachedState(checkpoint.characterId);
        if (!state || !Protocol.sameSafetyCheckpoint(checkpoint, Protocol.safetyCheckpoint(state))) return false;
        const loc = state.stats?.craftShop?.loc || state.loc;
        if (![Number(loc?.locX), Number(loc?.locY)].every(Number.isFinite)
            || typeof this.population?.realPlayerSessionsNear !== 'function') return false;
        try { return !this.visibleToRealPlayer(state); } catch (_) { return false; }
    }

    requestSafety(kind, rows, expected) {
        const current = this.safetyCurrent();
        if (!current?.ready || current.worker !== expected?.worker || current.epoch !== expected?.epoch) {
            return Promise.resolve({ ok: false, results: [], reason: 'stale' });
        }
        return this.safetyTransport.request(kind, rows);
    }

    pollSafety(timestamp) {
        return this.safetyTransport?.pulse(RealClock.isAccelerated() ? RealClock.now() : timestamp) || false;
    }

    cancelSafety() {
        this.safetyTransport?.dispose();
        this.safetyTransport = null;
    }

    projectedEntryFor(characterId) {
        if (!this.worker || !this.ready || this.stopping || !this.snapshotsLoaded) {
            return { ok: false, reason: 'worker_not_ready' };
        }
        if (this.isFenced(characterId) || this.commandInflight.has(characterId)) {
            return { ok: false, reason: 'projection_owner_busy' };
        }
        // The safety repair projects from main's own cached state.
        const state = LifeState.cachedState(characterId);
        return state ? { ok: true, entry: { state } } : { ok: false, reason: 'missing_state' };
    }

    snapshotPressure() {
        const scheduler = Metrics.schedulerState || {};
        return {
            lagMs: Math.max(
                Number(Metrics.currentEventLoopLag?.() || 0),
                Number(scheduler.lagMs || 0)
            ),
            player: Number(scheduler.realPlayers || 0) > 0 || scheduler.mode === 'player'
        };
    }

    markDirty(state, options = {}) {
        // Deferred inventory/memory notifications can still carry the object
        // from before a native paid leg. Coalescing that object over the new
        // leg leaves the worker waiting at the old meeting state indefinitely.
        const current = LifeState.cachedState(Number(state?.characterId));
        if (current && (Number(current.simulation?.revision || 0) > Number(state?.simulation?.revision || 0)
            || Number(current.simulation?.revision || 0) === Number(state?.simulation?.revision || 0)
                && Number(current.updatedAt || 0) > Number(state?.updatedAt || 0))) state = current;
        if (!state?.characterId || !this.worker || !this.ready) {
            return { ok: false, reason: 'worker_not_ready' };
        }
        const id = Number(state.characterId);
        if (state.phase === 'cold' && this.isFenced(id)) {
            this.recordDeferredColdResync(id, state, options);
            return { ok: true, reason: 'still_fenced', deferred: true };
        }
        // A full snapshot carries the rows it read at its start; a row saved
        // after that (a bot seeded beside the worker's boot) is queued like any
        // other and goes out after the snapshot (startSnapshotJob drains it).
        const result = this.snapshotQueue.mark(state, options);
        if (result.ok && result.entry.critical && !this.snapshotInFlightInitial) {
            this.flushCriticalSnapshots().catch((error) => this.recordError(error));
        }
        if (this.snapshotQueue.size() >= this.snapshotQueue.pageSize) this.scheduleSnapshotContinuation();
        return result;
    }

    async sendSnapshotPage(rows, options = {}) {
        const payload = {
            rows,
            done: options.done === true,
            initial: options.initial === true,
            ...(options.priority ? { priority: options.priority } : {})
        };
        if (!this.post('snapshot_page', payload, null, options.bytes)) return false;
        DiagnosticConfig.developerDiagnostics && (this.counters.snapshotsSent += rows.length);
        DiagnosticConfig.developerDiagnostics && (this.counters.snapshotPages += 1);
        return true;
    }

    async sendIncrementalEntries(entries, pageSize, priority = null, deadlineAt = Infinity) {
        await invoke('GameServer/Social/InteractionMemoryRuntime').ensureMany(entries.map(entry => Number((entry.state || entry).characterId)));
        // Count each row once instead of serializing every growing page prefix.
        // post() checks the counted upper bound of the envelope against the limit.
        const baseBytes = Protocol.byteLength(Protocol.envelope('snapshot_page', this.workerEpoch, {
            rows: [], done: false, initial: false, ...(priority ? { priority } : {})
        })) + 256;
        let pageBytes = baseBytes;
        let page = [];
        let rowsSent = 0;
        let pagesSent = 0;
        const flush = async () => {
            if (!page.length) return true;
            const rows = page;
            const bytes = pageBytes;
            page = [];
            pageBytes = baseBytes;
            if (!await this.sendSnapshotPage(rows, { initial: false, priority, bytes })) return false;
            rowsSent += rows.length;
            pagesSent += 1;
            DiagnosticConfig.developerDiagnostics && (this.counters.snapshotYields += 1);
            await yieldToLoop();
            return true;
        };

        for (const entry of entries) {
            if (rowsSent + page.length > 0 && RealClock.now() >= deadlineAt) break;
            await this.ensureCraftRecipes(entry.state || entry);
            const row = StateWire.packEntry({ state: entry.state || entry });
            const rowBytes = Protocol.byteLength([row]) - 2;
            const tooLarge = page.length > 0 && pageBytes + rowBytes + 1 > PAGE_BYTES;
            if (tooLarge || page.length >= pageSize) {
                if (!await flush()) return { ok: false, rowsSent, pagesSent };
            }
            pageBytes += rowBytes + (page.length ? 1 : 0);
            page.push(row);
        }
        if (!await flush()) return { ok: false, rowsSent, pagesSent };
        return { ok: true, rowsSent, pagesSent };
    }

    async sendFullSnapshot() {
        ClanSocial.send(this);
        await this.reconcileOrphanedBackgroundParties();
        // Re-read after reconciliation: releasing an invalid party updates
        // cached member ownership and membership. Sending the pre-repair
        // array would immediately seed the worker with the stale party again.
        const states = LifeState.everyState();
        const pageSize = this.snapshotQueue.pageSize;
        const baseBytes = Protocol.byteLength(Protocol.envelope('snapshot_page', this.workerEpoch, {
            rows: [], done: false, initial: true
        })) + 256;
        let pageBytes = baseBytes;
        let page = [];
        let pendingPage = null;
        let pendingBytes = baseBytes;
        let rowsSent = 0;
        let pagesSent = 0;

        const emit = async (rows, done, bytes) => {
            if (!await this.sendSnapshotPage(rows, { done, initial: true, bytes })) return false;
            rowsSent += rows.length;
            pagesSent += 1;
            DiagnosticConfig.developerDiagnostics && (this.counters.snapshotYields += 1);
            await yieldToLoop();
            return true;
        };

        // A page of fresh recipe loads can take most of a second on cold caches;
        // hand the loop back inside a page too, not only between pages.
        let sliceStartedAt = RealClock.now();
        for (let stateIndex = 0; stateIndex < states.length; stateIndex++) {
            if (RealClock.now() - sliceStartedAt >= SNAPSHOT_SLICE_MS) {
                DiagnosticConfig.developerDiagnostics && (this.counters.snapshotYields += 1);
                await yieldToLoop();
                sliceStartedAt = RealClock.now();
            }
            if (stateIndex % pageSize === 0) {
                await invoke('GameServer/Social/InteractionMemoryRuntime').ensureMany(
                    states.slice(stateIndex, stateIndex + pageSize).map(state => Number(state.characterId)));
            }
            const state = states[stateIndex];
            await this.ensureCraftRecipes(state);
            const row = StateWire.packEntry({ state });
            const rowBytes = Protocol.byteLength([row]) - 2;
            const tooLarge = page.length > 0 && pageBytes + rowBytes + 1 > PAGE_BYTES;
            if (tooLarge || page.length >= pageSize) {
                if (pendingPage && !await emit(pendingPage, false, pendingBytes)) return { ok: false, rowsSent, pagesSent };
                pendingPage = page;
                pendingBytes = pageBytes;
                page = [];
                pageBytes = baseBytes;
            }
            pageBytes += rowBytes + (page.length ? 1 : 0);
            page.push(row);
        }
        if (page.length) {
            if (pendingPage && !await emit(pendingPage, false, pendingBytes)) return { ok: false, rowsSent, pagesSent };
            pendingPage = page;
            pendingBytes = pageBytes;
        }
        if (!pendingPage) pendingPage = [];
        if (!await emit(pendingPage, true, pendingBytes)) return { ok: false, rowsSent, pagesSent };
        return { ok: true, rowsSent, pagesSent };
    }

    async reconcileOrphanedBackgroundParties() {
        const statePartyId = (state) => state?.party?.partyId ?? state?.partyId ?? null;
        // Who claims each party, from one pass over every state, instead of
        // a pass over the states for every party.
        const attachedByParty = new Map();
        for (const state of LifeState.everyState()) {
            const partyId = String(statePartyId(state) || '');
            if (!partyId) continue;
            if (!attachedByParty.has(partyId)) attachedByParty.set(partyId, []);
            attachedByParty.get(partyId).push(Number(state.characterId));
        }
        const invalid = BackgroundPartyState.active().map((party) => {
            const memberIds = (party.memberIds || []).map((id) => Number(id)).filter(Boolean);
            const states = memberIds.map((id) => LifeState.cachedState(id)).filter(Boolean);
            const attached = states.filter((state) => (
                String(statePartyId(state) || '') === String(party.partyId)
            ));
            const leaderAttached = attached.some((state) => Number(state.characterId) === Number(party.leaderId));
            const declared = new Set(memberIds);
            const extraAttached = (attachedByParty.get(String(party.partyId)) || []).some((id) => !declared.has(id));
            const reason = !memberIds.length || !states.length
                ? 'orphaned_dissolved_party'
                : !leaderAttached || attached.length !== memberIds.length || extraAttached
                    ? 'party_membership_mismatch'
                    : null;
            return reason ? { party, reason } : null;
        }).filter(Boolean);
        for (const entry of invalid) {
            const { party, reason } = entry;
            const dissolved = await BackgroundPartyState.setStatus(party.partyId, 'dissolved', reason);
            if (dissolved) {
                const released = await LifeState.releaseDissolvedPartyMembers(
                    party.partyId,
                    reason
                );
                Config.developerDiagnostics && console.info('ColdWorker :: dissolved invalid background party %s reason=%s declaredMembers=%d releasedMembers=%d',
                    party.partyId,
                    reason,
                    party.memberIds?.length || 0,
                    released);
            }
        }
        return invalid.map((entry) => entry.party);
    }

    startSnapshotJob(mode, work, pressure = {}) {
        const startedAt = Config.developerDiagnostics ? RealClock.now() : 0;
        this.snapshotInFlightInitial = mode === 'full';
        const job = (async () => {
            try {
                const result = await work();
                if (Config.developerDiagnostics) this.snapshotLast = {
                    mode,
                    rows: Number(result?.rowsSent || 0),
                    pages: Number(result?.pagesSent || 0),
                    durationMs: RealClock.now() - startedAt,
                    deferred: false,
                    error: result?.ok === false ? 'send_failed' : null,
                    lagMs: Number(pressure.lagMs || 0),
                    player: pressure.player === true
                };
                return result;
            } catch (error) {
                if (Config.developerDiagnostics) this.snapshotLast = {
                    mode,
                    rows: 0,
                    pages: 0,
                    durationMs: RealClock.now() - startedAt,
                    deferred: false,
                    error: error?.message || String(error),
                    lagMs: Number(pressure.lagMs || 0),
                    player: pressure.player === true
                };
                throw error;
            } finally {
                this.snapshotInFlight = null;
                this.snapshotInFlightInitial = false;
                if (this.snapshotRefreshPending && this.started && !this.stopping) {
                    this.snapshotRefreshPending = false;
                    setImmediate(() => this.sendSnapshots(false).catch((error) => this.recordError(error)));
                }
                this.flushCriticalSnapshots().catch((error) => this.recordError(error));
                if (this.snapshotQueue.size()) this.scheduleSnapshotContinuation();
            }
        })();
        this.snapshotInFlight = job;
        return job;
    }

    async flushCriticalSnapshots() {
        if (!this.worker || !this.ready || this.snapshotInFlightInitial || this.snapshotBootstrapPending) return false;
        if (this.criticalSnapshotInFlight) return this.criticalSnapshotInFlight;

        const job = (async () => {
            while (this.worker && this.ready) {
                const entries = this.snapshotQueue.takeCritical(this.snapshotQueue.pageSize);
                if (!entries.length) break;
                const result = await this.sendIncrementalEntries(entries, this.snapshotQueue.pageSize, 'P0');
                if (!result.ok) {
                    entries.forEach((entry) => this.snapshotQueue.restoreCritical(entry));
                    break;
                }
                entries.forEach((entry) => this.snapshotQueue.complete(entry, true));
                DiagnosticConfig.developerDiagnostics && (this.counters.snapshotCriticalRuns += 1);
            }
            return true;
        })();
        this.criticalSnapshotInFlight = job;
        job.finally(() => {
            this.criticalSnapshotInFlight = null;
            if (this.snapshotRefreshPending && this.started && !this.stopping) {
                this.snapshotRefreshPending = false;
                setImmediate(() => this.sendSnapshots(false).catch(error => this.recordError(error)));
            }
        }).catch(() => null);
        return job;
    }

    scheduleSnapshotContinuation() {
        if (this.snapshotContinuationTimer || !this.started || this.stopping || !this.worker || !this.ready) return;
        this.snapshotContinuationTimer = setTimeout(() => {
            this.snapshotContinuationTimer = null;
            this.sendSnapshots(false, true).catch(error => this.recordError(error));
        }, 100);
        this.snapshotContinuationTimer.unref?.();
    }

    async sendSnapshots(initial = false, continuation = false) {
        if (!this.worker || !this.ready) return false;
        // Preserve bootstrap intent across a concurrent critical publication.
        // An incremental continuation has no final initial-ready marker.
        if (initial) this.snapshotBootstrapPending = true;
        await ClanSocial.refresh();
        await invoke('GameServer/Clan/ClanWarRuntime').refresh();
        await ClanSocial.enforceOne(this);
        ClanSocial.send(this);
        if (this.snapshotInFlight || this.criticalSnapshotInFlight) {
            this.snapshotRefreshPending = true;
            return false;
        }
        if (this.snapshotBootstrapPending) {
            this.snapshotBootstrapPending = false;
            DiagnosticConfig.developerDiagnostics && (this.counters.snapshotFullRuns += 1);
            return this.startSnapshotJob('full', async () => {
                const result = await this.sendFullSnapshot();
                if (!result?.ok) utils.infoWarn('ColdWorker', 'initial snapshot failed after %d states in %d pages',
                    Number(result?.rowsSent || 0), Number(result?.pagesSent || 0));
                return result;
            });
        }

        if (!this.snapshotQueue.size()) return false;
        const pressure = this.snapshotPressure();
        const plan = this.snapshotQueue.takeNormal(pressure);
        if (plan.deferred) {
            DiagnosticConfig.developerDiagnostics && (this.counters.snapshotDeferrals += 1);
            if (Config.developerDiagnostics) this.snapshotLast = {
                mode: 'deferred',
                rows: 0,
                pages: 0,
                durationMs: 0,
                deferred: true,
                error: null,
                lagMs: pressure.lagMs,
                player: pressure.player
            };
            return false;
        }
        if (!plan.entries.length) return false;

        const governor = invoke('GameServer/Bot/Population/BackgroundWorkGovernor');
        let lease = null;
        if (continuation) {
            const admission = governor.admit({ job: 'cold_snapshots', resource: 'cold-snapshots',
                requestedBudgetMs: Math.max(1, Number(Config.schedulerSliceMs) || 12), minimumBudgetMs: 1,
                playerProtected: pressure.player, lagMs: pressure.lagMs });
            if (!admission.ok) { this.scheduleSnapshotContinuation(); return false; }
            lease = admission.lease;
        }

        DiagnosticConfig.developerDiagnostics && (this.counters.snapshotDirtyRuns += 1);
        return this.startSnapshotJob('dirty', async () => {
            const startedAt = RealClock.now();
            try {
                const result = await this.sendIncrementalEntries(plan.entries, plan.pageSize, null,
                    startedAt + (lease?.budgetMs || Math.max(1, Number(Config.schedulerSliceMs) || 12)));
                if (result.ok) plan.entries.slice(0, result.rowsSent).forEach(entry => this.snapshotQueue.complete(entry, true));
                return result;
            } finally {
                if (lease) governor.complete(lease, { durationMs: RealClock.now() - startedAt });
            }
        }, pressure);
    }

    isFenced(characterId) {
        const id = Number(characterId);
        return (this.fenceLeases.get(id)?.size || 0) > 0 || this.fencedBots.has(id);
    }

    fenceCount(characterId) {
        const id = Number(characterId);
        const leases = this.fenceLeases.get(id);
        if (leases?.size) return leases.size;
        return this.fencedBots.has(id) ? 1 : 0;
    }

    acquireFence(characterId) {
        const id = Number(characterId);
        const token = Symbol('cold-fence');
        let leases = this.fenceLeases.get(id);
        if (!leases) {
            leases = new Set();
            this.fenceLeases.set(id, leases);
        }
        leases.add(token);
        this.fencedBots.add(id);
        return token;
    }

    dropFence(characterId, options = undefined) {
        const id = Number(characterId);
        if (!Number.isFinite(id)) return false;
        const spec = extractFenceOption(options);
        if (!spec.release) return this.isFenced(id);
        const leases = this.fenceLeases.get(id);
        if (spec.hasToken) {
            if (typeof spec.token === 'symbol' && leases?.delete(spec.token) && leases.size === 0) {
                this.fenceLeases.delete(id);
                this.fencedBots.delete(id);
            }
            return this.isFenced(id);
        }
        // Untyped release clears only a manual/untracked fencedBots.add(id)
        // entry and never steals a live Symbol lease token held by a caller.
        if (!leases?.size) this.fencedBots.delete(id);
        return this.isFenced(id);
    }

    recordDeferredColdResync(characterId, state = null, options = {}) {
        const id = Number(characterId);
        if (!Number.isFinite(id) || id <= 0) return;
        const previous = this.deferredColdResync.get(id);
        const reason = String(options?.reason || previous?.reason || 'fence_resync');
        const critical = options?.critical !== false || previous?.critical === true;
        const kept = previous?.state && (!state || isNewerState(previous.state, state))
            ? previous.state : (state || previous?.state || null);
        this.deferredColdResync.set(id, { state: kept, reason, critical });
    }

    flushDeferredColdResync(characterId) {
        const id = Number(characterId);
        const pending = this.deferredColdResync.get(id);
        if (!pending || this.isFenced(id)) return null;
        this.deferredColdResync.delete(id);
        const target = LifeState.cachedState(id) || pending.state;
        if (target?.phase !== 'cold') return null;
        return this.markDirty(target, { reason: pending.reason, critical: pending.critical });
    }

    clearFences() {
        this.fenceLeases.clear();
        this.fencedBots.clear();
        this.deferredColdResync.clear();
    }

    notifyState(state, options = {}) {
        if (!state) return { ok: false, reason: 'missing_state' };
        const id = Number(state.characterId);
        const isOptionsObject = options && typeof options === 'object' && !Object.hasOwn(options, 'ok');
        const dirtyOptions = isOptionsObject ? { ...options } : {};
        delete dirtyOptions.fenceToken;
        delete dirtyOptions.releaseFence;
        const stillFenced = this.dropFence(id, options);
        if (stillFenced && state.phase === 'cold') {
            this.recordDeferredColdResync(id, state, { ...dirtyOptions, critical: dirtyOptions.critical !== false });
            return { ok: true, reason: 'still_fenced' };
        }
        if (!stillFenced) this.deferredColdResync.delete(id);
        return this.markDirty(state, { ...dirtyOptions, critical: dirtyOptions.critical !== false });
    }

    // A trade preparation ended (TradeMeetingService.discard: every end, the accept's too):
    // its far actors' rows go back to the worker. A bot whose command answered that it
    // waits on it is held unscheduled there; the row schedules it again (a bot that
    // still has its schedule keeps it). A fenced bot is the hot handoff's.
    preparationEnded(characterIds) {
        for (const id of characterIds) {
            const state = LifeState.cachedState(Number(id));
            if (state?.phase === 'cold' && !this.isFenced(id)) this.markDirty(state, { critical: true, reason: 'trade_preparation_end' });
        }
    }

    // An owner's release of the fence it took, by id: the fence goes even when
    // the bot has no cached row; a row there is goes back to the worker.
    releaseFence(characterId, state = undefined, options = undefined) {
        const id = Number(characterId);
        if (options === undefined && (typeof state === 'symbol'
            || (state && typeof state === 'object' && !Object.hasOwn(state, 'characterId')
                && (Object.hasOwn(state, 'fenceToken') || Object.hasOwn(state, 'releaseFence') || Object.hasOwn(state, 'ok'))))) {
            options = state;
            state = undefined;
        }
        if (state === undefined) state = LifeState.cachedState(id);
        if (state) return this.notifyState(state, options);
        const stillFenced = this.dropFence(id, options);
        if (!stillFenced) this.flushDeferredColdResync(id);
        return { ok: false, reason: 'missing_state' };
    }

    async acceptColdState(state, timeoutMs = 500, options = undefined) {
        if (typeof timeoutMs === 'symbol' || (timeoutMs && typeof timeoutMs === 'object')) {
            options = timeoutMs;
            timeoutMs = typeof options === 'object' && options !== null ? (options.timeoutMs ?? 500) : 500;
        }
        if (!state) return { ok: false, reason: 'worker_not_ready' };
        const id = Number(state.characterId);
        // The caller's fence ends here even with no worker: a fence held across
        // a worker restart would refuse the bot's commands for good, while the
        // new worker already holds its row from the boot snapshot.
        if (!this.worker || !this.ready) {
            const stillFenced = this.dropFence(id, options);
            if (!stillFenced) this.deferredColdResync.delete(id);
            return { ok: false, reason: 'worker_not_ready' };
        }
        try {
            await invoke('GameServer/Social/InteractionMemoryRuntime').ensureMany([id]);
            await this.ensureCraftRecipes(state);
        } catch (error) {
            const stillFenced = this.dropFence(id, options);
            if (state.phase === 'cold') {
                if (stillFenced) this.recordDeferredColdResync(id, state, { reason: 'accept_cold_error', critical: true });
                else {
                    this.deferredColdResync.delete(id);
                    this.markDirty(state, { reason: 'accept_cold_error', critical: true });
                }
            } else if (!stillFenced) {
                this.flushDeferredColdResync(id);
            }
            throw error;
        }
        const stillFenced = this.dropFence(id, options);
        if (stillFenced) {
            if (state.phase === 'cold') this.recordDeferredColdResync(id, state, { reason: 'accept_cold_deferred', critical: true });
            return { ok: false, reason: 'hot_handoff_fenced' };
        }
        const pendingResync = this.deferredColdResync.get(id);
        this.deferredColdResync.delete(id);
        if (!this.worker || !this.ready) return { ok: false, reason: 'worker_not_ready' };
        const cached = LifeState.cachedState(id);
        if (cached && cached.phase !== 'cold' && isNewerState(cached, state)) {
            return { ok: false, reason: 'not_cold' };
        }
        let followUp = null;
        if (cached?.phase === 'cold' && isNewerState(cached, state)) followUp = cached;
        if (pendingResync?.state?.phase === 'cold' && isNewerState(pendingResync.state, followUp || state)) {
            followUp = pendingResync.state;
        }
        // The row alone: the worker's copy keeps the bot's decision and its
        // first far row restores the card from the bot's saved copy.
        const msgId = this.post('snapshot_page', { rows: [{ state }], done: false, ack: true, initial: false });
        if (!msgId) {
            const target = followUp || (state.phase === 'cold' ? state : null);
            if (target) this.markDirty(target, { reason: pendingResync?.reason || 'accept_cold_send_failed', critical: true });
            return { ok: false, reason: 'state_send_failed' };
        }
        if (followUp) {
            this.markDirty(followUp, { reason: pendingResync?.reason || 'accept_cold_resync', critical: true });
        }
        let timer = null;
        try {
            const payload = await new Promise((resolve, reject) => {
                timer = RealClock.setTimeout(() => reject(new Error('cold_worker_accept_timeout')), Math.max(50, Number(timeoutMs) || 500));
                this.waiters.set(msgId, { resolve, reject });
            });
            return { ok: true, reason: 'accepted', ...payload };
        } catch (error) {
            this.waiters.delete(msgId);
            return { ok: false, reason: error.message };
        } finally {
            RealClock.clearTimeout(timer);
        }
    }

    // Within the activation's radius of a player, on its floor: the safety repair keeps
    // clear of a bot the activation may take.
    visibleToRealPlayer(state) {
        const radius = Math.max(1, Number(Config.activationRadius));
        if (!state || ['pk_hunting', 'traveling'].includes(state.activity) || state.stats?.supplyErrand) return false;
        const candidateLoc = state.stats?.craftShop?.loc || state.loc;
        if (!candidateLoc) return false;
        const queryLoc = { locX: Number(candidateLoc.locX), locY: Number(candidateLoc.locY), locZ: Number(candidateLoc.locZ) };
        if (![queryLoc.locX, queryLoc.locY].every(Number.isFinite)) return false;
        // The index searches XY; the original candidate still reaches the
        // floor policy, including its missing-height fallback.
        if (!Number.isFinite(queryLoc.locZ)) queryLoc.locZ = 0;
        const players = this.population?.realPlayerSessionsNear?.(queryLoc, radius) || [];
        if (!players.length) return false;
        const floor = invoke('GameServer/Bot/Population/FloorAwareActivationPolicy');
        return players.some((playerSession) => {
            const actor = playerSession?.actor;
            if (!actor) return false;
            const playerLoc = {
                locX: Number(actor.fetchLocX?.()),
                locY: Number(actor.fetchLocY?.()),
                locZ: Number(actor.fetchLocZ?.())
            };
            if (![playerLoc.locX, playerLoc.locY, playerLoc.locZ].every(Number.isFinite)) return false;
            const dx = Number(candidateLoc.locX) - playerLoc.locX;
            const dy = Number(candidateLoc.locY) - playerLoc.locY;
            if (!Number.isFinite(dx) || !Number.isFinite(dy) || dx * dx + dy * dy > radius * radius) return false;
            return floor.evaluateCandidate(state, {
                playerLoc,
                candidateLoc,
                reason: 'near_player'
            }).accepted === true;
        });
    }

    handleProposalBatch(message, worker = this.worker, epoch = this.workerEpoch) {
        if (message.payload.capacityBlocked === true) this.queue.capacityBlocked = true;
        const received = message.payload.proposals || [];
        const source = Object.freeze({ worker, epoch });
        let proposals;
        try { proposals = Protocol.expandAtomicGroups(received); }
        catch (_) {
            this.handleCommitResults(received.map(proposal => {
                proposal[PROPOSAL_SOURCE] = source;
                return { ok: false, characterId: proposal.characterId, reason: 'invalid_atomic_group_reference', proposal };
            })).catch(error => this.recordError(error));
            return;
        }
        const rejected = [];
        const sizes = message.payload.proposalBytes;
        const groupBytes = new Map();
        proposals.forEach((proposal, index) => {
            proposal[PROPOSAL_SOURCE] = source;
            // The step's base revision: the commit's only fence.
            if (!Number.isSafeInteger(proposal.revision) || proposal.revision < 0) {
                rejected.push({ ok: false, characterId: Number(proposal.characterId || 0), reason: 'invalid_revision', proposal });
                return;
            }
            let bytes = Array.isArray(sizes) ? sizes[index] : null;
            // Queue pressure counts the expanded proposal, while the incoming
            // frame's size counts the single shared wire copy.
            if (received[index].atomicGroupRef !== undefined && Number.isFinite(bytes)) {
                const group = proposal.atomicGroup;
                if (!groupBytes.has(group.id)) groupBytes.set(group.id, Protocol.byteLength({ atomicGroup: group }));
                bytes += groupBytes.get(group.id) - Protocol.byteLength({ atomicGroupRef: group.id });
            }
            const queued = this.queue.enqueue(proposal, bytes);
            if (!queued.ok) rejected.push({ ok: false, characterId: proposal.characterId, reason: queued.reason, proposal });
            else this.trackCommitAcknowledgement(proposal, source);
        });
        if (rejected.length) this.handleCommitResults(rejected).catch((error) => this.recordError(error));
    }

    trackCommitAcknowledgement(proposal, source) {
        const id = Number(proposal.characterId), previous = this.commitAcknowledgements.get(id);
        if (previous?.proposalId === proposal.proposalId && previous.source.worker === source.worker
            && previous.source.epoch === source.epoch) return;
        previous?.resolve(false);
        let resolve;
        const promise = new Promise(done => { resolve = done; });
        // One small waiter per admitted queue owner; no retained state copy.
        this.commitAcknowledgements.set(id, { proposalId: proposal.proposalId, source, promise, resolve,
            memberIds: proposal.atomicGroup?.memberIds });
    }

    finishCommitAcknowledgements(results, acknowledged = true) {
        for (const result of results) {
            const id = Number(result.characterId), held = this.commitAcknowledgements.get(id);
            const source = result.proposal?.[PROPOSAL_SOURCE];
            if (!held || held.proposalId !== result.proposal?.proposalId
                || source && (held.source.worker !== source.worker || held.source.epoch !== source.epoch)) continue;
            this.commitAcknowledgements.delete(id);
            held.resolve(acknowledged);
        }
    }

    async prepareProposal(proposal) {
        if (proposal.atomicGroup?.raidCommit) {
            if (!invoke('GameServer/Bot/Population/ColdRaidAuthority').prepare(proposal.atomicGroup.raidCommit)) return null;
        }
        // No base state travels with a proposal: a bot main does not hold is
        // refused (prepare_rejected) and the worker requeues it.
        const state = LifeState.cachedState(proposal.characterId);
        if (!state) return null;
        if (Number(state.stats?.clanId) > 0) proposal[CLAN_BEFORE] = { level: state.level, sp: state.sp, inventory: state.inventory };
        const partyId = String(state.party?.partyId || state.partyId || '');
        if (partyId && invoke('GameServer/Bot/Population/HotPartyLifecycle').pending.has(partyId)) return null;
        if (proposal.nextStateDelta) {
            // Never rebase a sparse result over a newer revision.
            if (Number(state.simulation?.revision) !== proposal.revision) return null;
            proposal.nextState = ColdStateDelta.apply(state, proposal.nextStateDelta);
        }
        // The step runs on the revision it started from; the commit refuses a moved one.
        const stepState = { ...state, simulation: { ...state.simulation, revision: proposal.revision } };
        const timestamp = Number(proposal.enqueuedAt || Date.now());
        // The worker's fight has already happened: a forced cleanup trip
        // starts from the state after it, so its exp, adena and loot stay.
        const resolvedState = proposal.nextState;
        if (!resolvedState) return null;
        // The worker recorded this hunt's income: the main thread's level-band
        // table (the hour value of bots without a sample) learns it here.
        HuntEfficiency.observe(resolvedState);
        // A build decided the cleanup trip and the step found the bot free to start it
        // (cleanupNeed: the held stats.cleanupDue); main only starts the trip, which ends
        // the hold: the build decides, main executes the visit's sale.
        const cleanupState = proposal.cleanupNeed ? this.population?.prepareInventoryCleanupProposal?.(
            resolvedState, timestamp, stepState.simulation, stepState, proposal.cleanupNeed) : null;
        if (cleanupState) {
            proposal.inventoryCleanupForced = true;
            delete cleanupState.cleanup;
            // The trip pays here (scroll, fee): the worker's bag fields did not
            // see it, so the commit adds what it moved. A set union: preparing
            // the same proposal again adds nothing twice (a flag left true by it
            // costs one physical write, never a skip).
            const paid = InventorySummary.bagChange(resolvedState.inventory, cleanupState.inventory);
            if (paid.bagChanged) {
                const { bagChanged, changedItemIds, removedItemIds } = InventorySummary.mergeBagChange(proposal, paid);
                Object.assign(proposal, { bagChanged, changedItemIds, removedItemIds });
            }
            return cleanupState;
        }
        // The worker's step result commits as it is: the room at a spot is
        // checked in the worker when the bot arrives there.
        return resolvedState;
    }

    // An own_lines look main could not apply (its row moved during the write, the body
    // left): the decision's bit was cleared where it was taken, so the look is asked
    // again where the bot is (goal_failed:line, the executor's outcome: no rival moved),
    // else its reprice is lost.
    relookOwnLines(id, market) {
        if (market) DecisionEvents.raiseOn(id, 'goal_failed:line');
    }

    clearHotLineStaleRetry(id) {
        const key = Number(id);
        this.hotLineStaleRetries.delete(key);
        const timer = this.hotLineStaleTimers.get(key);
        if (timer) {
            RealClock.clearTimeout(timer);
            this.hotLineStaleTimers.delete(key);
        }
    }

    handleStaleHotOwnLines(id, market, reason) {
        if (!market || this.stopping) return;
        const key = Number(id);
        const nowAt = RealClock.now();
        const prev = this.hotLineStaleRetries.get(key);
        const withinWindow = !!prev && (nowAt - prev.windowAt) < HOT_LINE_STALE_WINDOW_MS;
        const count = withinWindow ? prev.count + 1 : 1;
        const windowAt = withinWindow ? prev.windowAt : nowAt;
        this.hotLineStaleRetries.set(key, { count, windowAt });
        if (count > HOT_LINE_STALE_MAX_RETRIES) return;
        const reload = reason === 'stale_market_review'
            ? LifeState.reloadHotRevision(key).catch(() => null)
            : Promise.resolve(null);
        reload.then(refreshed => {
            if (this.stopping || !this.hotLineStaleRetries.has(key)) return;
            if (refreshed?.advanced) {
                this.relookOwnLines(key, market);
                return;
            }
            if (this.hotLineStaleTimers.has(key)) return;
            const delayMs = HOT_LINE_STALE_BACKOFF_MS * count;
            const timer = RealClock.setTimeout(() => {
                if (this.hotLineStaleTimers.get(key) === timer) this.hotLineStaleTimers.delete(key);
                if (!this.stopping) this.relookOwnLines(key, market);
            }, delayMs);
            timer.unref?.();
            this.hotLineStaleTimers.set(key, timer);
        });
    }

    // A post-commit step that throws is skipped; the commit stays (it is durable). A refusal its owner
    // names with a code (`economy_material_protected`, `cold_postcommit_source_retired`) is logged with
    // the bot; anything else is a bug: counted by step, the first logged with its stack (FailureLog).
    async step(name, characterId, work) {
        try { return await work(); }
        catch (error) {
            DiagnosticConfig.developerDiagnostics && (this.counters.afterCommitStepErrors[name] += 1);
            if (FailureLog.refusal(error)) utils.infoWarn('ColdWorker', 'postcommit %s failed for %s: %s', name, characterId, error.message);
            else FailureLog.note(`cold.postcommit.${name}`, error);
            return undefined;
        }
    }

    // One top-level afterCommit step: its time joins the flush's sum for that
    // step name (gs: afterCommitSteps). Nested steps run untimed inside it.
    // A deferred step runs after the flush and records its own sample.
    async timedStep(entry, name, work, record) {
        if (!entry.stepMs) return this.step(name, entry.nextState.characterId, work);
        const startedAt = performance.now();
        try { return await this.step(name, entry.nextState.characterId, work); }
        finally {
            const ms = performance.now() - startedAt;
            if (record) record(ms); else entry.stepMs[name] = (entry.stepMs[name] || 0) + ms;
        }
    }

    async afterCommit(entry, committed = {}) {
        if (Config.developerDiagnostics === true) invoke('GameServer/Bot/Economy/ConsumptionDiagnostics').publish(
            entry.nextState.characterId, entry.proposal.result?.consumptionDiagnostics, {
                source: 'cold_commit', commandId: entry.proposal.commandId, proposalId: entry.proposal.proposalId,
                revision: committed.revision ?? committed.row?.simulationRevision ?? entry.proposal.revision, sequence: entry.proposal.sequence
            });
        const id = entry.nextState.characterId;
        const step = (name, work) => this.timedStep(entry, name, work);
        const source = entry.proposal[PROPOSAL_SOURCE];
        const sourceCurrent = () => !this.stopping && (!source || source.worker === this.worker && source.epoch === this.workerEpoch);
        const beforeWrite = () => {
            if (!sourceCurrent()) throw Error('cold_postcommit_source_retired');
        };
        // Party work that runs after this flush, in order, while the leader's ack waits.
        const deferred = [];
        const later = (name, work) => deferred.push(() => this.timedStep(entry, name, work,
            (ms) => this.queue.recordStep(name, ms)));
        const committedPartyRow = committed.partyRow || committed.raidPartyRow;
        await step('partyCache', () => {
            // Every member receives the shared row, but only the group's
            // publisher owns it. Its postcommit review may already dissolve
            // the party; a later follower receipt must not resurrect the cache.
            if (committedPartyRow && entry.proposal.partyResolution?.partyId === committedPartyRow.partyId
                && Number(BackgroundPartyState.find(committedPartyRow.partyId)?.revision ?? -1)
                < Number(committedPartyRow.revision)) BackgroundPartyState.acceptRow(committedPartyRow);
        });
        await step('raidCache', () => {
            if (committed.raidRow) invoke('GameServer/Bot/Population/ColdRaidAuthority').accept(committed.raidRow);
        });
        await step('raidSettlement', async () => {
            if (committedPartyRow && entry.proposal.partyResolution?.party?.stats?.raidEncounter?.status === 'defeated') {
                await invoke('GameServer/Bot/Population/ColdRaidWorldBridge').settle(entry.proposal.partyResolution.party, { respawnAt: committed.raidRespawnAt });
            }
        });
        let state = LifeState.cachedState(id) || entry.nextState;
        if (sourceCurrent()) await step('economyDecision',
            () => this.economyDecisions.accept(id, entry.proposal.economyDecision, committed, state));
        if (sourceCurrent() && entry.proposal.market) {
            // The resolve has already advanced native ownership. Capture its
            // accepted authority after commit, never the worker's old revision.
            const coldAuthority = { revision: Number(state.simulation?.revision || 0) };
            const canCommitReview = () => {
                const current = LifeState.cachedState(id);
                return sourceCurrent() && current?.phase === 'cold'
                    && Number(current.simulation?.revision || 0) === coldAuthority.revision;
            };
            await step('board', () => AfkMarket.applyReview(id, entry.proposal.market, { coldAuthority, canCommitReview })
                .catch(error => {
                    if (!STALE_LOOK.has(error.message)) throw error;
                    Situations.note('own_lines:stale@cold'); this.relookOwnLines(id, entry.proposal.market);
                }));
        }
        await step('equipment', () => LifeState.enqueueEquipmentGoalAdvanceForState(state));
        // The bot's own plan, buff and training run in the review command the
        // worker sends on this commit's ack (reviewSteps, executeReviewCommand).
        // Correct only this owner's standing bids against the committed state,
        // even when wish preparation or a board write was deferred; a review
        // that runs a plan corrects them again after it.
        if (sourceCurrent()) await step('boardLimits', async () => {
            const checked = await AfkMarket
                .reviewPurchaseLimits(state, { beforeWrite });
            state = checked.state || state;
        });
        await step('clanEvents', () => invoke('GameServer/Clan/ClanReviewEvents').committedMember(entry.proposal[CLAN_BEFORE], state));
        await step('party', async () => {
            if (entry.proposal.partyResolution?.party) {
                const party = entry.proposal.partyResolution.party;
                // A pending join main recorded after the worker took its copy of
                // the row outlives this blind write; a step that read it answers
                // it (recruitCheck) and writes the row without it.
                const pending = !committedPartyRow && !entry.proposal.partyResolution.recruitCheck && party.status !== 'dissolved'
                    && BackgroundPartyState.find(party.partyId)?.stats?.pendingRecruits;
                if (!committedPartyRow) await BackgroundPartyState.createOrUpdate(pending
                    ? { ...party, stats: { ...(party.stats || {}), pendingRecruits: pending } } : party);
                if (!committedPartyRow && party.stats?.raidEncounter?.status === 'defeated') {
                    await invoke('GameServer/Bot/Population/ColdRaidWorldBridge').settle(party)
                        .catch((error) => utils.infoWarn('RaidBoss', 'cold raid settlement failed for %s: %s',
                            party.partyId, error?.message || error));
                }
                if (party.stats?.raidEncounter?.status === 'failed') {
                    await invoke('GameServer/Clan/ClanEquipmentService').recordRaidFailure(party)
                        .catch((error) => utils.infoWarn('RaidBoss', 'raid failure planning failed for %s: %s',
                            party.partyId, error?.message || error));
                }
                if (party.status === 'dissolved') {
                    await LifeState.clearParty(
                        party.partyId,
                        party.stats?.partyBreakReason || 'party_dissolved'
                    );
                    Metrics.recordPartyDissolution();
                } else {
                    Metrics.recordPartyResolve();
                    // ARCH-NOTE: the duty trips and the re-plan's end run after the flush
                    // but before the leader's commit_ack. Until that ack the kernel holds
                    // every member inFlight (ColdSimulationKernel claim check), so no party
                    // commit can land the party row while main writes it: the worker's
                    // hunt commit writes that row through createOrUpdate ->
                    // saveBackgroundParty, a blind statsJson upsert. The ack then carries
                    // the leader state after the table changes (handleCommitResults).
                    // The worker's party_stay answered trip for a member of a clan or war duty
                    // party: main starts it with its return ticket (PopulationService).
                    const trips = entry.proposal.partyResolution.stayTrips;
                    if (trips?.length && this.population?.applyPartyStayTrips) {
                        later('partyStay', () => this.population.applyPartyStayTrips(party, trips)
                            .catch((error) => FailureLog.note('party.stay_trip', error)));
                    }
                }
            }
        });
        // The re-plan's end clears main's due mark and re-publishes the party row: after the flush.
        if (entry.proposal.partyResolution?.party && this.population?.applyWorkerPartyRequirements) {
            later('partyPlans', () => this.population.applyWorkerPartyRequirements(
                BackgroundPartyState.find(entry.proposal.partyResolution.partyId) || entry.proposal.partyResolution.party,
                entry.proposal.partyResolution));
        }
        // The recruit check the leader's step ran on the party's pending join.
        if (entry.proposal.partyResolution?.recruitCheck && this.population?.applyWorkerPartyJoin) {
            later('partyJoin', () => this.population.applyWorkerPartyJoin(entry.proposal.partyResolution.partyId,
                entry.proposal.partyResolution.recruitCheck));
        }
        if (Config.developerDiagnostics) await step('metrics', () => {
            Metrics.recordBackgroundResolve();
            Metrics.recordCombat(entry.proposal.result?.debug);
            Metrics.recordResolveDuration(Math.max(0, Date.now() - Number(entry.proposal.enqueuedAt || Date.now())));
        });
        await step('announce', () => GlobalChat.maybeAnnounce(state, entry.proposal.result?.events || []));
        // onResults starts it after the flush. A replaced worker or a stop skips the rest:
        // its kernel no longer holds these members inFlight.
        if (deferred.length) entry.deferred = async () => {
            for (const work of deferred) {
                if (this.stopping || source && (source.worker !== this.worker || source.epoch !== this.workerEpoch)) return;
                await work();
            }
        };
        return state;
    }

    // The bot's class training after its commit (its held improvement is carried out in the
    // step's own work, PopulationService.applyColdResolve). `trained.done` tells the review
    // command its training step already ran.
    async reviewCommittedEconomy(state, beforeWrite, trained = {}) {
        if (invoke('GameServer/AfkTrade/TradeMeetingService').hasPreparation(state.characterId)) return LifeState.cachedState(state.characterId) || state;
        // The native commit has released its lease before these actions.
        // Each action validates the current row again inside its writer.
        state = LifeState.cachedState(state.characterId) || state;
        const source = LifeState.cachedState(state.characterId) === state;
        const reviewed = await this.step('training', state.characterId, () => LifeState.reviewTrainingAfterCommit(state, { beforeWrite }));
        // Done only when the review saw the cached state and had nothing to train. A stale source (it returns the newer
        // state untrained), a failed step or a new row from training leaves the review command's training step to run.
        trained.done = source && reviewed === state;
        return reviewed || LifeState.cachedState(state.characterId) || state;
    }

    async handleCommitResults(results = []) {
        const worker = this.worker, epoch = this.workerEpoch;
        for (const result of results) {
            if (!result.ok) this.refusals.commitRefused[result.reason] = (this.refusals.commitRefused[result.reason] || 0) + 1;
        }
        // A committed dissolve of a marked unopened party (the resolver's cancel)
        // wakes its clan once; the atomic group commits all members or none.
        const dissolved = new Set();
        for (const result of results) {
            const change = result.ok ? result.proposal?.atomicGroup?.partyChanges?.[0] : null;
            if (change?.status !== 'dissolved' || dissolved.has(change.partyId)) continue;
            dissolved.add(change.partyId);
            try { ClanRaidRoster.wakeCancelled({ stats: JSON.parse(change.statsJson || '{}') }); }
            catch (error) { this.recordError(error); }
        }
        const current = results.filter(result => {
            const source = result.proposal?.[PROPOSAL_SOURCE];
            return !source || (source.worker === worker && source.epoch === epoch);
        });
        // A retired source gets no ack: its meeting waiters learn it here.
        if (current.length < results.length) this.finishCommitAcknowledgements(results.filter(result => !current.includes(result)), false);
        results = current;
        if (!results.length) {
            this.tableChannel.flush();
            return;
        }
        // A refused commit hands back the row it read: the ack's state carries
        // what main wrote under the step and the next proposal is built on it.
        for (const result of results) {
            if (!result.ok && result.row) LifeState.acceptNewerLifecycleRow(result.row);
        }
        const cancelled = new Set();
        for (const result of results) {
            if (!ClanRaidRoster.CANCEL_REASONS.includes(result.detail)) continue;
            const change = result.proposal?.atomicGroup?.partyChanges?.[0];
            if (!change || cancelled.has(change.partyId)) continue;
            cancelled.add(change.partyId);
            const party = BackgroundPartyState.find(change.partyId);
            if (party?.revision === change.expectedPartyRevision) await ClanRaidRoster.cancelUnopened(party, result.detail);
        }
        if (this.worker !== worker || this.workerEpoch !== epoch) {
            this.finishCommitAcknowledgements(results, false);
            this.tableChannel.flush();
            return;
        }
        const acknowledgements = results.flatMap((result) => {
            const characterId = Number(result.characterId), proposalId = result.proposal?.proposalId;
            if (!Number.isSafeInteger(characterId) || characterId <= 0
                || typeof proposalId !== 'string' || !proposalId || proposalId.length > 240) return [];
            const state = LifeState.cachedState(result.characterId) || result.nextState || null;
            const numbers = result.ok ? this.ackNumbers(result, state) : null;
            if (result.ok) this.ackState[numbers ? 'without' : 'with'] += 1;
            return [{
                ok: !!result.ok,
                characterId,
                proposalId,
                reason: result.reason || (result.ok ? 'committed' : 'rejected'),
                // A refused atomic group names its cause here (e.g. party_revision_stale).
                ...(result.detail ? { detail: result.detail } : {}),
                revision: result.revision,
                raidStepId: result.proposal?.raidStepId,
                ...(result.ok && Number.isFinite(result.eventWaitMs) && result.eventWaitMs > 0
                    ? { eventWaitMs: result.eventWaitMs } : {}),
                ...(numbers || { state }),
                ...(result.ok ? this.reviewSteps(result.proposal, state) : {})
            }];
        });
        // Table changes reach the worker before the commits that made them.
        this.tableChannel.flush();
        const sent = this.postCollections('commit_ack', { results: acknowledgements });
        this.finishCommitAcknowledgements(results, sent > 0);
    }

    // An ok ack carries the commit's numbers, not the state, when main's cache
    // is the commit's own entry built from the worker's proposal: the worker
    // rebuilds it (Protocol.committedState). Otherwise main changed what it
    // committed and the state goes: a forced cleanup trip or a state main
    // resolved itself (prepareProposal), a later write over the entry (an
    // afterCommit step, the party work), a row the commit re-read (a board
    // settlement, a PvP tally, a PK drop, a party payment: SQL wrote its bag or
    // stats), or the economy leaf the row kept over the proposal's (a different
    // one): the committed stats are then a new object (ColdSimulationOwner
    // withEconomyLeaf), the proposal's own object when the leaves match.
    ackNumbers(result, cached) {
        const proposal = result.proposal, row = result.row;
        if (!proposal?.nextState || proposal.inventoryCleanupForced
            || !result.cached || cached !== result.cached
            || result.settled || result.pkDrops?.length || result.partyPayment
            || !row || typeof row.statsJson === 'string'
            || result.cached.stats !== proposal.nextState.stats) return null;
        // The ack's revision is already the commit's (result.revision, the cache's too).
        return { updatedAt: cached.updatedAt, inventoryRevision: cached.bagRevision,
            skillsRevision: cached.skillsRevision, hennaRevision: cached.hennaRevision };
    }

    // The steps of the review command the worker sends on this ok ack, decided
    // here where the facts are: the plan unless main started the build's cleanup trip over
    // it (inventoryCleanupForced), the buff offer, training when the step's projection stands
    // past the level or class main trained (durable.classId: training is that fact's consumer and
    // the class record's one writer) or brought a book into the bag, and the committed state needs it.
    // None: no review.
    reviewSteps(proposal, state) {
        const review = [];
        if (proposal?.economyPlan && !proposal.inventoryCleanupForced) review.push('plan');
        if (proposal?.buffOffer) review.push('buff');
        if ((proposal?.durable?.classId !== undefined || proposal?.bagChanged) && LifeState.trainingNeeded(state)) review.push('training');
        return review.length ? { review } : {};
    }

    handleCommandRequest(message, worker = this.worker, epoch = this.workerEpoch) {
        if ((message.payload.requests || []).some(request => request.kind === 'meeting')) {
            this.handleMeetingRequest(message, worker, epoch); return;
        }
        const sourceCurrent = () => this.worker === worker && this.workerEpoch === epoch;
        const requests = (message.payload.requests || []).flatMap((request) => {
            const parsed = Protocol.commandIdentity(request);
            const identity = parsed && { characterId: parsed.characterId, commandId: parsed.commandId,
                commandCheckpoint: parsed.checkpoint };
            // A request the worker built wrong (a protocol bug) gets no ack: counted, the first logged.
            const dropped = !identity ? 'identity' : request.kind !== 'lifecycle' && request.kind !== 'review' ? 'kind'
                : request.kind === 'lifecycle' && !Protocol.sameCommandCheckpoint(identity.commandCheckpoint, request.state) ? 'checkpoint' : null;
            if (dropped) {
                FailureLog.note(`cold.request_dropped:${dropped}`, Error(`command request dropped (${dropped}): ${request?.kind} ${request?.characterId}`));
                return [];
            }
            return [{ request, identity }];
        });
        this.commandTail = this.commandTail.then(async () => {
            if (!sourceCurrent()) return;
            const results = [];
            for (const { request, identity } of requests) {
                if (!sourceCurrent()) return;
                DiagnosticConfig.developerDiagnostics && (this.counters.commands += 1);
                try {
                    let state = LifeState.cachedState(request.characterId);
                    const id = identity.characterId;
                    Metrics.recordColdOwnerLegacyDeferred(`command_${String(state?.activity || 'unknown')}`);
                    if (this.isFenced(id) || state?.phase !== 'cold') {
                        results.push({ ...identity, ok: false, reason: 'hot_handoff_fenced',
                            ...(state ? { state } : {}) });
                        continue;
                    }
                    if (!Protocol.sameCommandCheckpoint(identity.commandCheckpoint, state)) {
                        this.refusals.staleCommand += 1;
                        state = await this.reloadStaleCommand(id);
                        results.push({ ...identity, ok: false, reason: 'stale_command', retryAfterMs: 1000,
                            state });
                        continue;
                    }
                    let result;
                    const operation = request.kind === 'review' ? this.executeReviewCommand(request, identity, sourceCurrent)
                        : this.executeLifecycleCommand(request, identity, sourceCurrent);
                    this.commandInflight.set(id, operation);
                    try { result = await operation; } finally {
                        if (this.commandInflight.get(id) === operation) this.commandInflight.delete(id);
                    }
                    if (!sourceCurrent()) return;
                    if (result?.reason === 'stale_command') this.refusals.staleCommand += 1;
                    const nextState = LifeState.cachedState(request.characterId) || result?.state;
                    results.push({
                        ...identity,
                        ok: result?.ok !== false,
                        reason: result?.reason || (result?.ok === false ? 'command_rejected' : 'command_applied'),
                        ...(result?.ok === false ? { retryAfterMs: Math.max(1000,
                            Number(result.retryAfterMs) || 5000) }
                            // An applied command that waits on its bot's trade preparation: the
                            // worker holds the bot until the preparation's end (preparationEnded).
                            : result?.waiting ? { waiting: true } : {}),
                        ...(nextState ? { state: nextState } : {})
                    });
                } catch (error) {
                    if (!sourceCurrent()) return;
                    DiagnosticConfig.developerDiagnostics && (this.counters.commandErrors += 1);
                    const state = LifeState.cachedState(request.characterId);
                    const shared = sharedCommandFailure(error);
                    if (shared && !this.refusals.commandDbErrors++) {
                        utils.infoWarn('ColdWorker', 'command failed on the database (counted from now on as commandDbErrors): %s',
                            error?.stack || error);
                    }
                    // A command's own throw (a bug): the worker's fault tracker holds the bot
                    // off (backoff, then quarantine) and sends the first stack back
                    // to be logged here. A shared failure is a plain retry. The writer's
                    // named refusal (Database.refused: the act's facts moved since the
                    // decision) that no owner caught refuses the decision: goal_failed
                    // drops the held step and the bot decides again (counted by
                    // DecisionEvents as command:<reason>), never the same command again.
                    const refused = !shared && Database.refused(error), why = `command:${error?.message}`;
                    const raise = refused && state ? DecisionEvents.rejectOnRow(state, state, why) : null;
                    if (refused && !raise) DecisionEvents.refused(why);
                    const raised = raise && await raise.catch(raiseError => {
                        FailureLog.note('cold.command_refusal_raise', raiseError); return null; });
                    results.push({ ...identity, ok: false, reason: error?.message || 'command_error',
                        ...(shared ? { retryAfterMs: 5000 } : refused ? {}
                            : { fault: { stack: String(error?.stack || '').split('\n').slice(0, 10).join('\n').slice(0, 2000) } }),
                        ...(raised || state ? { state: raised || state } : {}) });
                }
                await yieldToLoop();
            }
            if (!sourceCurrent()) return;
            // Each request answered once, in order.
            requests.forEach(({ request }, index) => request.kind === 'review' && this.countReview(request, results[index]));
            // A preparation that ended since its command answered woke nobody (the bot was
            // still in its command): its answer no longer waits. Read just before the post,
            // so an end after it reaches the worker after the answer.
            const Meetings = invoke('GameServer/AfkTrade/TradeMeetingService');
            for (const result of results) if (result.waiting && !Meetings.hasPreparation(result.characterId)) delete result.waiting;
            // A refused review (a race: stale_command, a fence, a stop; a database retry) ran
            // no plan and proves nothing about its stop: its ack makes the worker forget the
            // plan as sent (ColdSimulationKernel.forgetSentPlan), the held step stays and its
            // next step sends the plan again. What a plan that ran proved, executePlan raises.
            this.postCollections('command_ack', { results }, message.msgId);
        }).catch((error) => { if (sourceCurrent()) this.recordError(error); });
    }

    // A stale_command answers with the row read back, not the cached copy that
    // refused it: a main write that moved the row past the cache would refuse
    // the next command again. The cached copy when the row is not a far one
    // owned by main (a handoff or lease is published by its owner).
    async reloadStaleCommand(characterId) {
        return await LifeState.reloadRow(characterId).catch(() => null) || LifeState.cachedState(characterId);
    }

    countReview(request, result) {
        this.reviews.sent += 1;
        if (request.economyPlan) this.reviews.plan += 1;
        if (request.buffOffer) this.reviews.buff += 1;
        if (request.training) this.reviews.training += 1;
        if (result?.ok) this.reviews.ok += 1;
        else this.reviews.refused[result?.reason] = (this.reviews.refused[result?.reason] || 0) + 1;
    }

    // A worker command's admission on main: { refused } or { state, owned }.
    // A previous native writer can hold the character beyond the worker
    // lifetime. Own this entire promise and admit the computation only
    // after the existing writer has settled against the current cache.
    async admitWorkerCommand(identity, sourceCurrent) {
        await LifeState.settleWrites([identity.characterId]).catch((error) => {
            throw Object.assign(error instanceof Error ? error : Error(String(error)), { [SHARED_FAILURE]: true });
        });
        if (!sourceCurrent()) return { refused: { ok: false, reason: 'stale_worker_source' } };
        const state = LifeState.cachedState(identity.characterId);
        const refusal = reason => ({ refused: { ok: false, reason, retryAfterMs: 1000, ...(state ? { state } : {}) } });
        const staleCommand = async () => ({ refused: { ...refusal('stale_command').refused,
            state: await this.reloadStaleCommand(identity.characterId) } });
        if (this.stopping) return refusal('coordinator_stopping');
        if (!state) return refusal('missing_state');
        if (this.isFenced(identity.characterId) || state.phase !== 'cold') return refusal('hot_handoff_fenced');
        if (!Protocol.sameCommandCheckpoint(identity.commandCheckpoint, state)) return staleCommand();
        const owned = this.commandInflight.get(identity.characterId);
        if (!(owned instanceof Promise)) return staleCommand();
        return { state, owned };
    }

    async executeLifecycleCommand(request, identity, sourceCurrent) {
        const { refused, state, owned } = await this.admitWorkerCommand(identity, sourceCurrent);
        if (refused) return refused;
        const checkpoint = Object.freeze({ ...Protocol.commandCheckpoint(identity.commandCheckpoint) });
        const workerAdmission = Object.freeze({
            characterId: identity.characterId, commandId: identity.commandId, commandCheckpoint: checkpoint,
            check: () => {
                if (!sourceCurrent()) return { reason: 'stale_worker_source' };
                if (this.stopping) return { reason: 'coordinator_stopping' };
                if (this.commandInflight.get(identity.characterId) !== owned) return { reason: 'stale_command' };
                const latest = LifeState.cachedState(identity.characterId);
                if (!latest) return { reason: 'missing_state' };
                if (this.isFenced(identity.characterId) || latest.phase !== 'cold') {
                    return { reason: 'hot_handoff_fenced' };
                }
                return Protocol.sameCommandCheckpoint(checkpoint, latest) ? null : { reason: 'stale_command' };
            }
        });
        const result = await this.population?.executeWorkerLifecycleCommand?.(state, request, { workerAdmission });
        // The step's memory events (only a displaced bot's grievance) land with its command's
        // writes, counted as applied: a refused command writes none (its retry plans them again),
        // a retried step's are duplicates of its key.
        const memoryEvents = result?.ok ? request.precomputedPlan?.memoryEvents : null;
        if (memoryEvents?.length) await ColdSimulationOwner.commitMemory(identity.characterId, memoryEvents)
            .then(snapshots => snapshots.forEach(snapshot => snapshot.appliedEvents
                .forEach(() => Situations.note('spot:contest:grievance'))))
            .catch(error => FailureLog.note('cold.command_memory', error));
        if (result?.ok && sourceCurrent() && !this.stopping) {
            const current = LifeState.cachedState(identity.characterId);
            if (current) result.state = await this.step('training', identity.characterId, () => this.reviewCommittedEconomy(current, () => {
                if (!sourceCurrent() || this.stopping) throw Error('cold_postcommit_source_retired');
            })) || current;
        }
        return result;
    }

    // The far bot's own actions after its commit, in this order: the worker's
    // economy plan (its standing bids corrected after it), the buff it bought,
    // its class training. Admitted once on the commit's
    // checkpoint; each step then validates the row inside its own writer (the
    // plan's writes move the revision), so the guard is only the source.
    async executeReviewCommand(request, identity, sourceCurrent) {
        const id = identity.characterId;
        const admitted = await this.admitWorkerCommand(identity, sourceCurrent);
        if (admitted.refused) return admitted.refused;
        let state = admitted.state;
        const beforeWrite = () => {
            if (!sourceCurrent() || this.stopping || this.commandInflight.get(id) !== admitted.owned)
                throw Error('cold_postcommit_source_retired');
        };
        const trained = { done: false };
        if (request.economyPlan) {
            const decision = this.economyDecisions.decided(state);
            // Native moves publish a new timestamp. Hold the worker's one
            // decision across this plan exactly as the town command does.
            this.economyDecisions.hold(id, decision);
            const preparedState = state;
            try {
                const applied = await this.step('economyPlan', id, () => AfkMarket
                    .executePlan(state, request.economyPlan,
                        { beforeWrite, preparedState, step: work => this.step('economyPlan', id, work) }));
                state = LifeState.cachedState(id) || applied?.state || state;
            } finally {
                this.economyDecisions.release(id, LifeState.cachedState(id) !== preparedState);
            }
            // A deal of the plan staged a meeting preparation the bot pays in: no write of the
            // bot's follows (its write voids its consent, read at its revision): its bids and
            // training wait for the next command's review, a buff offer is dropped as a stale one is.
            if (invoke('GameServer/AfkTrade/TradeMeetingService').paysInPreparation(id)) return { ok: true, state: LifeState.cachedState(id) || state };
            // The plan may have just started a trip or changed the money packet.
            await this.step('boardLimits', id, async () => {
                const checked = await AfkMarket
                    .reviewPurchaseLimits(state, { beforeWrite });
                state = checked.state || state;
            });
            state = await this.step('training', id, () => this.reviewCommittedEconomy(state, beforeWrite, trained)) || state;
        }
        if (request.buffOffer) await this.step('buff', id, () => ColdBuffService
            .applyOffer(request.buffOffer, { beforeWrite }));
        // Hunts and party rewards can raise a level without any market work.
        // Train after the prepared actions so their checked revision holds.
        if (request.training && !trained.done) state = await this.step('training', id, () => LifeState.reviewTrainingAfterCommit(
            LifeState.cachedState(id) || state, { beforeWrite })) || state;
        return { ok: true, state: LifeState.cachedState(id) || state };
    }

    async fenceBot(characterId, timeoutMs = 500) {
        const id = Number(characterId);
        // Return the last accepted cold advice with the ownership handoff.
        // A commit already in flight may publish a newer card while fencing;
        // take it only after those writes settle, against the resulting row.
        // Advice carries no permission to execute a native transaction.
        const takeDecision = () => {
            const state = LifeState.cachedState(id);
            return state?.phase === 'cold' ? this.economyDecisions.decided(state) : null;
        };
        EconomyContext.forget(id);
        if (!this.worker || !this.ready) {
            const economyDecision = takeDecision();
            this.economyDecisions.forget(id);
            return { ok: true, reason: 'worker_not_ready', economyDecision, fenceToken: null };
        }
        const worker = this.worker, epoch = this.workerEpoch;
        const fenceToken = this.acquireFence(id);
        DiagnosticConfig.developerDiagnostics && (this.counters.fences += 1);
        let msgId = null;
        let timer = null;
        try {
            const commitAcks = new Set();
            const captureCommitAcks = () => {
                for (const [ownerId, held] of this.commitAcknowledgements) {
                    if (ownerId === id || held.memberIds?.includes(id)) commitAcks.add(held.promise);
                }
            };
            // The member may already be acked while its leader's deferred work
            // still precedes handoff. Keep those exact promises across both waits.
            captureCommitAcks();
            msgId = this.post('fence', { characterId: id, deadlineAt: RealClock.now() + timeoutMs });
            if (!msgId) {
                const stillFenced = this.dropFence(id, fenceToken);
                if (!stillFenced) this.flushDeferredColdResync(id);
                return { ok: false, reason: 'fence_send_failed', fenceToken: null };
            }
            const response = new Promise((resolve, reject) => {
                timer = RealClock.setTimeout(() => reject(new Error('cold_worker_fence_timeout')), Math.max(50, Number(timeoutMs) || 500));
                this.waiters.set(msgId, { resolve, reject });
            });
            const fenced = await response;
            if (fenced.proposal) {
                this.handleProposalBatch({ payload: { proposals: [{ ...fenced.proposal, priority: 'P0' }] } }, worker, epoch);
            }
            // A proposal can arrive before the fence reply, including in it.
            captureCommitAcks();
            const command = this.commandInflight.get(id);
            if (command) await within(command.catch(() => null), timeoutMs);
            await this.queue.flushCharacter(id);
            await Promise.all(commitAcks);
            return { ok: true, reason: 'fenced', ...fenced, economyDecision: takeDecision(), fenceToken };
        } catch (error) {
            const stillFenced = this.dropFence(id, fenceToken);
            DiagnosticConfig.developerDiagnostics && error.message === 'cold_worker_fence_timeout' && (this.counters.fenceTimeouts += 1);
            if (msgId) this.waiters.delete(msgId);
            const cached = LifeState.cachedState(id);
            if (cached?.phase === 'cold') {
                if (stillFenced) this.recordDeferredColdResync(id, cached, { reason: 'fence_failed', critical: true });
                else {
                    this.deferredColdResync.delete(id);
                    this.markDirty(cached, { reason: 'fence_failed', critical: true });
                }
            } else if (!stillFenced) {
                this.flushDeferredColdResync(id);
            }
            return { ok: false, reason: error.message, fenceToken: null };
        } finally {
            RealClock.clearTimeout(timer);
            this.economyDecisions.forget(id);
        }
    }

    watchdog() {
        if (!this.worker || this.stopping) return;
        this.syncWorkerPressure();
        const now = RealClock.now();
        // While the main thread itself stood still (the Mac slept, a long pause)
        // it could receive no heartbeat, so that time is no evidence against the worker.
        const stalled = this.lastWatchdogAt ? now - this.lastWatchdogAt - 1000 : 0;
        this.lastWatchdogAt = now;
        if (stalled > 1000) this.lastHeartbeatAt = Math.min(now, this.lastHeartbeatAt + stalled);
        const age = now - this.lastHeartbeatAt;
        if (!this.ready) {
            // Boot (module load, datapack load, catalog transfer, init) sends no heartbeat and
            // slows with the Mac's load ('running after N ms boot'); a restart would only boot again.
            const bootLimit = Math.max(10000, Number(Config.coldWorkerBootMs) || 60000);
            if (age > bootLimit) this.terminateWorker('watchdog_boot', age, bootLimit);
            return;
        }
        if (age <= Math.max(5000, Number(Config.coldWorkerUnhealthyMs) || 5000)) {
            this.setPauseReason('heartbeat_stale', false);
            return;
        }
        this.setPauseReason('heartbeat_stale', true, { age });
        const deadLimit = Math.max(10000, Number(Config.coldWorkerDeadMs) || 10000);
        if (age > deadLimit) this.terminateWorker('watchdog_dead', age, deadLimit);
    }

    // Every kill main decides is logged before it happens and named again by the exit line;
    // an exit with no cause set is the worker's own (crash, OOM, resourceLimits).
    terminateWorker(cause, ageMs = null, limitMs = null) {
        if (!this.worker || this.terminateCause) return;
        this.terminateCause = cause;
        utils.infoWarn('ColdWorker', 'terminating the worker: %s, heartbeat age %s ms (limit %s ms), last message %s, restarts so far %d',
            cause, ageMs === null ? '-' : ageMs, limitMs === null ? '-' : limitMs, this.lastWorkerMessage || 'none', this.restartCount);
        this.worker.terminate().catch(() => null);
    }

    raidForecastPressure(now = RealClock.now()) {
        const sample = this.lastWorkerSnapshot;
        const heartbeatAgeMs = Math.max(0, now - this.lastHeartbeatAt);
        return { ready: !!this.worker && this.ready && this.snapshotsLoaded && !this.stopping
                && !this.pauseReasons.size && heartbeatAgeMs <= 3000
                && Number.isFinite(sample.eventLoopUtilization) && Number.isFinite(sample.eventLoopLagMaxMs),
            heartbeatAgeMs, utilization: Number(sample.eventLoopUtilization) || 0,
            lagMs: Number(sample.eventLoopLagMaxMs) || 0, pendingGoals: this.partyGoalRequests };
    }

    desiredWorkerPressure() {
        const scheduler = Metrics.schedulerState || {};
        const lagMs = Math.max(
            Number(Metrics.currentEventLoopLag?.() || 0),
            Number(scheduler.lagMs || 0)
        );
        const player = Number(scheduler.realPlayers || 0) > 0 || scheduler.mode === 'player';
        const idleLimit = Math.max(1, Math.min(128, Number(Config.coldWorkerMaxInFlight) || 32));
        const playerLimit = Math.max(1, Math.min(idleLimit, Number(Config.coldWorkerPlayerMaxInFlight) || 16));
        const lagLimit = Math.max(1, Math.min(playerLimit, Number(Config.coldWorkerLagMaxInFlight) || 2));
        const throttleMs = Math.max(0, Number(Config.schedulerLagThrottleMs) || 0);
        const abortMs = Math.max(0, Number(Config.schedulerLagAbortMs) || 0);
        let maxInFlight = player ? playerLimit : idleLimit;
        if (player && scheduler.playerSiege) maxInFlight = Math.max(1, Math.floor(playerLimit / 2));
        // The worker limit follows sustained lag only. The raw max above (the latest 1 s reading, or the same reading
        // held 5 s in schedulerState) dropped the limit 32 -> 2 on one GC or burst task: 14% of summaries at 2 on
        // 2026-10-14. Early-flush admission and the governor still read the raw lagMs returned below.
        const limitLagMs = Number(Metrics.sustainedEventLoopLag?.() || 0);

        if (abortMs > 0 && limitLagMs >= abortMs) {
            maxInFlight = Math.min(maxInFlight, lagLimit);
        } else if (throttleMs > 0 && limitLagMs > throttleMs) {
            maxInFlight = Math.min(maxInFlight, Math.max(lagLimit, Math.floor(maxInFlight / 2)));
        }

        return { maxInFlight, lagMs, player };
    }

    syncWorkerPressure() {
        if (!this.worker || !this.ready) return null;
        const pressure = this.desiredWorkerPressure();
        if (this.workerMaxInFlight === pressure.maxInFlight && this.workerPlayer === pressure.player) return pressure;
        this.workerMaxInFlight = pressure.maxInFlight;
        this.workerPlayer = pressure.player;
        this.post('throttle', {
            maxInFlight: pressure.maxInFlight,
            lagMs: pressure.lagMs,
            player: pressure.player
        });
        return pressure;
    }

    setPauseReason(reason, active, detail = {}) {
        const key = String(reason || 'unknown');
        const wasPaused = this.pauseReasons.size > 0;
        if (active) this.pauseReasons.add(key);
        else this.pauseReasons.delete(key);
        const paused = this.pauseReasons.size > 0;
        if (!wasPaused && paused) this.post('pause', { reasons: [...this.pauseReasons], ...detail });
        else if (wasPaused && !paused) this.post('resume', { reason: key });
        return paused;
    }

    onWorkerError(error) {
        DiagnosticConfig.developerDiagnostics && (this.counters.workerErrors += 1);
        this.recordError(error);
    }

    onWorkerExit(code, worker = this.worker, epoch = this.workerEpoch) {
        if (this.worker !== worker || this.workerEpoch !== epoch) return;
        for (const held of this.commitAcknowledgements.values()) held.resolve(false);
        this.commitAcknowledgements.clear();
        for (const [id, held] of this.commandInflight) {
            const preparation = held.meetingToken ? held : held.meetingPending;
            if (preparation) this.finishMeetingPreparation(id, preparation, null, Error('trade_meeting_worker_exited'));
        }
        this.cancelSafety();
        Metrics.clearColdSafetyEpoch(epoch);
        this.economyDecisions.clear();
        for (const timer of this.hotLineStaleTimers.values()) RealClock.clearTimeout(timer);
        this.hotLineStaleTimers.clear();
        this.hotLineStaleRetries.clear();
        DiagnosticConfig.developerDiagnostics && (this.counters.workerExits += 1);
        this.tableChannel.detach(this);
        this.worker = null;
        this.workerMaxInFlight = null;
        this.workerPlayer = null;
        this.ready = false;
        this.snapshotsLoaded = false;
        this.waiters.forEach((waiter) => waiter.reject(new Error('cold_worker_exited')));
        this.waiters.clear();
        this.pauseReasons.delete('heartbeat_stale');
        if (this.stopping) return;
        // Healthy means up 30 s after loading its world (the shared restart rule).
        const restart = RestartBackoff.next(this.restartCount, this.loadedAt, RealClock.now());
        this.loadedAt = 0;
        const restartDelay = restart.delayMs;
        this.restartCount = restart.crashes;
        DiagnosticConfig.developerDiagnostics && (this.counters.workerRestarts += 1);
        Trace.record({ kind: 'restart', worker: 'cold', reason: this.terminateCause || `exit_${Number(code || 0)}` });
        utils.infoWarn('ColdWorker', 'worker exited code=%d cause=%s last message %s; restarting in %dms',
            Number(code || 0), this.terminateCause || 'worker_own_exit', this.lastWorkerMessage || 'none', restartDelay);
        this.restartTimer = RealClock.setTimeout(() => this.startWorker(), restartDelay);
        this.restartTimer.unref?.();
    }

    recordError(error) {
        Metrics.recordColdOwnerError(error);
        utils.infoWarn('ColdWorker', '%s', error?.message || String(error));
    }

    stop() {
        if (this.stopPromise) return this.stopPromise;
        const pending = this.stopCurrent(this.worker, this.workerEpoch).finally(() => {
            if (this.stopPromise === pending) this.stopPromise = null;
        });
        this.stopPromise = pending;
        return pending;
    }

    async stopCurrent(worker, epoch) {
        // Fence posted continuations before cancellation, early returns or any
        // drain await. A stopped same-epoch recipient cannot be rearmed.
        this.tableChannel.stopActorRecipient?.(this, epoch);
        this.cancelSafety();
        for (const held of this.commitAcknowledgements.values()) held.resolve(false);
        this.commitAcknowledgements.clear();
        this.economyDecisions.clear();
        for (const timer of this.hotLineStaleTimers.values()) RealClock.clearTimeout(timer);
        this.hotLineStaleTimers.clear();
        this.hotLineStaleRetries.clear();
        if (!this.started) {
            this.clearFences();
            return { stopped: true };
        }
        this.stopping = true;
        if (this.pvpEncounterTimer) clearInterval(this.pvpEncounterTimer);
        await invoke('GameServer/Bot/Population/PvpEncounterRuntime').stop();
        await this.competitionActions.stop();
        if (this.watchdogTimer) RealClock.clearInterval(this.watchdogTimer);
        if (this.reconcileTimer) clearInterval(this.reconcileTimer);
        if (this.snapshotContinuationTimer) clearTimeout(this.snapshotContinuationTimer);
        if (this.historyCleanupTimer) clearInterval(this.historyCleanupTimer);
        if (this.restartTimer) RealClock.clearTimeout(this.restartTimer);
        this.watchdogTimer = null;
        this.reconcileTimer = null;
        this.snapshotContinuationTimer = null;
        this.historyCleanupTimer = null;
        this.restartTimer = null;
        this.pauseReasons.clear();
        await within(this.snapshotInFlight || Promise.resolve(), 10000).catch(() => null);
        await within(this.criticalSnapshotInFlight || Promise.resolve(), 10000).catch(() => null);
        let drained = null;
        if (worker && this.worker === worker && this.workerEpoch === epoch) {
            const msgId = this.post('shutdown', { deadlineAt: RealClock.now() + 10000 });
            if (msgId) {
                drained = await within(new Promise((resolve, reject) => this.waiters.set(msgId, { resolve, reject })),
                    10000, null).catch(() => null);
            }
        }
        const queue = await this.queue.drain(10000);
        await within(Promise.allSettled([...this.heldAcks.values()].map((held) => held.ack)), 10000);
        await within(this.commandTail.catch(() => null), 10000);
        await within(this.historyCleanupInFlight || Promise.resolve(), 10000).catch(() => null);
        this.historyCleanupInFlight = null;
        if (worker) await worker.terminate().catch(() => null);
        Metrics.clearColdSafetyEpoch(epoch);
        if (this.worker === worker) this.worker = null;
        this.clearFences();
        if (this.workerEpoch !== epoch) return { stopped: true, drained, queue };
        this.started = false;
        return { stopped: true, drained, queue };
    }

    // Why a due bot has not stepped, from what this thread owns: its lifecycle
    // command still runs, a hot handoff fences it, or the worker has not
    // claimed it; the heartbeat says whether the worker's slots are full.
    // How long this leader's commit_ack has waited for its party work (0: not held).
    heldAckAgeMs(characterId) {
        const held = this.heldAcks.get(Number(characterId));
        return held ? Math.max(1, RealClock.now() - held.startedAt) : 0;
    }

    // The worker answers with its copy of the bot, in the log (Kernel.traceBot).
    traceBot(characterId, main) {
        if (this.worker && this.ready) this.post('overdue_trace', { characterId, main });
    }

    overdueReason(characterId) {
        const heldMs = this.heldAckAgeMs(characterId);
        if (heldMs) return `held_ack:${Math.round(heldMs / 1000)}s`;
        if (!this.worker || !this.ready) return 'worker_not_ready';
        if (this.commandInflight.has(characterId)) return 'command_inflight';
        if (this.isFenced(characterId)) return 'hot_handoff_fenced';
        const beat = this.lastWorkerSnapshot || {};
        const occupied = Number(beat.inFlight || 0) + Number(beat.commanding || 0);
        const max = Number(this.workerMaxInFlight || 0);
        // The worker's oldest step and command: named when they hold this bot.
        const held = [['step', beat.heldStep], ['command', beat.heldCommand]].find(([, entry]) => entry?.id === characterId);
        const holder = held ? ` ${held[0]}:${held[1].what}:${Math.round(held[1].ageMs / 1000)}s` : '';
        return `${max > 0 && occupied >= max ? 'worker_full' : 'unclaimed'}:${occupied}/${max || '-'}${holder}`;
    }

    // One failures record (perf report, status line, scripted players): the worker's bot faults
    // from its heartbeat plus main's protocol faults and database command errors; swallowed: the
    // failures main and the worker survived, by site (FailureLog; the worker's since it started).
    failureSnapshot() {
        const worker = this.lastWorkerSnapshot?.failures || {};
        const faultsByStage = { ...(worker.faultsByStage || {}) };
        for (const [stage, count] of Object.entries(this.failures.faultsByStage)) faultsByStage[stage] = (faultsByStage[stage] || 0) + count;
        return { workerFaults: Number(worker.workerFaults || 0) + this.failures.protocolFaults, faultsByStage,
            lastFault: this.failures.lastFault, faultBackoff: Number(worker.faultBackoff || 0),
            faultQuarantined: Number(worker.faultQuarantined || 0), commandDbErrors: this.refusals.commandDbErrors,
            swallowed: FailureLog.merge(FailureLog.snapshot(), worker.swallowed) };
    }

    snapshot() {
        return {
            ...(Config.developerDiagnostics ? this.counters : { diagnosticsEnabled: false }),
            started: this.started,
            ready: this.ready,
            snapshotsLoaded: this.snapshotsLoaded,
            epoch: this.workerEpoch,
            heartbeatAgeMs: this.worker ? Math.max(0, RealClock.now() - this.lastHeartbeatAt) : null,
            worker: { ...this.lastWorkerSnapshot },
            refusals: { commitRefused: { ...this.refusals.commitRefused },
                staleCommand: this.refusals.staleCommand, commandDbErrors: this.refusals.commandDbErrors,
                planBidRefused: AfkMarket.planBidRefused(), townTripRefused: AfkMarket.townTripRefused() },
            failures: this.failureSnapshot(),
            reviews: { ...this.reviews, refused: { ...this.reviews.refused } },
            heldAcks: this.heldAcks.size,
            stepLate: this.stepLateWindow,
            ackState: { ...this.ackState },
            nearDecisions: { ...this.nearDecisions },
            competitionActions: Config.developerDiagnostics ? this.competitionActions.snapshot() : null,
            economyDecisions: Config.developerDiagnostics ? { hits: this.economyDecisions.hits, misses: this.economyDecisions.misses, held: this.economyDecisions.byId.size } : null,
            queue: this.queue.snapshot(),
            snapshots: {
                ...this.snapshotQueue.snapshot(),
                inFlight: !!this.snapshotInFlight,
                inFlightInitial: this.snapshotInFlightInitial,
                refreshPending: this.snapshotRefreshPending,
                criticalInFlight: !!this.criticalSnapshotInFlight,
                ...(Config.developerDiagnostics ? {
                last: { ...this.snapshotLast },
                fullRuns: this.counters.snapshotFullRuns,
                dirtyRuns: this.counters.snapshotDirtyRuns,
                criticalRuns: this.counters.snapshotCriticalRuns,
                yields: this.counters.snapshotYields,
                deferrals: this.counters.snapshotDeferrals
                } : {})
            }
        };
    }
}

module.exports = new ColdSimulationCoordinator();
module.exports.ColdSimulationCoordinator = ColdSimulationCoordinator;
module.exports.npcPlanningCatalogRows = npcPlanningCatalogRows;
module.exports.npcPlanningLookup = npcPlanningLookup;
