'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

require('./helpers/databaseIsolation');
require('../src/Global');

const Database = invoke('Database');
const DataCache = invoke('GameServer/DataCache');
const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const Protocol = require('../src/GameServer/Bot/Population/ColdSimulationProtocol');
const { ColdSimulationCoordinator } = require('../src/GameServer/Bot/Population/ColdSimulationCoordinator');
const { RaidSupplyPreparation } = require('../src/GameServer/Bot/Population/RaidSupplyPreparation');
const HotActivation = invoke('GameServer/Bot/Population/HotActivation');
const ActivationPlacement = invoke('GameServer/Bot/Population/ActivationPlacement');
const ColdSimulationOwner = invoke('GameServer/Bot/Population/ColdSimulationOwner');
const BotManager = invoke('GameServer/Bot/BotManager');
const SharedCoordinator = invoke('GameServer/Bot/Population/ColdSimulationCoordinator');

let tempDir = null;

async function seedColdBot(id, name) {
    const now = Date.now();
    const account = `headless_${id}`;
    await Database.createAccount(account, 'fixture');
    await Database.createCharacter(account, {
        name, race: 0, classId: 0, maxHp: 100, maxMp: 100,
        sex: 0, face: 0, hair: 0, hairColor: 0, locX: 100, locY: 200, locZ: 0
    });
    const rows = await Database.fetchCharacters(account);
    const charId = Number(rows.find(row => row.name === name).id);
    await Database.execute([`INSERT INTO bot_life_state
        (characterId, accountName, characterName, phase, activity,
         simulationRevision, activityStartedAt, nextResolveAt,
         lastResolvedAt, updatedAt, statsJson, inventorySummary, hp, maxHp, mp, maxMp)
        VALUES (?, ?, ?, 'cold', 'hunting', 3, ?, ?, ?, ?, '{}', '{}', 100, 100, 100, 100)`,
    [charId, account, name, now, now + 60000, now, now]]);
    const native = (await Database.execute(['SELECT * FROM bot_life_state WHERE characterId = ?', [charId]]))[0];
    return LifeState.acceptLifecycleRow(native);
}

function makeCoordinator() {
    const c = new ColdSimulationCoordinator();
    const sent = [];
    let failNextFence = null;
    c.workerEpoch = 'fence-refcount-test';
    c.ready = true;
    c.snapshotsLoaded = true;
    c.worker = {
        terminate: async () => {},
        postMessage(message) {
            sent.push(message);
            if (message.type === 'fence') {
                const mode = failNextFence;
                failNextFence = null;
                if (mode === 'timeout') return;
                if (mode === 'fault') {
                    setImmediate(() => c.onMessage(
                        Protocol.envelope('fault', message.workerEpoch, { reason: 'fence_refused', msgId: message.msgId }),
                        c.worker, c.workerEpoch
                    ));
                    return;
                }
                setImmediate(() => c.onMessage(
                    Protocol.envelope('fence_ack', message.workerEpoch, { characterId: message.payload.characterId, proposal: null }, message.msgId),
                    c.worker, c.workerEpoch
                ));
            } else if (message.type === 'snapshot_page' && message.payload?.ack) {
                setImmediate(() => c.onMessage(
                    Protocol.envelope('ready', message.workerEpoch, { phase: 'state_loaded', characterId: message.payload.rows?.[0]?.state?.characterId || 0 }, message.msgId),
                    c.worker, c.workerEpoch
                ));
            } else if (message.type === 'shutdown') {
                setImmediate(() => c.onMessage(
                    Protocol.envelope('drained', message.workerEpoch, { ok: true }, message.msgId),
                    c.worker, c.workerEpoch
                ));
            }
        }
    };
    const lifecycleCalls = [];
    c.population = {
        executeWorkerLifecycleCommand: async (state) => {
            lifecycleCalls.push(state.characterId);
            return { ok: true, reason: 'command_applied', state };
        }
    };
    return { c, sent, lifecycleCalls, setNextFenceFailure: mode => { failNextFence = mode; } };
}

