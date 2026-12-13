'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
require('./helpers/databaseIsolation');
const fixture = require('./helpers/isolatedSocialDatabase')('upsert-zombie-meeting');
require('../src/Global');
fixture.assertConfigured(options.default);
const { ColdSimulationKernel } = require('../src/GameServer/Bot/Population/ColdSimulationKernel');
const Codec = require('../src/GameServer/AfkTrade/TradeMeetingCodec');
const Database = invoke('Database');
const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const Kernel = invoke('GameServer/Bot/Population/ColdSimulationKernel');
const state = { characterId: 1, phase: 'hot', activity: 'shopping', updatedAt: 1000, nearSeq: 1,
    timing: { lastResolvedAt: 1000, nextResolveAt: 2000 },
    stats: { playedHours: 174, coldCombat: { capturedAt: 1000, cpAt: 1000, cp: 500 } },
    raise: { seq: 1, names: [{ name: 'goal_failed', seq: 1 }] },
    inventory: { 57: { amount: 1000 } },
    simulation: { revision: 1 } };
const party = { phase: 'hot', revision: 1, hotAt: 0,
    sequence: 1, needRevision: 1, route: { fee: 0, scroll: false, method: 'walk', durationMs: 0 } };
const request = { token: 'refresh-test', actorA: 1, actorB: 2, seqA: 1, seqB: 1, town: 'Giran',
    point: { locX: 1, locY: 2, locZ: 3 }, parties: [party, { ...party }],
    lines: [{ payer: 0, itemId: 3, selfId: 1867, count: 1, price: 10 }] };
