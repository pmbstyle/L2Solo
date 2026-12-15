const Config = invoke('GameServer/Bot/Population/PopulationConfig');
const Metrics = invoke('GameServer/Bot/Population/PopulationMetrics');
const DecisionEvents = invoke('GameServer/Bot/AI/DecisionEvents');
const Situations = invoke('GameServer/Bot/Situations');
const MarketTelemetry = invoke('GameServer/Bot/Economy/MarketTelemetry');
const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const PartyState = invoke('GameServer/Bot/Population/BackgroundPartyState');
const MarketSnapshot = invoke('GameServer/Bot/Economy/MarketSnapshot');
const ClanSimulationService = invoke('GameServer/Clan/ClanSimulationService');
const ClanActionService = invoke('GameServer/Clan/ClanActionService');
const ClanEconomyService = invoke('GameServer/Clan/ClanEconomyService');
const ClanWarehouseService = invoke('GameServer/Clan/ClanWarehouseService');
const ClanGoalService = invoke('GameServer/Clan/ClanGoalService');
const ClanPartyService = invoke('GameServer/Clan/ClanPartyService');
const ClanMarketService = invoke('GameServer/Clan/ClanMarketService');
const ClanTitleService = invoke('GameServer/Clan/ClanTitleService');
const BackgroundWorkGovernor = invoke('GameServer/Bot/Population/BackgroundWorkGovernor');
const BackgroundJobRegistry = invoke('GameServer/Bot/Population/BackgroundJobRegistry');
const ColdCombatProfile = invoke('GameServer/Bot/Population/ColdCombatProfile');
const NpcDecay = invoke('GameServer/World/Generics/NpcDecay');
const Npc = invoke('GameServer/Npc/Npc');
const NpcWander = invoke('GameServer/Npc/NpcWander');
const AttackRange = invoke('GameServer/Actor/AttackRange');
const SpoilSweep = invoke('GameServer/Npc/SpoilSweep');
const Attack = invoke('GameServer/Actor/Attack');
const PvpEncounterRuntime = invoke('GameServer/Bot/Population/PvpEncounterRuntime');
const { heapRecord, heapsLine } = require('./WorkerHeapTelemetry');
const { performance } = require('node:perf_hooks');
let mainEluMark = performance.eventLoopUtilization();
const ClanPlanningCoordinator = invoke('GameServer/Clan/ClanPlanningCoordinator');
const HistoryDatabase = invoke('HistoryDatabase');
const CheckpointCoordinator = invoke('DatabaseCheckpointCoordinator');
const MarketTradeOverviewReader = invoke('MarketTradeOverviewReader');
const PathfindingWorkerPool = invoke('GameServer/Geodata/PathfindingWorkerPool');
const PacketFrame = invoke('Packet/Frame');
const SpotProfiles = invoke('GameServer/Bot/Population/SpotProfiles');
const LevelingRoutes = invoke('GameServer/Bot/AI/LevelingRoutes');
const GeodataEngine = invoke('GameServer/Geodata/GeodataEngine');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'popStPsrFormatNearText', 'popStPsrFormatWorkerBusyText',
    'popStPsrFormatSituationsText', 'popStPsrFormatDecisionText',
    'popStPsrFormatGoalText', 'popStPsrBuildSummary'
])();
let lastMoneyPacketMissing = 0;

const N = (v, d = 0) => Number(v || d);
const top = rows => Object.entries(rows || {}).sort((a, b) => b[1] - a[1]).map(([why, count]) => `${why}:${count}`).join(',');
const packKv = obj => Object.entries(obj || {}).map(([key, val]) => ({ key: String(key), val: Number(val) }));
const packDoors = obj => Object.entries(obj || {}).map(([caller, row]) => ({ caller: String(caller), row: Array.isArray(row) ? row.map(Number) : [] }));
const packStages = (stages, names) => names.map(name => ({ key: name, val: N(stages?.[name]?.p95Ms) }));
const packNear = c => ({
    nearFacts: packKv(c?.snapshots?.nearFacts), accepted: N(c?.nearDecisions?.accepted),
    refused: N(c?.nearDecisions?.refused), dropped: N(c?.nearDecisions?.dropped),
    linesStale: N(c?.nearDecisions?.linesStale), nearOverflow: N(DecisionEvents.nearOverflow())
});
const packWorkerBusy = b => ({
    activeMs: Number(b?.activeMs), idleMs: Number(b?.idleMs), maxElu: Number(b?.maxElu), lagMs: Number(b?.lagMs),
    hasDue: Boolean(b?.due), dueP50Ms: N(b?.due?.p50Ms), dueP99Ms: N(b?.due?.p99Ms),
    dueMaxMs: N(b?.due?.maxMs), dueMaxBotId: N(b?.due?.maxBot?.characterId)
});
const packSituationsSide = s => ({
    raised: packKv(s?.raised), woke: packKv(s?.woke), decided: packDoors(s?.decided), unwoken: packKv(s?.unwoken),
    overflow: N(s?.overflow), searchPresent: Boolean(s?.search), searchCount: N(s?.search?.count), searchMs: N(s?.search?.ms)
});
const packDecision = (w = {}) => ({
    hasLinks: Boolean(w?.links),
    links: Object.entries(w?.links || {}).map(([link, r]) => ({
        link: String(link), rebuilt: Number(r.rebuilt), kept: Number(r.kept),
        maskOnly: r.maskOnly === undefined ? undefined : Number(r.maskOnly),
        keyOnly: r.keyOnly === undefined ? undefined : Number(r.keyOnly), unjudged: Number(r.unjudged)
    })),
    nodeCapBuilds: w?.nodeCapBuilds === undefined ? undefined : Number(w.nodeCapBuilds),
    asksPastDepth: N(w?.asksPastDepth), sourceShotFlips: N(w?.sourceShotFlips), quietGearBuilds: N(w?.quietGearBuilds),
    hasDoors: Boolean(w?.buildDoors), buildDoors: packDoors(w?.buildDoors),
    rejections: w?.buildDoors ? packKv(DecisionEvents.rejections()) : [],
    hasWorkerSituations: Boolean(w?.situations), workerSituations: packSituationsSide(w?.situations),
    mainSituations: packSituationsSide(w?.situations ? Situations.counts() : null),
    soloWindow: w?.soloWindow ? { huntMs: Number(w.soloWindow.huntMs), steps: Number(w.soloWindow.steps),
        rounds: Number(w.soloWindow.rounds), ended: packKv(w.soloWindow.ended) } : undefined
});
const packPathPool = (p = {}) => ({ started: Boolean(p.started), workers: N(p.workers), size: N(p.size), crashes: N(p.crashes), respawns: N(p.respawns) });
const packPacketRefused = () => { const r = PacketFrame.refusals(); return { inbound: Number(r.inbound), outbound: Number(r.outbound), unterminated: Number(r.unterminated) }; };
const packNpcHate = () => {
    const hate = Npc.hateStats(), home = NpcWander.homeTeleportStats();
    return { outOfReach: Number(hate.outOfReach), noPath: Number(hate.noPath), idleWithHate: Number(hate.idleWithHate),
        attackTimeout: Number(hate.attackTimeout), unseen: Number(home.unseen), blocked: Number(home.blocked),
        keptSwings: Number(Attack.keptSwings()), lostView: Number(AttackRange.lostFromViewCount()), spoilNoList: Number(SpoilSweep.sparedSpoils()) };
};