function makeIdentity(state, seq) {
    const checkpoint = Protocol.commandCheckpoint(state);
    return {
        identity: { characterId: state.characterId, commandId: `cmd-${seq}`, commandCheckpoint: checkpoint },
        request: { kind: 'lifecycle', characterId: state.characterId, commandId: `cmd-${seq}`, commandCheckpoint: checkpoint, state }
    };
}

async function checkCommandBlocked(c, state, lifecycleCalls, seq) {
    const latest = LifeState.cachedState(state.characterId) || state;
    const beforeCalls = lifecycleCalls.length;
    const { identity, request } = makeIdentity(latest, seq);
    const owned = Promise.resolve();
    c.commandInflight.set(latest.characterId, owned);
    try {
        const admitted = await c.admitWorkerCommand(identity, () => true);
        assert.equal(admitted.refused?.reason, 'hot_handoff_fenced', 'admitWorkerCommand must reject while fenced');
        const executed = await c.executeLifecycleCommand(request, identity, () => true);
        assert.equal(executed.ok, false);
        assert.equal(executed.reason, 'hot_handoff_fenced', 'executeLifecycleCommand must reject while fenced');
        assert.equal(lifecycleCalls.length, beforeCalls, 'worker lifecycle command must not execute while fenced');
    } finally {
        c.commandInflight.delete(latest.characterId);
    }
}

async function checkCommandAdmitted(c, state, lifecycleCalls, seq) {
    const latest = LifeState.cachedState(state.characterId) || state;
    const beforeCalls = lifecycleCalls.length;
    const { identity, request } = makeIdentity(latest, seq);
    const owned = Promise.resolve();
    c.commandInflight.set(latest.characterId, owned);
    try {
        const admitted = await c.admitWorkerCommand(identity, () => true);
        assert.equal(admitted.refused, undefined, 'admitWorkerCommand must admit after all fences release');
        assert.equal(admitted.state.characterId, latest.characterId);
        const executed = await c.executeLifecycleCommand(request, identity, () => true);
        assert.equal(executed.ok, true);
        assert.equal(lifecycleCalls.length, beforeCalls + 1, 'worker lifecycle command executes after all fences release');
    } finally {
        c.commandInflight.delete(latest.characterId);
    }
}

async function flushTicks() {
    for (let i = 0; i < 6; i++) await new Promise(resolve => setImmediate(resolve));
}