const messages = [], kernel = new ColdSimulationKernel({ resolveSolo: () => { throw Error('unexpected combat'); }, now: () => 1000, emit: (type, payload) => { messages.push({ type, payload }); return true; } });
let finish;
kernel.prepareMeeting = () => new Promise(resolve => { finish = resolve; });
kernel.meetingResultPages = result => Codec.pages(result);
const frames = Codec.pages(request);
const admit = () => { for (const frame of frames) assert(kernel.receiveMeetingPage({ kind: 'meeting', characterId: 1, commandId: request.token, frame })); };
(async () => {
    kernel.upsert({ state }); admit();
    const original = kernel.states.get(1).state;
    kernel.upsert({ state: structuredClone(state) });
    assert.equal(kernel.states.get(1).state, original, 'identical native refresh must keep the active computation source');
    const settled = structuredClone(state);
    delete settled.raise;
    const refreshed = { ...settled, updatedAt: 1100, nearSeq: 2,
        stats: { lastReason: 'near_post', playedHours: 174 + 100 / 3600000,
            coldCombat: { capturedAt: 1100, cpAt: 1100, cp: 500 } } };
    const expectedStats = structuredClone(refreshed.stats);
    kernel.upsert({ state: refreshed });
    assert.equal(kernel.states.get(1).state.nearSeq, 2, 'the newer post remains canonical');
    assert.deepEqual(kernel.states.get(1).state.stats, expectedStats, 'the new clocks stay on the canonical snapshot');
    assert.equal(kernel.commandStartedAt.get(1)?.state, kernel.states.get(1).state,
        'metadata refresh and an acknowledged raise keep and rebase the preparation');
    assert.equal(kernel.upsert({ state: { ...state, inventory: {} } }), false, 'a late older near post is still fenced out');
    finish(request); await new Promise(resolve => setImmediate(resolve));
    assert(messages.some(message => message.type === 'command_request'));
    for (const frame of frames) kernel.completeMeetingPage({ kind: 'meeting', characterId: 1, commandId: request.token, pageIndex: frame[2], ok: true });
    assert(!kernel.commandStartedAt.has(1));
    for (const [label, patch, path] of [
        ['physical stock at the same revision', { inventory: { 57: { amount: 999 } } }, 'inventory.57.amount'],
        ['current CP', { stats: { ...refreshed.stats, coldCombat: { ...refreshed.stats.coldCombat, cp: 499 } } }, 'stats.coldCombat.cp'],
        ['decision state', { stats: { ...refreshed.stats, decisionSeq: 1, coldCombat: { ...refreshed.stats.coldCombat, cp: 499 } } }, 'stats.decisionSeq'],
        ['ownership revision', { simulation: { revision: 2 } }, 'simulation.revision']
    ]) {
        admit();
        const firstMessage = messages.length;
        kernel.upsert({ state: { ...kernel.states.get(1).state, ...patch } });
        assert(!kernel.commandStartedAt.has(1), `changed ${label} must still cancel`);
        finish(request); await new Promise(resolve => setImmediate(resolve));
        const emitted = messages.slice(firstMessage);
        const refusal = emitted.find(message => message.type === 'command_ack')?.payload.results[0];
        assert.equal(refusal?.reason, 'trade_meeting_owner_changed');
        assert.deepEqual(refusal.ownerChange, { paths: [path], postReason: 'near_post' });
        assert(!emitted.some(message => message.type === 'command_request'), 'a cancelled preparation cannot send approval');
    }
    console.log('PASS bookkeeping refresh rebases preparation; old posts are fenced and stock, CP and revision changes cancel');

    try {
        await Database.init();
        await LifeState.init();
        const id = 980352;
        const now = Date.now();
        await Database.execute(['INSERT INTO accounts(username, password) VALUES (?, ?)', ['bot_headless_352', 'pw']]);
        await Database.execute([
            `INSERT INTO characters(id, username, name, classId, race, level, maxHp, maxMp, hp, mp, sex, face, hair, hairColor, locX, locY, locZ)
             VALUES (?, ?, ?, 1, 0, 60, 2000, 1000, 2000, 1000, 0, 0, 0, 0, 83396, 147904, -3404)`,
            [id, 'bot_headless_352', 'headless-char-352']
        ]);

        const meetingMarker = [3907, 1, 'Giran', 83396, 147904, -3404];
        const initial = await LifeState.upsertState({
            characterId: id,
            accountName: 'bot_headless_352',
            name: 'headless-char-352',
            level: 60,
            phase: 'cold',
            activity: 'shopping',
            loc: { locX: 83396, locY: 147904, locZ: -3404 },
            vitals: { hp: 2000, maxHp: 2000, mp: 1000, maxMp: 1000 },
            stats: {
                tradeMeeting: meetingMarker,
                partyMeeting: 3907,
                clanPartyObjective: { clanId: 6000001, clanGoalKey: 'goal-1', status: 'open' }
            }
        }, 'seed');
        assert.deepStrictEqual(initial.stats.tradeMeeting, meetingMarker, 'baseline: active meeting marker persisted');
        assert.strictEqual(initial.stats.partyMeeting, 3907, 'baseline: active partyMeeting marker persisted');
        assert.strictEqual(Kernel.lifecycleKind(initial), 'event_driven', 'baseline: active meeting is event_driven');

        // Positive control: while meeting 3907 is still active in cache, clearing clanPartyObjective keeps tradeMeeting intact.
        const activeClear = await LifeState.upsertState({
            ...initial,
            stats: { ...initial.stats, clanPartyObjective: undefined }
        }, 'clan_equipment_party_clear');
        assert.deepStrictEqual(activeClear.stats.tradeMeeting, meetingMarker, 'positive control: still-active meeting marker is preserved');
        assert.strictEqual(activeClear.stats.partyMeeting, 3907, 'positive control: still-active partyMeeting marker is preserved');

        // Re-attach clanPartyObjective, capture a stale snapshot (as ClanEquipmentService.findByCharacterId does before an await).
        const staleSnapshot = await LifeState.upsertState({
            ...activeClear,
            stats: {
                ...activeClear.stats,
                clanPartyObjective: { clanId: 6000001, clanGoalKey: 'goal-2', status: 'open' }
            }
        }, 'clan_equipment_party_assign');
        assert.deepStrictEqual(staleSnapshot.stats.tradeMeeting, meetingMarker);
        assert.strictEqual(staleSnapshot.stats.partyMeeting, 3907);

        // Meanwhile, TradeMeeting.terminal(3907) settles the meeting and commits stats.tradeMeeting = null / partyMeeting = null via acceptLifecycleRow.
        const settledRow = (await Database.execute(['SELECT * FROM bot_life_state WHERE characterId = ?', [id]]))[0];
        const settledStats = JSON.parse(settledRow.statsJson);
        settledStats.tradeMeeting = null;
        settledStats.partyMeeting = null;
        settledRow.statsJson = JSON.stringify(settledStats);
        settledRow.simulationRevision = Number(settledRow.simulationRevision || 0) + 1;
        settledRow.updatedAt = now + 5000;
        await Database.execute([
            'UPDATE bot_life_state SET statsJson = ?, simulationRevision = ?, updatedAt = ? WHERE characterId = ?',
            [settledRow.statsJson, settledRow.simulationRevision, settledRow.updatedAt, id]
        ]);
        LifeState.acceptLifecycleRow(settledRow);
        assert.strictEqual(LifeState.cachedState(id).stats.tradeMeeting, null, 'meeting 3907 settled and cleared in authoritative cache');
        assert.strictEqual(LifeState.cachedState(id).stats.partyMeeting, null, 'partyMeeting 3907 settled and cleared in authoritative cache');
        assert.notStrictEqual(Kernel.lifecycleKind(LifeState.cachedState(id)), 'event_driven', 'settled bot leaves event_driven hold');

        // Forward race: stale ClanEquipmentService clear writes back staleSnapshot (still carrying tradeMeeting=[3907,1,...] and partyMeeting=3907).
        const clearedStats = { ...staleSnapshot.stats };
        delete clearedStats.clanPartyObjective;
        const afterStaleClear = await LifeState.upsertState({ ...staleSnapshot, stats: clearedStats }, 'clan_equipment_party_clear');

        assert.strictEqual(
            afterStaleClear.stats.tradeMeeting ?? null,
            null,
            `Stale upsertState must NOT resurrect settled tradeMeeting marker [3907,...], got ${JSON.stringify(afterStaleClear.stats.tradeMeeting)}`
        );
        assert.strictEqual(
            afterStaleClear.stats.partyMeeting ?? null,
            null,
            `Stale upsertState must NOT resurrect settled partyMeeting marker 3907, got ${JSON.stringify(afterStaleClear.stats.partyMeeting)}`
        );
        assert.notStrictEqual(
            Kernel.lifecycleKind(afterStaleClear),
            'event_driven',
            'Settled bot must NOT be re-frozen in event_driven lifecycleKind after stale upsertState'
        );

        // Reverse race: stale snapshot with tradeMeeting=null / no partyMeeting must NOT clobber a newly accepted meeting in cached/DB.
        const staleNoMeeting = LifeState.cachedState(id);
        const acceptedMarker = [3908, 1, 'Giran', 83396, 147904, -3404];
        const acceptedRow = (await Database.execute(['SELECT * FROM bot_life_state WHERE characterId = ?', [id]]))[0];
        const acceptedStats = JSON.parse(acceptedRow.statsJson);
        acceptedStats.tradeMeeting = acceptedMarker;
        acceptedStats.partyMeeting = 3908;
        acceptedRow.statsJson = JSON.stringify(acceptedStats);
        acceptedRow.simulationRevision = Number(acceptedRow.simulationRevision || 0) + 1;
        acceptedRow.updatedAt = now + 10000;
        await Database.execute([
            'UPDATE bot_life_state SET statsJson = ?, simulationRevision = ?, updatedAt = ? WHERE characterId = ?',
            [acceptedRow.statsJson, acceptedRow.simulationRevision, acceptedRow.updatedAt, id]
        ]);
        LifeState.acceptLifecycleRow(acceptedRow);
        assert.deepStrictEqual(LifeState.cachedState(id).stats.tradeMeeting, acceptedMarker, 'new meeting 3908 active in authoritative cache');
        assert.strictEqual(LifeState.cachedState(id).stats.partyMeeting, 3908, 'new partyMeeting 3908 active in authoritative cache');

        const afterStaleNullWrite = await LifeState.upsertState({
            ...staleNoMeeting,
            stats: { ...staleNoMeeting.stats, tradeMeeting: null, clanPartyObjective: { clanId: 6000001, clanGoalKey: 'goal-3', status: 'open' } }
        }, 'clan_equipment_party_objective');
        assert.deepStrictEqual(
            afterStaleNullWrite.stats.tradeMeeting,
            acceptedMarker,
            'Stale upsertState carrying tradeMeeting=null must NOT clobber newly accepted tradeMeeting'
        );
        assert.strictEqual(
            afterStaleNullWrite.stats.partyMeeting,
            3908,
            'Stale upsertState omitting partyMeeting must NOT clobber newly accepted partyMeeting'
        );
        assert.strictEqual(Kernel.lifecycleKind(afterStaleNullWrite), 'event_driven', 'newly accepted meeting stays event_driven');

        // Queued SQL race: DB settled meeting 3908 before save() executed, even before acceptLifecycleRow updated JS cache.
        const preSqlRaceSnapshot = LifeState.cachedState(id);
        const dbSettledRow = (await Database.execute(['SELECT * FROM bot_life_state WHERE characterId = ?', [id]]))[0];
        const dbSettledStats = JSON.parse(dbSettledRow.statsJson);
        delete dbSettledStats.tradeMeeting;
        delete dbSettledStats.partyMeeting;
        await Database.execute([
            'UPDATE bot_life_state SET statsJson = ?, simulationRevision = simulationRevision + 1, updatedAt = ? WHERE characterId = ?',
            [JSON.stringify(dbSettledStats), now + 15000, id]
        ]);
        // Intentionally do NOT call acceptLifecycleRow yet so JS cache still carries acceptedMarker!
        const afterSqlRace = await LifeState.upsertState({
            ...preSqlRaceSnapshot,
            stats: { ...preSqlRaceSnapshot.stats, clanPartyObjective: undefined }
        }, 'clan_equipment_party_clear');
        assert.strictEqual(afterSqlRace.stats.tradeMeeting ?? null, null,
            'SQL revision fence must prevent resurrecting DB-settled tradeMeeting even before acceptLifecycleRow runs');
        assert.strictEqual(afterSqlRace.stats.partyMeeting ?? null, null,
            'SQL revision fence must prevent resurrecting DB-settled partyMeeting even before acceptLifecycleRow runs');

        // Reverse queued SQL race: DB accepted meeting 3908 (non-null JSON array tradeMeeting + partyMeeting)
        // at simulationRevision + 1 before save() executed, even before acceptLifecycleRow updated JS cache.
        const preReverseSqlRaceSnapshot = LifeState.cachedState(id);
        const dbAcceptedRow = (await Database.execute(['SELECT * FROM bot_life_state WHERE characterId = ?', [id]]))[0];
        const dbAcceptedStats = JSON.parse(dbAcceptedRow.statsJson);
        dbAcceptedStats.tradeMeeting = acceptedMarker;
        dbAcceptedStats.partyMeeting = 3908;
        await Database.execute([
            'UPDATE bot_life_state SET statsJson = ?, simulationRevision = simulationRevision + 1, updatedAt = ? WHERE characterId = ?',
            [JSON.stringify(dbAcceptedStats), now + 17500, id]
        ]);
        // Intentionally do NOT call acceptLifecycleRow yet so JS cache still carries no meeting!
        const afterReverseSqlRace = await LifeState.upsertState({
            ...preReverseSqlRaceSnapshot,
            stats: { ...preReverseSqlRaceSnapshot.stats, tradeMeeting: null, clanPartyObjective: { clanId: 6000001, clanGoalKey: 'goal-4', status: 'open' } }
        }, 'clan_equipment_party_objective');
        assert.strictEqual(Array.isArray(afterReverseSqlRace.stats.tradeMeeting), true,
            'SQL revision fence must preserve tradeMeeting as a JSON array (not stringified)');
        assert.deepStrictEqual(afterReverseSqlRace.stats.tradeMeeting, acceptedMarker,
            'SQL revision fence must preserve DB-accepted tradeMeeting even before acceptLifecycleRow runs');
        assert.strictEqual(afterReverseSqlRace.stats.partyMeeting, 3908,
            'SQL revision fence must preserve DB-accepted partyMeeting even before acceptLifecycleRow runs');
        const persistedReverseStats = JSON.parse(
            (await Database.execute(['SELECT statsJson FROM bot_life_state WHERE characterId = ?', [id]]))[0].statsJson
        );
        assert.strictEqual(Array.isArray(persistedReverseStats.tradeMeeting), true,
            'SQLite row must retain tradeMeeting as a JSON array');
        assert.deepStrictEqual(persistedReverseStats.tradeMeeting, acceptedMarker,
            'SQLite row must retain DB-accepted tradeMeeting after stale upsertState');
        assert.strictEqual(persistedReverseStats.partyMeeting, 3908,
            'SQLite row must retain DB-accepted partyMeeting after stale upsertState');

        // Post-save cache race: if a newer acceptLifecycleRow commits during post-save updateCharacterLocation,
        // upsertState must NOT rewind cache back to the older snapshot/meeting.
        const currentBeforeHook = LifeState.cachedState(id);
        const origUpdateLocation = Database.updateCharacterLocation;
        const newerMarker = [3909, 1, 'Giran', 83396, 147904, -3404];
        try {
            let injected = false;
            Database.updateCharacterLocation = async (...args) => {
                const res = await origUpdateLocation.apply(Database, args);
                if (!injected) {
                    injected = true;
                    const rowAfterSave = (await Database.execute(['SELECT * FROM bot_life_state WHERE characterId = ?', [id]]))[0];
                    const nextStats = JSON.parse(rowAfterSave.statsJson);
                    nextStats.tradeMeeting = newerMarker;
                    nextStats.partyMeeting = 3909;
                    rowAfterSave.statsJson = JSON.stringify(nextStats);
                    rowAfterSave.simulationRevision = Number(rowAfterSave.simulationRevision || 0) + 1;
                    rowAfterSave.updatedAt = now + 20000;
                    await Database.execute([
                        'UPDATE bot_life_state SET statsJson = ?, simulationRevision = ?, updatedAt = ? WHERE characterId = ?',
                        [rowAfterSave.statsJson, rowAfterSave.simulationRevision, rowAfterSave.updatedAt, id]
                    ]);
                    LifeState.acceptLifecycleRow(rowAfterSave);
                }
                return res;
            };
            const raced = await LifeState.upsertState({
                ...currentBeforeHook,
                stats: { ...currentBeforeHook.stats, lastReason: 'concurrent_non_meeting' }
            }, 'concurrent_non_meeting');
            assert.deepStrictEqual(raced.stats.tradeMeeting, newerMarker,
                'upsertState post-save publication must not rewind a newer acceptLifecycleRow tradeMeeting');
            assert.deepStrictEqual(LifeState.cachedState(id).stats.tradeMeeting, newerMarker,
                'cache must retain the newer tradeMeeting after post-save race');
            assert.strictEqual(LifeState.cachedState(id).stats.partyMeeting, 3909,
                'cache must retain the newer partyMeeting after post-save race');
        } finally {
            Database.updateCharacterLocation = origUpdateLocation;
        }

        // Same-revision fixture write control: explicit test fixture mutation at current revision still succeeds.
        const currentAtRev = LifeState.cachedState(id);
        const fixtureCleared = await LifeState.upsertState({
            ...currentAtRev,
            stats: { ...currentAtRev.stats, tradeMeeting: null, partyMeeting: null }
        }, 'meeting_cleared_fixture');
        assert.strictEqual(fixtureCleared.stats.tradeMeeting ?? null, null,
            'same-revision explicit fixture write can still clear tradeMeeting');
        assert.strictEqual(fixtureCleared.stats.partyMeeting ?? null, null,
            'same-revision explicit fixture write can still clear partyMeeting');

        console.log('PASS: BotLifeState.upsertState preserves authoritative tradeMeeting and partyMeeting across JS, SQL, and post-save races');
    } finally {
        await Database.close();
        fs.rmSync(fixture.directory, { recursive: true, force: true });
    }
})().catch(error => { console.error(error); process.exitCode = 1; });