function isBotSession(session) {
    return session && session.accountId && String(session.accountId).startsWith('bot_');
}

const PopulationStatus = {
    counts() {
        const BotManager = invoke('GameServer/Bot/BotManager');
        let hot = 0, merchants = 0;
        for (const session of BotManager.sessions || []) {
            if (!isBotSession(session) || !session.actor) continue;
            hot++;
            if (session.plan === 'merchant') merchants++;
        }
        const lifeCounts = LifeState.counts();
        return {
            hot, active: Math.max(0, hot - merchants), warm: lifeCounts.warm || 0, cold: lifeCounts.cold || 0,
            parties: PartyState.counts().active || 0, merchants, services: merchants,
            total: Math.max(hot, lifeCounts.total || 0), persisted: lifeCounts.total || 0,
            coldQueue: LifeState.coldDueSummary(Date.now()), targetCombat: LifeState.targetCombatSummary(),
            partyRequests: LifeState.partyRequestSummary(),
            raidSearch: invoke('GameServer/Bot/Population/PopulationService').opportunisticRaids?.searchCounters.snapshot() || null,
            marketState: MarketSnapshot.snapshot()
        };
    },

    heaps({ coldWorker, history = HistoryDatabase.stats(), checkpoint = CheckpointCoordinator.snapshot(),
        pathWorkers = PathfindingWorkerPool.stats() } = {}) {
        const heaps = { main: heapRecord(), cold: coldWorker?.v8Heap || null, clan: ClanPlanningCoordinator.metrics().v8Heap || null,
            history: history.v8Heap || null, checkpoint: checkpoint.v8Heap || null,
            market: MarketTradeOverviewReader.stats().v8Heap || null };
        (pathWorkers.v8Heaps || []).forEach((heap, index) => { heaps[`path${index}`] = heap; });
        return heaps;
    },

    nearText(coordinator) { return addon.popStPsrFormatNearText(packNear(coordinator)); },
    workerBusyText() { return addon.popStPsrFormatWorkerBusyText(packWorkerBusy(invoke('GameServer/Bot/Population/ColdSimulationCoordinator').takeBusyWindow())); },

    goalText(queue = {}, coordinator) {
        const worker = coordinator?.worker || {}, failures = coordinator?.failures || {};
        const mainElu = performance.eventLoopUtilization(mainEluMark);
        mainEluMark = performance.eventLoopUtilization();
        const pvp = PvpEncounterRuntime.passPeak(), geodata = GeodataEngine.storageStats();
        const swallowed = failures.swallowed === undefined
            ? invoke('GameServer/Bot/Population/ColdSimulationCoordinator').failureSnapshot().swallowed : failures.swallowed;
        return addon.popStPsrFormatGoalText({
            queueOverdue: N(queue?.overdue), queueDue: N(queue?.due), queueOldestAgeMs: N(queue?.oldestAgeMs),
            checkpointsRefused: N(worker.checkpointsRefused), stepsRefused: N(worker.stepsRefused),
            faultBackoff: N(failures.faultBackoff), faultQuarantined: N(failures.faultQuarantined),
            workerFaults: N(failures.workerFaults), swallowedCounts: Object.values(swallowed || {}).map(Number),
            commandDbErrors: N(failures.commandDbErrors), pathPool: packPathPool(PathfindingWorkerPool.stats()),
            packetRefused: packPacketRefused(), clanRestarts: N(ClanPlanningCoordinator.metrics().restarts),
            workerBusy: packWorkerBusy(invoke('GameServer/Bot/Population/ColdSimulationCoordinator').takeBusyWindow()),
            mainEluUtilization: Number(mainElu.utilization), workerHeapAfterGc: N(worker.heapAfterGc),
            workerHeapAfterGcMax10: N(worker.heapAfterGcMax10), stepLeadMs: N(worker.stepLeadMs),
            pvpLive: Number(pvp.live), pvpSteps: Number(pvp.steps), pvpMs: Number(pvp.ms), pvpLeft: Number(pvp.left),
            geoLoadedBytes: N(geodata.loadedBytes), geoLoadedRegions: N(geodata.loadedRegions),
            geoAttachedBytes: N(geodata.attachedBytes), workerGeoAttachedBytes: N(worker.geodata?.attachedBytes),
            geoRawRegions: N(geodata.rawRegions), geoIndexOnlyRegions: N(geodata.indexOnlyRegions),
            geoHeightFileReads: N(geodata.heightFileReads), workerGeoHeightFileReads: N(worker.geodata?.heightFileReads),
            npcHate: packNpcHate(), decision: packDecision(worker)
        });
    },

    decisionText(worker = {}) { return addon.popStPsrFormatDecisionText(packDecision(worker)); },
    swallowedText(swallowed = invoke('GameServer/Bot/Population/ColdSimulationCoordinator').failureSnapshot().swallowed) {
        const counts = Object.values(swallowed || {});
        return `swallowed=${counts.reduce((sum, count) => sum + count, 0)}/${counts.length}`;
    },
    pathPoolText(paths = PathfindingWorkerPool.stats()) {
        return `pathPool=${paths.started ? paths.workers || 0 : '-'}/${paths.size || 0} pathCrashes=${paths.crashes || 0}/${paths.respawns || 0}`;
    },
    packetRefusedText() { const r = PacketFrame.refusals(); return `packetRefused=${r.inbound}/${r.outbound}/${r.unterminated}`; },
    soloWindowText(w) {
        if (!w) return '';
        const rate = w.huntMs > 0 ? (3.6e6 * w.steps / w.huntMs).toFixed(1) : '-';
        const ended = Object.entries(w.ended || {}).map(([why, count]) => `${why}:${count}`).join(',') || '-';
        return ` huntSteps=${rate}/${w.steps > 0 ? (w.rounds / w.steps).toFixed(1) : '-'} windowEnd=${ended}`;
    },
    doorsText(doors) { return doors ? ` doors=${Object.entries(doors).map(([caller, row]) => `${caller}:${row.join(':')}`).join(',')} rejected=${top(DecisionEvents.rejections())}` : ''; },
    situationsText(worker, main) { return addon.popStPsrFormatSituationsText(Boolean(worker), packSituationsSide(worker), packSituationsSide(main)); },
    linksText(links) {
        return links ? ` links=${Object.entries(links).map(([link, r]) => `${link}:${r.rebuilt}/${r.kept}${r.maskOnly === undefined ? '' : `,mask${r.maskOnly},key${r.keyOnly}`},new${r.unjudged}`).join(';')}` : '';
    },
    npcHateText() {
        const h = Npc.hateStats(), home = NpcWander.homeTeleportStats();
        return `npcHate=${h.outOfReach}o/${h.noPath}n/${h.idleWithHate}i/${h.attackTimeout}t/${home.unseen}h/${home.blocked}b keptSwings=${Attack.keptSwings()} lostView=${AttackRange.lostFromViewCount()} spoilNoList=${SpoilSweep.sparedSpoils()}`;
    },

    vitals() {
        const database = invoke('Database').stats(), paths = PathfindingWorkerPool.stats(), jobs = BackgroundJobRegistry.snapshot();
        const pick = (object, keys) => Object.fromEntries(keys.filter(key => object?.[key] !== undefined).map(key => [key, object[key]]));
        return {
            bots: LifeState.counts(), players: invoke('GameServer/Bot/Population/PopulationService').realPlayerSessions().length,
            lag: { nowMs: Math.round(Metrics.currentEventLoopLag()), sustainedMs: Math.round(Metrics.sustainedEventLoopLag()) },
            database: { ...pick(database, ['path', 'historyPath', 'pending', 'maxPending', 'failures', 'avgWaitMs', 'avgRunMs', 'operations', 'overBudgetJobs']),
                checkpoint: pick(database.checkpoint, ['inFlight', 'last', 'lastReset', 'lastResetAttempt']), maintenance: database.maintenance || null },
            pathWorkers: pick(paths, ['workers', 'size', 'busy', 'queue', 'companionBusy', 'companionQueue', 'inFlight', 'crashes', 'respawns']),
            geodata: GeodataEngine.storageStats(), mainHeap: heapRecord(), safetyRepairs: Metrics.lastSafetyRepairs || null,
            jobs: jobs.enabled === false ? null : { ...pick(jobs, ['registered', 'inFlight']), jobs: Object.fromEntries(Object.entries(jobs.jobs || {})
                .map(([name, job]) => [name, pick(job, ['inFlight', 'started', 'completed', 'deferred', 'errors', 'lastStartedAt', 'lastCompletedAt'])])) }
        };
    },

    summary() {
        if (!Config.developerDiagnostics) return { enabled: false };
        const counts = this.counts(), metrics = Metrics.snapshot(), market = MarketTelemetry.snapshot();
        const governor = BackgroundWorkGovernor.snapshot(), backgroundJobs = BackgroundJobRegistry.snapshot();
        const hotLod = invoke('GameServer/Bot/AI/HotActorLodPolicy').snapshot(invoke('GameServer/Bot/BotManager').sessions || []);
        const hotDispatch = invoke('GameServer/Bot/AI/HotAiDispatcher').snapshot();
        const clanSimulation = { founder: ClanSimulationService.metrics(), actions: ClanActionService.metrics(),
            economy: ClanEconomyService.metrics(), warehouse: ClanWarehouseService.metrics(), goals: ClanGoalService.metrics(),
            titles: ClanTitleService.metrics(), market: ClanMarketService.metrics(), party: ClanPartyService.metrics() };
        const coldWorker = invoke('GameServer/Bot/Population/ColdSimulationCoordinator').snapshot();
        const database = invoke('Database').stats(), pathWorkers = PathfindingWorkerPool.stats();
        const raidAggro = invoke('GameServer/World/RaidBossMinionManager').stats(), raidIndex = invoke('GameServer/World/RaidEntityIndex').stats(invoke('GameServer/World/World'));
        const npcDecay = NpcDecay.stats(), farmIndex = LifeState.occupancyIndex(), farmSpots = [];
        for (const spotId of farmIndex.spotIds()) {
            const spot = SpotProfiles.findById(spotId), present = spot ? farmIndex.physicalCount(spotId) : 0;
            if (present) farmSpots.push({ spotId: String(spotId), present: Number(present), capacity: Number(LevelingRoutes.roomForSpot(spot)) });
        }
        const missingTotal = Number(require('../Economy/PurchaseFunding').summary().moneyPacketMissing);
        const improvement = invoke('GameServer/Bot/Economy/BotImprovementService').summary();
        const planDeferred = N(invoke('GameServer/Bot/Population/PopulationService').planDeferred);
        const coldBuffSales = invoke('GameServer/Bot/Economy/ColdBuffService').summary(), clanFinanceMs = invoke('GameServer/ClanHall/Runtime').financeSummary().p95Ms;
        const d = metrics.delta || {}, res = metrics.resolve || {}, sch = metrics.scheduler || {}, pf = metrics.partyFormation || {};
        const asm = invoke('GameServer/Bot/Population/PopulationService').partyAssemblyEvents?.metrics || {};
        const ap = metrics.pathfinding?.actor || {}, cmp = metrics.pathfinding?.companion || {}, fl = metrics.activationFloor || {};
        const co = metrics.coldOwner || {}, sr = metrics.stateRetention || {}, cp = database.checkpoint || {}, cpL = cp.last || {};
        const dl = metrics.eventLoop.delay || {}, w = coldWorker.worker || {}, qh = w.queueHead, cq = coldWorker.queue || {};
        const ref = coldWorker.refusals || {}, rev = coldWorker.reviews || {}, sn = coldWorker.snapshots || {}, lsn = sn.last || {};
        const cw = clanSimulation.goals.equipment?.worker || {}, caches = w.caches?.spotValue || {};
        const swallowed = invoke('GameServer/Bot/Population/ColdSimulationCoordinator').failureSnapshot().swallowed;
        const built = addon.popStPsrBuildSummary({
            hot: Number(counts.hot), warm: Number(counts.warm), cold: Number(counts.cold), parties: Number(counts.parties), persisted: Number(counts.persisted), merchants: Number(counts.merchants),
            coldDueOverdue: Number(counts.coldQueue.overdue), coldDueAll: Number(counts.coldQueue.due), coldDueHighLevel: Number(counts.coldQueue.highLevel), coldDueReplans: Number(counts.coldQueue.replans), coldDueOldestAgeMs: Number(counts.coldQueue.oldestAgeMs),
            partyReqTotal: Number(counts.partyRequests.total), partyReqRequired: Number(counts.partyRequests.required), partyReqPreferred: Number(counts.partyRequests.preferred), partyReqBlocked: Number(counts.partyRequests.blocked), partyReqMaxAgeMs: Number(counts.partyRequests.maxAgeMs), partyRequiredReasons: packKv(counts.partyRequests.requiredReasons),
            listingsOpened: Number(market.delta.listingsOpened), speculativeListings: Number(market.delta.speculativeListings), buyStoresOpened: Number(market.delta.buyStoresOpened), purchases: Number(market.delta.purchases), itemsSold: Number(market.delta.itemsSold), adenaTraded: Number(market.delta.adenaTraded),
            dynamicBuyerSales: Number(market.delta.dynamicBuyerSales), dynamicBuyerItems: Number(market.delta.dynamicBuyerItems), dynamicBuyerAdena: Number(market.delta.dynamicBuyerAdena), staticBuyerSales: Number(market.delta.staticBuyerSales), staticBuyerItems: Number(market.delta.staticBuyerItems), staticBuyerAdena: Number(market.delta.staticBuyerAdena),
            marketNoOffer: Number(market.delta.noOffer), marketFundingShort: Number(market.delta.fundingShort), marketSoldOut: Number(market.delta.soldOut), marketExpired: Number(market.delta.expired), marketDemandClosed: Number(market.delta.demandClosed), marketDemandPrunedItems: Number(market.delta.demandPrunedItems),
            hotTicks: Number(d.hotTicks), backgroundResolves: Number(d.backgroundResolves), partyResolves: Number(d.partyResolves), combatActions: Number(d.combatActions), skillUses: Number(d.skillUses), heals: Number(d.heals),
            skippedResolves: Number(d.skippedResolves), skipReasons: packKv(metrics.skippedResolveReasons), activations: Number(d.activations), activationRefusals: N(d.activationRefusals), lateInViewActivations: N(d.lateInViewActivations), lateInViewWalkers: N(d.lateInViewWalkers), refusalReasons: packKv(metrics.activationRefusalReasons), cooldowns: Number(d.cooldowns),
            partyFormations: Number(d.partyFormations), partyRecruits: Number(d.partyRecruits), partyDissolutions: Number(d.partyDissolutions), partyFormP95Ms: N(pf.p95Ms), assemblyEvents: N(asm.events), assemblyAttempts: N(asm.attempts), assemblyMeetingCut: N(asm.meetingCut), partyFormBudgetStops: N(d.partyFormationBudgetStops), partyFormDeferrals: N(d.partyFormationDeferrals),
            partyFormStages: Object.entries(metrics.partyFormationStages || {}).map(([k, v]) => ({ key: k, val: N(v?.p95Ms) })),
            dbFlushes: Number(d.dbFlushes), resolveAvgMs: N(res.avgMs), resolveP95Ms: N(res.p95Ms), schedulerMode: String(sch.mode || 'unknown'), playerMode: String(sch.playerMode || 'idle'), realPlayers: N(sch.realPlayers), connectingPlayers: N(sch.connectingPlayers), companions: N(sch.companions), schedulerLagMs: N(sch.lagMs), backgroundDeferrals: N(d.backgroundDeferrals), slowResolves: N(d.slowResolves),
            actorPathCount: N(ap.count), actorPathP95Ms: N(ap.p95Ms), actorPathMaxMs: N(ap.maxMs), companionPathCount: N(cmp.count), companionPathP95Ms: N(cmp.p95Ms), companionPathMaxMs: N(cmp.maxMs),
            pathWorkers: packPathPool(pathWorkers), pathBusy: N(pathWorkers.busy), pathQueue: N(pathWorkers.queue), pathMaxQueue: N(pathWorkers.maxQueue), pathCompleted: N(pathWorkers.completed), pathErrors: N(pathWorkers.errors), pathRejected: N(pathWorkers.rejected), pathStale: N(pathWorkers.stale), pathCompanionBusy: N(pathWorkers.companionBusy), pathCompanionQueue: N(pathWorkers.companionQueue),
            packetRefused: packPacketRefused(), swallowedCounts: Object.values(swallowed || {}).map(Number),
            raidEngagements: N(raidAggro.engagements), raidMinionsAlerted: N(raidAggro.minionsAlerted), raidRefills: N(raidAggro.refills), raidGroupVisits: N(raidAggro.groupVisits), raidRemovalFeeds: N(raidAggro.removalFeeds), raidBosses: N(raidIndex.bosses), raidMinions: N(raidIndex.minions), raidRebuilds: N(raidIndex.rebuilds), raidObjectsScanned: N(raidIndex.objectsScanned),
            npcDecayScheduled: N(npcDecay.scheduled), npcDecayExpired: N(npcDecay.expired), npcDecayRetries: N(npcDecay.retries), npcDecayDiscarded: N(npcDecay.discarded), npcHate: packNpcHate(),
            heapUsedBytes: N(metrics.memory?.heapUsed), lagMs: Number(metrics.eventLoop.lagMs), sustainedLagMs: Number(Metrics.sustainedEventLoopLag()), maxLagMs: Number(metrics.eventLoop.maxLagMs),
            moneyPacketMissingTotal: missingTotal, lastMoneyPacketMissing, coldBuffOffers: Number(coldBuffSales.offers), coldBuffSold: Number(coldBuffSales.sold), coldBuffDropped: Number(coldBuffSales.dropped),
            improvementDeferred: Number(improvement.improvementDeferred), improvementRetired: Number(improvement.improvementRetired), planDeferred,
            floorCandidates: N(d.activationFloorCandidates), floorAccepted: N(d.activationFloorAccepted), floorRejected: N(d.activationFloorRejected), floorGeoChecks: N(d.activationFloorGeoChecks), floorCacheHits: N(d.activationFloorCacheHits), floorBudgetDeferred: N(d.activationFloorBudgetDeferred), floorP95Ms: N(fl.p95Ms), floorReasons: packKv(fl.reasons),
            lodFull: Number(hotLod.population.full), lodVisible: Number(hotLod.population.visible), lodPreload: Number(hotLod.population.preload), lodFullTicks: N(hotLod.delta.fullTicks), lodVisibleTicks: N(hotLod.delta.visibleTicks), lodPreloadTicks: N(hotLod.delta.preloadTicks), lodDeferrals: N(hotLod.delta.deferrals), lodPromotions: N(hotLod.delta.promotions), lodTickP95Ms: N(hotLod.tick.p95Ms), lodStatusP95Ms: N(hotLod.status.p95Ms), lodPacketBroadcasts: N(hotLod.delta.packetBroadcasts), lodPacketSkips: N(hotLod.delta.packetSkips), lodPacketRecipients: N(hotLod.delta.packetRecipients),
            lodSubsystems: Object.entries(hotLod.subsystems || {}).map(([name, v]) => ({ name, count: N(v.count), p95Ms: N(v.p95Ms), items: N(v.items) })),
            clanFinanceMs: Number(clanFinanceMs), safetyRepairs: (Metrics.lastSafetyRepairs || [0, 0, 0]).map(Number), boardReviewWakeups: N(d.boardReviewWakeups),
            hotDispatchDepth: N(hotDispatch.depth), hotDispatchUrgentDepth: N(hotDispatch.urgentDepth), hotDispatchMaxDepth: N(hotDispatch.maxDepth), hotDispatchEnqueued: N(hotDispatch.enqueued), hotDispatchCompleted: N(hotDispatch.completed), hotDispatchCoalesced: N(hotDispatch.coalesced), hotDispatchCanceled: N(hotDispatch.canceled), hotDispatchErrors: N(hotDispatch.errors), hotDispatchWaitP95Ms: N(hotDispatch.waitP95Ms), hotDispatchWaitMaxMs: N(hotDispatch.waitMaxMs), hotDispatchRunP95Ms: N(hotDispatch.runP95Ms), hotDispatchRunMaxMs: N(hotDispatch.runMaxMs),
            coldOwnerCommitted: N(d.coldOwnerCommitted), coldOwnerRejected: N(d.coldOwnerRejected), coldOwnerErrors: N(d.coldOwnerErrors), coldOwnerLegacyDeferred: N(d.coldOwnerLegacyDeferred), legacyOwnershipConflicts: N(d.legacyOwnershipConflicts), coldOwnerLegacyReasons: packKv(co.legacyReasons), coldOwnerRejectReasons: packKv(co.rejectReasons), coldOwnerCommitP95Ms: N(co.commit?.p95Ms), coldOwnerHandoffs: N(d.coldOwnerHandoffs), farmSpots,
            dbPending: N(database.pending), dbMaxPending: N(database.maxPending), dbSnapshots: N(database.snapshots), dbFailures: N(database.failures), dbRefusals: N(database.refusals),
            dbOps: Object.entries(database.operations || {}).map(([operation, v]) => ({ operation, failures: N(v.failures), refusals: N(v.refusals) })),
            dbOverBudget: Object.entries(database.overBudgetJobs || {}).map(([operation, e]) => ({ operation, count: Number(e.count), maxMs: Number(e.maxMs) })), coldOwnerDbBusy: N(d.coldOwnerDbBusy),
            checkpointReady: Boolean(cp.ready), checkpointStarted: Boolean(cp.started), checkpointInFlight: Boolean(cp.inFlight), checkpointCompleted: N(cp.completed), checkpointSkipped: N(cp.skipped), checkpointBusy: N(cp.busy), checkpointErrors: N(cp.errors), checkpointP95Ms: N(cp.p95Ms), checkpointFrames: N(cp.frames), checkpointLogFrames: N(cpL.logFrames), checkpointCheckpointedFrames: N(cpL.checkpointedFrames), checkpointAfterBytes: N(cpL.afterBytes), checkpointResets: N(cp.resets), checkpointResetBusy: N(cp.resetBusy), checkpointResetErrors: N(cp.resetErrors), checkpointRestarts: N(cp.restarts),
            stateRetentionRuns: N(d.stateRetentionRuns), stateRetentionRows: N(d.stateRetentionRows), stateRetentionPolicy: String(sr.policy || 'none'), stateRetentionNextPolicy: String(sr.nextPolicy || 'none'), stateRetentionP95Ms: N(sr.p95Ms), stateRetentionPolicyRows: packKv(sr.policyRows), maintenanceRefusals: packKv(database.maintenance?.refusals), stateRetentionErrors: N(d.stateRetentionErrors), stateRetentionOverruns: N(d.stateRetentionOverruns),
            clanFounderCreated: N(clanSimulation.founder.founderCreated), clanExistingJoins: N(clanSimulation.founder.existingClanJoins), clanFounderBlocked: N(clanSimulation.founder.founderBlocked),
            clanActionsClaimed: N(clanSimulation.actions.claimed), clanActionsSucceeded: N(clanSimulation.actions.succeeded), clanActionsFailed: N(clanSimulation.actions.failed), clanActionsQueueAgeAvgMs: N(clanSimulation.actions.queueAgeAvgMs), clanActionsResolved: N(clanSimulation.actions.resolved), clanActionsReleasedUnstarted: N(clanSimulation.actions.releasedUnstarted), clanActionsDeferred: N(clanSimulation.actions.deferred), clanActionsQueuePending: N(clanSimulation.actions.queuePending), clanActionsQueueReady: N(clanSimulation.actions.queueReady), clanActionsQueueRunning: N(clanSimulation.actions.queueRunning), clanActionsQueueOldestReadyAgeMs: N(clanSimulation.actions.queueOldestReadyAgeMs), clanActionsLeaseRecoveries: N(clanSimulation.actions.leaseRecoveries), clanActionsReleaseConflicts: N(clanSimulation.actions.releaseConflicts), clanActionsBudgetOverruns: N(clanSimulation.actions.budgetOverruns),
            clanActionStages: packStages(clanSimulation.actions.stages, ['claim', 'projection', 'execute', 'settle', 'follow_up', 'total']),
            clanActionTypeStages: ['goal_plan', 'contribution', 'warehouse', 'market', 'party'].map(t => ({ key: t, val: N(clanSimulation.actions.stages?.[`execute:${t}`]?.p95Ms) })),
            clanActionDeferP95Ms: N(clanSimulation.actions.stages?.defer?.p95Ms), clanFounderStages: packStages(clanSimulation.founder.stages, ['candidate_projection', 'clan_projection', 'resolve_candidate', 'scan_loop', 'total']), clanFounderBudgetStops: N(clanSimulation.founder.budgetStops), clanFounderBudgetOverruns: N(clanSimulation.founder.budgetOverruns),
            clanLevelUps: N(clanSimulation.economy.levelUps), clanDepositsApplied: N(clanSimulation.warehouse.depositsApplied), clanActiveGoals: N(clanSimulation.goals.activeGoals), clanGoalReplans: N(clanSimulation.goals.replans),
            clanLlmRequested: N(clanSimulation.goals.llm?.requested), clanLlmSelected: N(clanSimulation.goals.llm?.selected), clanLlmFallback: N(clanSimulation.goals.llm?.fallback), clanLlmPendingEntries: N(clanSimulation.goals.llm?.pendingEntries), clanLlmPromptTokens: N(clanSimulation.goals.llm?.promptTokensActual || clanSimulation.goals.llm?.promptTokensEstimated), clanLlmCompletionTokens: N(clanSimulation.goals.llm?.completionTokens),
            clanContextBuilds: N(clanSimulation.goals.context?.builds), clanContextTokenAvg: N(clanSimulation.goals.context?.tokenAvg), clanCandidatesCacheHits: N(clanSimulation.goals.candidates?.cacheHits),
            clanTitlesAppliedClans: N(clanSimulation.titles.appliedClans), clanTitlesAppliedTitles: N(clanSimulation.titles.appliedTitles), clanTitleLlmRequested: N(clanSimulation.titles.llm?.requested), clanTitleLlmPendingEntries: N(clanSimulation.titles.llm?.pendingEntries), clanTitleLlmPromptTokens: N(clanSimulation.titles.llm?.promptTokensActual || clanSimulation.titles.llm?.promptTokensEstimated), clanTitleLlmCompletionTokens: N(clanSimulation.titles.llm?.completionTokens),
            clanMarketPurchases: N(clanSimulation.market.purchases), clanMarketDeposited: N(clanSimulation.market.deposited), clanPartyStarted: N(clanSimulation.party.operationsStarted), clanPartySucceeded: N(clanSimulation.party.operationsSucceeded), clanPartyFailed: N(clanSimulation.party.operationsFailed),
            governorMode: String(governor.mode || 'idle'), governorUsedMs: N(governor.usedMs), governorCapMs: N(governor.capMs), governorResourcesCount: Object.keys(governor.resources || {}).length, governorAdmitted: N(governor.admitted), governorDeferred: N(governor.deferred), governorCompleted: N(governor.completed), governorOverruns: N(governor.overruns), governorDeferrals: packKv(governor.deferralReasons),
            governorJobs: Object.entries(governor.jobs || {}).map(([job, v]) => ({ job, admitted: N(v.admitted), deferred: N(v.deferred), completed: N(v.completed), overruns: N(v.overruns), grantedMs: N(v.grantedMs), actualMs: N(v.actualMs) })),
            clanWorkerRunning: Boolean(cw.running), clanWorkerPending: N(cw.pending), clanWorkerCompleted: N(cw.completed), clanWorkerFailures: N(cw.failures), clanWorkerMaxRunMs: N(cw.maxRunMs),
            loopDelayP95Ms: N(dl.p95Ms), loopDelayP99Ms: N(dl.p99Ms), loopDelayMaxMs: N(dl.maxMs), loopDelayWindowMs: N(dl.windowMs),
            bgJobsRegistered: N(backgroundJobs.registered), bgJobsInFlight: N(backgroundJobs.inFlight), bgJobsTickMs: N(backgroundJobs.tickMs), bgJobsDue: N(backgroundJobs.due), bgJobsStarted: N(backgroundJobs.started), bgJobsCompleted: N(backgroundJobs.completed), bgJobsSkipped: N(backgroundJobs.skipped), bgJobsDeferred: N(backgroundJobs.deferred), bgJobsCoalesced: N(backgroundJobs.coalesced), bgJobsErrors: N(backgroundJobs.errors),
            heapsText: heapsLine(PopulationStatus.heaps({ coldWorker: w, history: database.history, checkpoint: cp, pathWorkers })),
            commitStages: Object.entries(cq.stages || {}).map(([k, v]) => ({ key: k, val: N(v?.p95Ms) })), afterCommitSteps: packKv(cq.afterCommitSteps), commitTriggers: packKv(cq.flushReasons), commitWindowFlushes: N(cq.windowFlushes), commitWindowDenied: N(cq.windowDenied),
            coldWorkerReady: Boolean(coldWorker.ready), coldWorkerStarted: Boolean(coldWorker.started), coldWorkerHeartbeatAgeMs: Number(coldWorker.heartbeatAgeMs ?? -1), workerPaused: Boolean(w.paused), workerStopping: Boolean(w.stopping), workerHeapCode: N(w.heap), workerMaxInFlight: N(w.maxInFlight), workerSelected: N(w.selected), workerResolved: N(w.resolved), workerProposals: N(w.proposals),
            workerQueueHead: { present: Boolean(qh), kind: String(qh?.kind || ''), current: Boolean(qh?.current), overdue: Boolean(qh?.overdue), ageMs: N(qh?.ageMs) },
            workerInFlight: N(w.inFlight), workerDirty: N(w.dirty), workerCommanding: N(w.commanding), workerCommandingAgeMs: N(w.commandingAgeMs), workerInFlightAgeMs: N(w.inFlightAgeMs), workerPartyCapacityBursts: N(w.partyCapacityBursts), workerPartyCapacityDeferrals: N(w.partyCapacityDeferrals),
            workerFlushes: N(w.flushes), workerFlushRows: N(w.flushRows), workerLastFlushRows: N(w.lastFlushRows), workerMaxFlushRows: N(w.maxFlushRows), workerFlushReasons: packKv(w.flushReasons), workerStallRecoveries: N(w.stallRecoveries), workerOrphanRecoveries: N(w.orphanRecoveries), workerNearHeld: N(w.nearHeld),
            coldWorkerHeldAcks: N(coldWorker.heldAcks), workerLateAcks: N(w.lateAcks), coldWorkerAckWith: N(coldWorker.ackState?.with), coldWorkerAckWithout: N(coldWorker.ackState?.without), workerAckUnbuilt: N(w.ackUnbuilt),
            workerProposalCompactions: N(w.proposalCompactions), workerProposalOversize: N(w.proposalOversize), workerProposalOversizeRejected: N(w.proposalOversizeRejected), workerEventLoopLagP95Ms: N(w.eventLoopLagP95Ms), workerEventLoopLagMaxMs: N(w.eventLoopLagMaxMs),
            workerBusy: packWorkerBusy(invoke('GameServer/Bot/Population/ColdSimulationCoordinator').takeBusyWindow()), commitRefused: packKv(ref.commitRefused), staleCommand: N(ref.staleCommand),
            reviewsSent: N(rev.sent), reviewsOk: N(rev.ok), reviewRefused: packKv(rev.refused), reviewsSkipped: N(w.reviewsSkipped), reviewsPlan: N(rev.plan), reviewsBuff: N(rev.buff), reviewsTraining: N(rev.training),
            workerHeapUsedBytes: N(w.heapUsed), workerHeapAfterGc: N(w.heapAfterGc), workerHeapAfterGcMax10: N(w.heapAfterGcMax10), workerRestarts: N(coldWorker.workerRestarts),
            economyHits: N(coldWorker.economyDecisions?.hits), economyMisses: N(coldWorker.economyDecisions?.misses), economyHeld: N(coldWorker.economyDecisions?.held),
            ipcIn: N(coldWorker.messagesIn), ipcOut: N(coldWorker.messagesOut), ipcInvalid: N(coldWorker.invalidMessages), ipcDuplicate: N(coldWorker.duplicateMessages), ipcRejects: packKv(coldWorker.invalidReasons),
            commitQueueDepth: N(cq.depth), commitQueueP0: N(cq.p0), commitQueueP1: N(cq.p1), commitQueueP2: N(cq.p2), commitFlowCommitted: N(cq.committed), commitFlowStale: N(cq.stale), commitFlowRejected: N(cq.rejected), commitLagP95Ms: N(cq.queueP95Ms), commitLagOldestMs: N(cq.oldestMs), commitP95Ms: N(cq.commitP95Ms), commitBusy: N(cq.busy), commitRetries: N(cq.retries),
            workerCaches: { present: Boolean(w.caches), memo: N(caches.memo), best: N(caches.best), income: N(caches.income), bases: N(caches.bases), cells: N(caches.cells), memoHits: N(caches.memoHits), memoMisses: N(caches.memoMisses), memoEvictions: N(caches.memoEvictions), incomeEvictions: N(caches.incomeEvictions), baseEvictions: N(caches.baseEvictions), resets: N(caches.resets), bestHits: N(caches.bestHits), bestMisses: N(caches.bestMisses), incomeHits: N(caches.incomeHits), incomeMisses: N(caches.incomeMisses), kitProfiles: N(w.caches?.kitProfiles) },
            mainKits: Number(ColdCombatProfile.kitStoreSize()), snapshotsDirty: N(sn.dirty), snapshotsCritical: N(sn.critical), snapshotsInFlight: Boolean(sn.inFlight), lastSnapshotMode: String(lsn.mode || 'none'), lastSnapshotRows: N(lsn.rows), lastSnapshotPages: N(lsn.pages), lastSnapshotDurationMs: N(lsn.durationMs), snapshotsFullRuns: N(sn.fullRuns), snapshotsDirtyRuns: N(sn.dirtyRuns), snapshotsCriticalRuns: N(sn.criticalRuns), snapshotsDeferrals: N(sn.deferrals), snapshotsYields: N(sn.yields),
            near: packNear(coldWorker), decision: packDecision(w)
        });
        lastMoneyPacketMissing = missingTotal;
        return {
            ...counts, metrics, governor, backgroundJobs,
            opportunisticRaids: invoke('GameServer/Bot/Population/PopulationService').opportunisticRaids?.snapshot() || null,
            clanSimulation, market, hotLod, hotDispatch, line: built.line,
            moneyPacketMissing: built.moneyPacketMissing, moneyPacketMissingTotal: built.moneyPacketMissingTotal,
            improvementDeferred: improvement.improvementDeferred, improvementRetired: improvement.improvementRetired, planDeferred,
            coldBuffSales, clanFinanceMs, safetyRepairs: built.safetyRepairs,
            boardReviewWakeups: d.boardReviewWakeups || 0, coldWorker
        };
    }
};

module.exports = PopulationStatus;