(async () => {
    fs.mkdirSync(path.join(process.cwd(), 'tmp'), { recursive: true });
    tempDir = fs.mkdtempSync(path.join(process.cwd(), 'tmp', 'cold-fence-refcount-'));
    options.default.Database.path = path.join(tempDir, 'world.sqlite');
    options.default.Database.historyPath = path.join(tempDir, 'history.sqlite');
    Database.init();
    assert(Database.isReady());
    DataCache.init();
    await LifeState.init();
    const stateA = await seedColdBot(1, 'headless_char1');
    const stateB = await seedColdBot(2, 'headless_char2');
    const idA = stateA.characterId;
    const idB = stateB.characterId;

    // 1. Concurrent fenceBot (Caller A + Caller B) with releaseFence / notifyState / acceptColdState.
    {
        const { c, sent, lifecycleCalls } = makeCoordinator();
        const fA = await c.fenceBot(idA, 200);
        const fB = await c.fenceBot(idA, 200);
        assert.equal(fA.ok, true);
        assert.equal(fB.ok, true);
        assert.equal(typeof fA.fenceToken, 'symbol');
        assert.equal(typeof fB.fenceToken, 'symbol');
        assert.notEqual(fA.fenceToken, fB.fenceToken);
        assert.equal(c.fencedBots.has(idA), true);
        assert.equal(c.fenceCount(idA), 2);

        const pagesBefore = sent.filter(m => m.type === 'snapshot_page').length;
        c.releaseFence(idA, stateA, fA);
        assert.equal(c.fencedBots.has(idA), true, 'bot must stay fenced after Caller A releaseFence while Caller B holds fence');
        assert.equal(c.fenceCount(idA), 1);
        assert.equal(sent.filter(m => m.type === 'snapshot_page').length, pagesBefore, 'early release must not republish cold bot to worker');
        await checkCommandBlocked(c, stateA, lifecycleCalls, 1);

        c.releaseFence(idA, stateA, fB);
        assert.equal(c.fencedBots.has(idA), false, 'bot must unfence after Caller B releases');
        assert.equal(c.fenceCount(idA), 0);
        await checkCommandAdmitted(c, stateA, lifecycleCalls, 2);

        // Same scenario when Caller A finishes via notifyState.
        const nA = await c.fenceBot(idA, 200);
        const nB = await c.fenceBot(idA, 200);
        c.notifyState(stateA, { fenceToken: nA.fenceToken });
        assert.equal(c.fencedBots.has(idA), true, 'bot must stay fenced after Caller A notifyState while Caller B holds fence');
        await checkCommandBlocked(c, stateA, lifecycleCalls, 3);
        c.notifyState(stateA, { fenceToken: nB.fenceToken });
        assert.equal(c.fencedBots.has(idA), false);
        await checkCommandAdmitted(c, stateA, lifecycleCalls, 4);

        // Same scenario when Caller A finishes via acceptColdState (including bare Symbol as 2nd arg).
        const aA = await c.fenceBot(idA, 200);
        const aB = await c.fenceBot(idA, 200);
        await flushTicks();
        const pagesBeforeAccept = sent.filter(m => m.type === 'snapshot_page').length;
        const earlyAccept = await c.acceptColdState(stateA, aA.fenceToken);
        assert.equal(earlyAccept.ok, false);
        assert.equal(earlyAccept.reason, 'hot_handoff_fenced', 'acceptColdState must defer handback while another fence is active');
        assert.equal(sent.filter(m => m.type === 'snapshot_page').length, pagesBeforeAccept, 'acceptColdState must not push cold state while still fenced');
        assert.equal(c.fencedBots.has(idA), true, 'bot must stay fenced after Caller A acceptColdState while Caller B holds fence');
        await checkCommandBlocked(c, stateA, lifecycleCalls, 5);
        const finalAccept = await c.acceptColdState(stateA, 200, { fenceToken: aB.fenceToken });
        assert.equal(finalAccept.ok, true);
        assert.equal(c.fencedBots.has(idA), false);
        await checkCommandAdmitted(c, stateA, lifecycleCalls, 6);
    }

    // 2. Double-release safety: Caller A calls acceptColdState/notifyState AND finally { releaseFence } with its token.
    {
        const { c, lifecycleCalls } = makeCoordinator();
        const fA = await c.fenceBot(idA, 200);
        const fB = await c.fenceBot(idA, 200);

        const early = await c.acceptColdState(stateA, 200, { fenceToken: fA.fenceToken });
        assert.equal(early.ok, false);
        assert.equal(early.reason, 'hot_handoff_fenced');
        c.releaseFence(idA, stateA, { fenceToken: fA.fenceToken });
        c.releaseFence(idA, undefined, fA);
        c.notifyState(stateA, { fenceToken: fA.fenceToken });

        assert.equal(c.fencedBots.has(idA), true, 'Caller A double-release must NOT steal Caller B fence');
        assert.equal(c.fenceCount(idA), 1);
        await checkCommandBlocked(c, stateA, lifecycleCalls, 7);

        c.releaseFence(idA, stateA, { fenceToken: fB.fenceToken });
        assert.equal(c.fencedBots.has(idA), false);
        assert.equal(c.fenceCount(idA), 0);
        await checkCommandAdmitted(c, stateA, lifecycleCalls, 8);
    }

    // 3. Strict token isolation: untyped Cooldown / rollbackPublishedBot + HotActivation.catch AND ConstPartySession.release CANNOT steal live tokens.
    {
        const { c, sent, lifecycleCalls } = makeCoordinator();
        const fHot = await c.fenceBot(idA, 200);
        const fB = await c.fenceBot(idA, 200);
        assert.equal(c.fenceCount(idA), 2);

        // Simulate BotManager.rollbackPublishedBot -> Cooldown.transitionToColdState -> acceptColdState (both untyped and releaseFence: false).
        const rollback1 = await c.acceptColdState(stateA, 200);
        assert.equal(rollback1.ok, false);
        assert.equal(rollback1.reason, 'hot_handoff_fenced');
        const rollback2 = await c.acceptColdState(stateA, 200, { releaseFence: false });
        assert.equal(rollback2.ok, false);
        assert.equal(rollback2.reason, 'hot_handoff_fenced');
        // Simulate ConstPartySession.release / untyped notifyState / untyped releaseFence.
        c.notifyState(stateA, { critical: true, reason: 'const_party_resumed', releaseFence: false });
        c.notifyState(stateA);
        c.releaseFence(idA);
        assert.equal(c.fenceCount(idA), 2, 'untyped releases must never decrement live Symbol lease tokens');

        // HotActivation.catch releases its own token -> Caller B's fB MUST remain active!
        const hotCatch = await c.acceptColdState(stateA, 200, fHot);
        assert.equal(hotCatch.ok, false);
        assert.equal(hotCatch.reason, 'hot_handoff_fenced');
        assert.equal(c.fencedBots.has(idA), true, 'Caller B live token must survive rollback + HotActivation.catch');
        assert.equal(c.fenceCount(idA), 1);
        await checkCommandBlocked(c, stateA, lifecycleCalls, 9);

        // When Caller B finishes even with state=null, deferred cold resync republishes the bot!
        await flushTicks();
        const pagesBeforeFinal = sent.filter(m => m.type === 'snapshot_page').length;
        c.releaseFence(idA, null, fB);
        assert.equal(c.fencedBots.has(idA), false);
        await flushTicks();
        assert(sent.filter(m => m.type === 'snapshot_page').length > pagesBeforeFinal,
            'final release with state=null must flush deferred cold resync to worker');
    }

    // 4. Failed fenceBot rolls back its own fence, resyncs cold bot on standalone failure, and never steals Caller B's fence.
    {
        const { c, sent, lifecycleCalls, setNextFenceFailure } = makeCoordinator();
        // 4a. Standalone timeout/fault rolls back fence AND queues cold resync so kernel.fence() removal never orphans bot.
        await flushTicks();
        const pagesBeforeTimeout = sent.filter(m => m.type === 'snapshot_page').length;
        setNextFenceFailure('timeout');
        const timedOut = await c.fenceBot(idA, 50);
        assert.equal(timedOut.ok, false);
        assert.equal(timedOut.fenceToken, null);
        assert.equal(c.fencedBots.has(idA), false, 'timed-out fenceBot must not leave bot fenced');
        await flushTicks();
        assert(sent.filter(m => m.type === 'snapshot_page').length > pagesBeforeTimeout,
            'standalone timed-out fenceBot must republish cold bot so worker does not orphan it');

        setNextFenceFailure('fault');
        const faulted = await c.fenceBot(idA, 200);
        assert.equal(faulted.ok, false);
        assert.equal(faulted.fenceToken, null);
        assert.equal(c.fencedBots.has(idA), false, 'faulted fenceBot must not leave bot fenced');

        // 4b. Caller B holds active fence; Caller A fails fenceBot and runs finally releases (typed, failed object, null token, untyped).
        const fB = await c.fenceBot(idA, 200);
        assert.equal(fB.ok, true);
        setNextFenceFailure('fault');
        const fA = await c.fenceBot(idA, 200);
        assert.equal(fA.ok, false);
        assert.equal(fA.fenceToken, null);
        assert.equal(c.fencedBots.has(idA), true, 'failed Caller A fenceBot must not drop Caller B fence');
        c.releaseFence(idA, stateA, fA);
        c.releaseFence(idA, stateA, { fenceToken: fA.fenceToken });
        c.releaseFence(idA, stateA, { ok: false });
        c.releaseFence(idA);
        c.notifyState(stateA, { fenceToken: fA.fenceToken });
        const acc = await c.acceptColdState(stateA, 200, { fenceToken: fA.fenceToken });
        assert.equal(acc.ok, false);
        assert.equal(c.fencedBots.has(idA), true, 'releaseFence after failed fenceBot must NOT steal Caller B fence');
        assert.equal(c.fenceCount(idA), 1);
        await checkCommandBlocked(c, stateA, lifecycleCalls, 10);

        c.releaseFence(idA, stateA, fB);
        assert.equal(c.fencedBots.has(idA), false);
    }

    // 5. markDirty while fenced defers snapshot publication until final fence drops; acceptColdState throw re-publishes (zero orphans).
    {
        const { c, sent } = makeCoordinator();
        const fB = await c.fenceBot(idA, 200);
        await flushTicks();
        const pagesWhileFenced = sent.filter(m => m.type === 'snapshot_page').length;

        const dirtyResult = c.markDirty(LifeState.cachedState(idA), { critical: true, reason: 'write_inside_fence' });
        assert.equal(dirtyResult.ok, true);
        assert.equal(dirtyResult.deferred, true, 'cold markDirty while fenced must defer publication');
        assert.equal(c.snapshotQueue.dirty.has(idA), false, 'cold markDirty must not enqueue snapshotQueue while fenced');
        await flushTicks();
        assert.equal(sent.filter(m => m.type === 'snapshot_page').length, pagesWhileFenced,
            'worker must not receive cold snapshot_page while fence is held');

        // Releasing final fence with state=null must flush deferred cold resync immediately.
        c.releaseFence(idA, null, fB);
        assert.equal(c.isFenced(idA), false);
        await flushTicks();
        assert(sent.filter(m => m.type === 'snapshot_page').length > pagesWhileFenced,
            'deferred markDirty must flush to worker as soon as final fence drops');

        // Non-fencing notifyState ({ releaseFence: false }, e.g. TradeMeetingService) also defers and flushes cleanly.
        const fC = await c.fenceBot(idA, 200);
        await flushTicks();
        const pagesBeforeTrade = sent.filter(m => m.type === 'snapshot_page').length;
        c.notifyState(LifeState.cachedState(idA), { reason: 'trade_meeting_native', critical: true, releaseFence: false });
        assert.equal(c.fencedBots.has(idA), true);
        await flushTicks();
        assert.equal(sent.filter(m => m.type === 'snapshot_page').length, pagesBeforeTrade);
        c.releaseFence(idA, null, fC);
        await flushTicks();
        assert(sent.filter(m => m.type === 'snapshot_page').length > pagesBeforeTrade,
            'deferred TradeMeetingService notifyState must flush when active fence releases');

        // acceptColdState throwing in ensureCraftRecipes drops fence AND republishes cold bot so it is never orphaned.
        const fD = await c.fenceBot(idA, 200);
        await flushTicks();
        const pagesBeforeThrow = sent.filter(m => m.type === 'snapshot_page').length;
        const origRecipes = c.ensureCraftRecipes.bind(c);
        let failOnce = true;
        c.ensureCraftRecipes = async (s) => {
            if (failOnce) { failOnce = false; throw new Error('synthetic_recipe_failure'); }
            return origRecipes(s);
        };
        await assert.rejects(() => c.acceptColdState(LifeState.cachedState(idA), 200, { fenceToken: fD.fenceToken }), /synthetic_recipe_failure/);
        c.ensureCraftRecipes = origRecipes;
        assert.equal(c.fencedBots.has(idA), false, 'acceptColdState error must not leak caller fence');
        await flushTicks();
        assert(sent.filter(m => m.type === 'snapshot_page').length > pagesBeforeThrow,
            'acceptColdState error must republish cold bot so worker does not orphan it');

        // Concurrent newer cold revision written & deferred while acceptColdState yields in ensureCraftRecipes
        // must still reach the worker (not be silently dropped by stale acceptColdState).
        const fE = await c.fenceBot(idA, 200);
        const oldRevState = LifeState.cachedState(idA);
        const oldRev = Number(oldRevState.simulation?.revision || 0);
        let resumeRecipes;
        const recipesEntered = new Promise(resolve => {
            let paused = false;
            c.ensureCraftRecipes = async (s) => {
                if (!paused) {
                    paused = true;
                    resolve();
                    await new Promise(done => { resumeRecipes = done; });
                }
                return origRecipes(s);
            };
        });
        await flushTicks();
        const pagesBeforeRace = sent.filter(m => m.type === 'snapshot_page').length;
        const acceptPromise = c.acceptColdState(oldRevState, 200, fE);
        await recipesEntered;
        await Database.execute(['UPDATE bot_life_state SET simulationRevision = ?, updatedAt = ? WHERE characterId = ?',
            [oldRev + 1, Date.now() + 5000, idA]]);
        const newRevState = LifeState.acceptLifecycleRow(
            (await Database.execute(['SELECT * FROM bot_life_state WHERE characterId = ?', [idA]]))[0]
        );
        assert.equal(newRevState.simulation.revision, oldRev + 1);
        c.notifyState(newRevState, { reason: 'trade_meeting_native', critical: true, releaseFence: false });
        assert.equal(c.deferredColdResync.has(idA), true, 'newer revision during acceptColdState await must defer while fenced');
        resumeRecipes();
        const acceptedRace = await acceptPromise;
        c.ensureCraftRecipes = origRecipes;
        assert.equal(acceptedRace.ok, true);
        await flushTicks();
        const racePages = sent.slice().filter(m => m.type === 'snapshot_page').slice(pagesBeforeRace);
        const publishedRevs = racePages.flatMap(m => (m.payload?.rows || []).map(r => Number(r.state?.simulation?.revision || 0)));
        assert(publishedRevs.includes(oldRev + 1),
            `worker must receive newer revision ${oldRev + 1} deferred during acceptColdState await (got ${JSON.stringify(publishedRevs)})`);
    }

    // 6. HotActivation releases its fence on success (no parked hot tokens across re-activation or non-Cooldown cold return).
    {
        const origWorker = SharedCoordinator.worker;
        const origEpoch = SharedCoordinator.workerEpoch;
        const origReady = SharedCoordinator.ready;
        const origSnapshotsLoaded = SharedCoordinator.snapshotsLoaded;
        const origPlacement = ActivationPlacement.resolve;
        const origHandoff = ColdSimulationOwner.handoffToMain;
        const origSpawn = BotManager.loadAndSpawnBot;
        try {
            SharedCoordinator.workerEpoch = 'hot-activation-fence-test';
            SharedCoordinator.ready = true;
            SharedCoordinator.snapshotsLoaded = true;
            SharedCoordinator.worker = {
                terminate: async () => {},
                postMessage(message) {
                    if (message.type === 'fence') {
                        setImmediate(() => SharedCoordinator.onMessage(
                            Protocol.envelope('fence_ack', message.workerEpoch, { characterId: message.payload.characterId, proposal: null }, message.msgId),
                            SharedCoordinator.worker, SharedCoordinator.workerEpoch
                        ));
                    }
                }
            };
            ActivationPlacement.resolve = (s) => ({ loc: { ...s.loc }, spot: null });
            ColdSimulationOwner.handoffToMain = async (s) => ({ ok: true, revision: Number(s.simulation?.revision || 0) + 1 });
            BotManager.loadAndSpawnBot = async () => {
                await Database.execute(['UPDATE bot_life_state SET phase = ? WHERE characterId = ?', ['hot', idB]]);
                LifeState.acceptLifecycleRow((await Database.execute(['SELECT * FROM bot_life_state WHERE characterId = ?', [idB]]))[0]);
                return { actor: { fetchId: () => idB } };
            };

            const act1 = await HotActivation.activate(LifeState.cachedState(idB), 'near_player');
            assert.equal(act1.ok, true, JSON.stringify(act1));
            assert.equal(SharedCoordinator.isFenced(idB), false, 'successful HotActivation must release its handoff fence once hot');
            assert.equal(SharedCoordinator.fenceCount(idB), 0);

            // Transitioning directly back to cold without Cooldown leaves zero stale fence.
            await Database.execute(['UPDATE bot_life_state SET phase = ? WHERE characterId = ?', ['cold', idB]]);
            LifeState.acceptLifecycleRow((await Database.execute(['SELECT * FROM bot_life_state WHERE characterId = ?', [idB]]))[0]);
            assert.equal(SharedCoordinator.isFenced(idB), false);

            // Re-activating an already-hot bot (e.g. clanLeaderInvite) must leave zero parked tokens.
            const stateC = await seedColdBot(3, 'headless_char3');
            const idC = stateC.characterId;
            await Database.execute(['UPDATE bot_life_state SET phase = ? WHERE characterId = ?', ['hot', idC]]);
            LifeState.acceptLifecycleRow((await Database.execute(['SELECT * FROM bot_life_state WHERE characterId = ?', [idC]]))[0]);
            BotManager.loadAndSpawnBot = async () => ({ actor: { fetchId: () => idC } });
            const act2 = await HotActivation.activate(LifeState.cachedState(idC), 'clan_leader_invite', { clanLeaderInvite: true });
            assert.equal(act2.ok, true, JSON.stringify(act2));
            assert.equal(SharedCoordinator.isFenced(idC), false, 're-activating hot bot must not stack/leak fence tokens');
            assert.equal(SharedCoordinator.fenceCount(idC), 0);

            // HotActivation failure when fenceBot returns mocked { ok: false } must NOT steal Caller B's live token.
            const stateD = await seedColdBot(4, 'headless_char4');
            const idD = stateD.characterId;
            const liveFenceB = await SharedCoordinator.fenceBot(idD, 200);
            assert.equal(liveFenceB.ok, true);
            const origFenceBot = SharedCoordinator.fenceBot;
            SharedCoordinator.fenceBot = async () => ({ ok: false, reason: 'synthetic_fence_fail' });
            BotManager.loadAndSpawnBot = async () => { throw new Error('synthetic_spawn_fail'); };
            try {
                const failedAct = await HotActivation.activate(LifeState.cachedState(idD), 'near_player');
                assert.equal(failedAct.ok, false);
                assert.equal(SharedCoordinator.isFenced(idD), true, 'failed HotActivation with mocked { ok: false } must not steal Caller B fence');
                assert.equal(SharedCoordinator.fenceCount(idD), 1);
            } finally {
                SharedCoordinator.fenceBot = origFenceBot;
                SharedCoordinator.releaseFence(idD, LifeState.cachedState(idD), liveFenceB);
                assert.equal(SharedCoordinator.isFenced(idD), false);
            }
        } finally {
            SharedCoordinator.clearFences();
            SharedCoordinator.worker = origWorker;
            SharedCoordinator.workerEpoch = origEpoch;
            SharedCoordinator.ready = origReady;
            SharedCoordinator.snapshotsLoaded = origSnapshotsLoaded;
            ActivationPlacement.resolve = origPlacement;
            ColdSimulationOwner.handoffToMain = origHandoff;
            BotManager.loadAndSpawnBot = origSpawn;
        }
    }

    // 7. Real caller integration: RaidSupplyPreparation.fenced partial failure + duplicate ID handling.
    {
        const { c, setNextFenceFailure } = makeCoordinator();
        const fB = await c.fenceBot(idB, 200);
        assert.equal(fB.ok, true);
        const prep = new RaidSupplyPreparation({
            life: { cachedState: id => (id === idA ? LifeState.cachedState(idA) : id === idB ? LifeState.cachedState(idB) : null) },
            coordinator: c
        });
        // Duplicate idA followed by failing idB: BOTH idA leases must be released, and Caller B's fence on idB must survive!
        const origFence = c.fenceBot.bind(c);
        c.fenceBot = async id => {
            if (id === idB) setNextFenceFailure('fault');
            return origFence(id, 200);
        };
        const result = await prep.fenced([idA, idA, idB], async () => 'should_not_run');
        assert.equal(result, null);
        assert.equal(c.fencedBots.has(idA), false, 'all partially acquired leases (including duplicate IDs) must be released');
        assert.equal(c.fenceCount(idA), 0);
        assert.equal(c.fencedBots.has(idB), true, 'Caller B fence on bot B must survive failed RaidSupplyPreparation fence');
        assert.equal(c.fenceCount(idB), 1);
        c.releaseFence(idB, LifeState.cachedState(idB), fB);
        assert.equal(c.fencedBots.has(idB), false);
    }

    // 8. Coordinator stop() cleanly clears all active fences and deferred resyncs without leaks.
    {
        const { c } = makeCoordinator();
        await c.fenceBot(idA, 200);
        await c.fenceBot(idA, 200);
        await c.fenceBot(idB, 200);
        c.markDirty(LifeState.cachedState(idA), { critical: true });
        assert.equal(c.fencedBots.size, 2);
        assert.equal(c.deferredColdResync.size, 1);
        c.started = true;
        c.competitionActions.stop = async () => {};
        await c.stop();
        assert.equal(c.fencedBots.size, 0, 'stop() must clear fencedBots');
        assert.equal(c.fenceLeases.size, 0, 'stop() must clear fenceLeases');
        assert.equal(c.deferredColdResync.size, 0, 'stop() must clear deferredColdResync');
        assert.equal(c.isFenced(idA), false);
        assert.equal(c.fenceCount(idA), 0);

        const { c: c2 } = makeCoordinator();
        await c2.fenceBot(idA, 200);
        assert.equal(c2.fencedBots.size, 1);
        await c2.stop();
        assert.equal(c2.fencedBots.size, 0, 'stop() when not started must also clear fences');
        assert.equal(c2.fenceLeases.size, 0);
    }

    // 9. Backward compatibility with manual fencedBots.add(id) + untyped release (including explicit null options).
    {
        const { c } = makeCoordinator();
        c.fencedBots.add(idA);
        assert.equal(c.isFenced(idA), true);
        c.releaseFence(idA);
        assert.equal(c.fencedBots.has(idA), false);
        assert.equal(c.isFenced(idA), false);

        c.fencedBots.add(idA);
        c.releaseFence(idA, null, null);
        assert.equal(c.fencedBots.has(idA), false, 'releaseFence(id, null, null) must match untyped release for manual fencedBots');
    }

    // 10. handleCommandRequest rejection while Caller B holds fence + worker_not_ready + fence_send_failed rollback.
    {
        const { c, sent, lifecycleCalls } = makeCoordinator();
        const fA = await c.fenceBot(idA, 200);
        const fB = await c.fenceBot(idA, 200);
        c.releaseFence(idA, LifeState.cachedState(idA), fA);
        const latestA = LifeState.cachedState(idA) || stateA;
        const { request } = makeIdentity(latestA, 99);
        const ackBefore = sent.filter(m => m.type === 'command_ack').length;
        c.handleCommandRequest(Protocol.envelope('command_request', c.workerEpoch, { requests: [request] }), c.worker, c.workerEpoch);
        await c.commandTail;
        const acks = sent.filter(m => m.type === 'command_ack').slice(ackBefore);
        assert.equal(acks.length, 1);
        assert.equal(acks[0].payload.results[0].ok, false);
        assert.equal(acks[0].payload.results[0].reason, 'hot_handoff_fenced', 'handleCommandRequest must reject while Caller B holds fence');
        assert.equal(lifecycleCalls.length, 0);

        c.ready = false;
        const fC = await c.fenceBot(idA, 200);
        assert.equal(fC.ok, true);
        assert.equal(fC.reason, 'worker_not_ready');
        assert.equal(fC.fenceToken, null);
        c.releaseFence(idA, latestA, fC);
        assert.equal(c.fencedBots.has(idA), true, 'worker_not_ready release must not drop Caller B fence');
        c.ready = true;

        const origPost = c.post.bind(c);
        c.post = (type, ...rest) => (type === 'fence' ? null : origPost(type, ...rest));
        const fD = await c.fenceBot(idA, 200);
        c.post = origPost;
        assert.equal(fD.ok, false);
        assert.equal(fD.reason, 'fence_send_failed');
        assert.equal(fD.fenceToken, null);
        assert.equal(c.fenceCount(idA), 1, 'fence_send_failed must roll back its own fence without touching Caller B');

        c.releaseFence(idA, latestA, fB);
        assert.equal(c.isFenced(idA), false);
    }

    console.log('test_cold_fence_refcount: PASS');
})().catch(error => {
    console.error(error);
    process.exitCode = 1;
}).finally(async () => {
    await Database.close();
    if (tempDir) fs.rmSync(tempDir, { recursive: true, force: true });
});
