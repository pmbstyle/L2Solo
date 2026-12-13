'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const crypto = require('node:crypto');

require('./helpers/databaseIsolation');

const dir = path.join(os.tmpdir(), `l2-hot-party-cooldown-notify-${crypto.randomUUID()}`);
fs.mkdirSync(dir, { recursive: true });
const databasePath = path.join(dir, 'test.sqlite');
const historyPath = path.join(dir, 'history.sqlite');
const fixtureConfig = path.join(dir, 'fixture.ini');
const defaultConfig = fs.readFileSync(path.resolve('config/default.ini'), 'utf8');
const laterSections = defaultConfig.indexOf('[AuthServer]');
assert(laterSections > 0);
fs.writeFileSync(
    fixtureConfig,
    `[Database]\npath = ${databasePath}\nhistoryPath = ${historyPath}\n\n${defaultConfig.slice(laterSections)}`
);
process.env.L2NODE_CONFIG_FILE = fixtureConfig;
delete process.env.L2NODE_SHARED_CONFIG_FILE;

require('../src/Global');
assert.equal(options.default.Database.path, databasePath);
assert.equal(options.default.Database.historyPath, historyPath);

const Database = invoke('Database');
const Life = invoke('GameServer/Bot/Population/BotLifeState');
const Parties = invoke('GameServer/Bot/Population/BackgroundPartyState');
const Coordinator = invoke('GameServer/Bot/Population/ColdSimulationCoordinator');
const Lifecycle = invoke('GameServer/Bot/Population/HotPartyLifecycle');
const Protocol = require('../src/GameServer/Bot/Population/ColdSimulationProtocol');
const Manager = invoke('GameServer/Bot/BotManager');
const World = invoke('GameServer/World/World');
const AI = invoke('GameServer/Bot/BotAI');
const Placement = invoke('GameServer/Bot/Population/ActivationPlacement');
const Tactics = invoke('GameServer/Bot/AI/BotPvpTactics');
const Population = invoke('GameServer/Bot/Population/PopulationService');
const ClanEquipment = invoke('GameServer/Clan/ClanEquipmentService');
const RaidIndex = invoke('GameServer/World/RaidEntityIndex');
const Response = invoke('GameServer/Network/Response');

const at = Date.now();
const saved = [];
function replace(object, key, value) {
    const previous = object[key];
    saved.push(() => { object[key] = previous; });
    object[key] = value;
}

async function flushTicks() {
    for (let i = 0; i < 8; i++) await new Promise(resolve => setImmediate(resolve));
}

function publishedColdStates(sentMessages, startIndex) {
    const states = [];
    for (const message of sentMessages.slice(startIndex)) {
        if (message.type !== 'snapshot_page') continue;
        for (const row of message.payload?.rows || []) {
            if (row?.state?.phase === 'cold') states.push(row.state);
        }
    }
    return states;
}

function publishedColdIds(sentMessages, startIndex) {
    return publishedColdStates(sentMessages, startIndex).map(state => Number(state.characterId));
}

function fakeSession(state, data) {
    let hp = 85;
    let mp = 75;
    let dead = false;
    const actor = {
        fetchId: () => state.characterId,
        fetchName: () => state.name,
        fetchLocX: () => data.locX,
        fetchLocY: () => data.locY,
        fetchLocZ: () => data.locZ,
        isDead: () => dead,
        fetchIsOnline: () => true,
        fetchLevel: () => state.level,
        fetchHp: () => hp,
        fetchMaxHp: () => 100,
        setHp: value => { hp = value; },
        fetchMp: () => mp,
        fetchMaxMp: () => 100,
        setMp: value => { mp = value; },
        fetchClanId: () => 0,
        state: { fetchDead: () => dead, setDead: value => { dead = value; } },
        destructor() { this.destroyed = true; },
        automation: { replenishVitals() {}, stopReplenish() {} }
    };
    const session = {
        actor,
        accountId: state.accountName,
        coldLifeState: state,
        populationStaging: true,
        spawnData: data,
        fetchAccountId() { return this.accountId; },
        plan: 'hunting',
        dataSendToOthers() {}
    };
    actor.session = session;
    return session;
}

async function createParty(partyId, ids, extraStats = {}) {
    const prepared = Parties.prepareCommit({
        partyId,
        leaderId: ids[0],
        memberIds: ids,
        spotId: 'test',
        status: 'active',
        startedAt: at,
        nextResolveAt: at + 1000,
        stats: {
            objective: { npcId: 10, ...(extraStats.objective || {}) },
            ...extraStats
        }
    });
    const assigned = ids.map((memberId, index) => Life.preparePartyAssignment(
        Life.cachedState(memberId),
        prepared.row.partyId,
        index ? 'mage' : 'tank',
        ids[0],
        at + 1000
    ));
    const formed = await Database.commitBackgroundPartyMembership({ party: prepared.row, members: assigned });
    assert.equal(formed.ok, true);
    Life.acceptPartyAssignments(assigned, formed.lifeRows);
    return Parties.acceptRow(formed.partyRow);
}

async function activateParty(partyId, ids, extraStats = {}) {
    const party = await createParty(partyId, ids, extraStats);
    const activated = await Lifecycle.activate(party.partyId);
    assert.equal(activated.ok, true, JSON.stringify(activated));
    assert.equal(Parties.find(party.partyId)?.status, 'hot');
    assert.equal(World.user.sessions.length, ids.length);
    for (const memberId of ids) {
        assert.equal(Coordinator.isFenced(memberId), false, `activation must release fence for ${memberId}`);
        assert.equal(Coordinator.fenceCount(memberId), 0, `activation must leave zero fence leases for ${memberId}`);
    }
    return party;
}

async function run() {
    Database.init();
    for (let memberId = 1; memberId <= 36; memberId++) {
        await Database.execute(['INSERT INTO accounts(username,password) VALUES (?,?)', [`headless_${memberId}`, 'test']]);
        await Database.execute([`INSERT INTO characters(id,username,name,classId,race,maxHp,maxMp,sex,face,hair,hairColor,locX,locY,locZ)
            VALUES (?,?,?,0,0,100,100,0,0,0,0,0,0,0)`, [memberId, `headless_${memberId}`, `headless_char${memberId}`]]);
        await Database.execute([`INSERT INTO bot_life_state(characterId,accountName,characterName,phase,activity,spotId,hp,maxHp,mp,maxMp,level,
            nextResolveAt,lastResolvedAt,updatedAt,statsJson) VALUES (?,?,?,'cold','hunting','test',100,100,100,100,20,?,?,?,?)`,
        [memberId, `headless_${memberId}`, `headless_char${memberId}`, at + 1000, at - 60000, at, JSON.stringify({ role: 'mage' })]]);
    }
    await Life.init();
    await Parties.init();

    const sent = [];
    replace(Coordinator, 'workerEpoch', 'hot-party-cooldown-notify-test');
    replace(Coordinator, 'ready', true);
    replace(Coordinator, 'snapshotsLoaded', true);
    replace(Coordinator, 'worker', {
        terminate: async () => {},
        postMessage(message) {
            sent.push(message);
            if (message.type === 'fence') {
                setImmediate(() => Coordinator.onMessage(
                    Protocol.envelope('fence_ack', message.workerEpoch, { characterId: message.payload.characterId, proposal: null }, message.msgId),
                    Coordinator.worker,
                    Coordinator.workerEpoch
                ));
            }
        }
    });

    const notifyCalls = [];
    let notifyInterceptor = null;
    const realNotifyState = Coordinator.notifyState.bind(Coordinator);
    replace(Coordinator, 'notifyState', (state, opts) => {
        notifyCalls.push({ state, opts });
        if (notifyInterceptor) notifyInterceptor(state, opts);
        return realNotifyState(state, opts);
    });

    replace(World, 'user', { sessions: [] });
    replace(Manager, 'sessions', []);
    replace(World, 'fetchVisibleRealPlayers', () => []);
    replace(World, 'fetchNpcsInRadius', () => []);
    replace(Population, 'realPlayerSessions', () => []);
    replace(Placement, 'resolve', state => ({ loc: { ...state.loc }, spot: { id: state.spotId } }));
    replace(AI, 'stop', session => { session.aiActive = false; });
    replace(AI, 'init', session => { session.aiActive = true; });
    replace(Tactics, 'stop', () => {});
    replace(Response, 'charInfo', () => Buffer.alloc(0));
    replace(Response, 'relationChanged', () => Buffer.alloc(0));
    replace(RaidIndex, 'bossByTemplateId', () => null);
    replace(Life, 'partySessionSnapshot', (session, state, phase) => ({
        ...state,
        phase,
        vitals: { hp: session.actor.fetchHp(), maxHp: 100, mp: session.actor.fetchMp(), maxMp: 100 }
    }));
    replace(Manager, 'loadAndSpawnBot', async (_account, data) => fakeSession(data.coldLifeState, data));

    // 1. Normal success path calls notifyState exactly once per committed state and flushes cold states.
    {
        const ids = [1, 2, 3];
        const party = await activateParty('headless-party-normal', ids);
        notifyCalls.length = 0;
        const sentStart = sent.length;

        const cooled = await Lifecycle.cooldown(party.partyId, 'policy', { ignoreVisibility: true });
        assert.equal(cooled.ok, true, JSON.stringify(cooled));
        assert.equal(World.user.sessions.length, 0);
        assert.equal(Manager.sessions.length, 0);
        assert.equal(Lifecycle.pending.size, 0);
        assert.deepEqual(notifyCalls.map(call => call.state.characterId).sort((a, b) => a - b), ids,
            'normal cooldown must call notifyState exactly once per member');
        assert(notifyCalls.every(call => call.state.phase === 'cold' && call.opts?.releaseFence === false));
        await flushTicks();
        const published = new Set(publishedColdIds(sent, sentStart));
        assert(ids.every(memberId => published.has(memberId)), 'worker must receive cold snapshot for every member');
        assert(ids.every(memberId => !Coordinator.isFenced(memberId) && Coordinator.fenceCount(memberId) === 0));
    }

    // 2. Normal failed-raid cooldown dissolves, clears party, and calls notifyState exactly once with cleared states.
    {
        const ids = [4, 5, 6];
        const party = await activateParty('headless-party-raid-ok', ids, {
            objective: { sourceKind: 'raid', raidBoss: true, raidBossTemplateId: 10131, npcId: 10131 },
            raidEncounter: { status: 'failed', bossTemplateId: 10131, hp: 500, maxHp: 1000, revision: 2 }
        });
        let recordedPartyId = null;
        const origRecordRaidFailure = ClanEquipment.recordRaidFailure;
        ClanEquipment.recordRaidFailure = async (dissolved) => { recordedPartyId = dissolved.partyId; };
        notifyCalls.length = 0;
        const sentStart = sent.length;
        try {
            const cooled = await Lifecycle.cooldown(party.partyId, 'raid_failed', { ignoreVisibility: true });
            assert.equal(cooled.ok, true, JSON.stringify(cooled));
            assert.equal(recordedPartyId, party.partyId);
            assert.equal(Parties.find(party.partyId), null);
            assert.equal(Lifecycle.pending.size, 0);
            assert.deepEqual(notifyCalls.map(call => call.state.characterId).sort((a, b) => a - b), ids,
                'failed-raid cooldown must notify each member exactly once');
            assert(notifyCalls.every(call => call.state.phase === 'cold' && call.state.party?.partyId === null),
                'failed-raid cooldown must pass post-clearParty cold states to notifyState');
            await flushTicks();
            const published = new Set(publishedColdIds(sent, sentStart));
            assert(ids.every(memberId => published.has(memberId)));
        } finally {
            ClanEquipment.recordRaidFailure = origRecordRaidFailure;
        }
    }

    // 3. Post-commit failure in Parties.createOrUpdate still notifies all committed cold states.
    {
        const ids = [7, 8, 9];
        const party = await activateParty('headless-party-dissolve-throw', ids, {
            objective: { sourceKind: 'raid', raidBoss: true, raidBossTemplateId: 10132, npcId: 10132 },
            raidEncounter: { status: 'failed', bossTemplateId: 10132, hp: 500, maxHp: 1000, revision: 2 }
        });
        const origCreateOrUpdate = Parties.createOrUpdate;
        Parties.createOrUpdate = async () => { throw new Error('synthetic_dissolve_failure'); };
        notifyCalls.length = 0;
        const sentStart = sent.length;
        try {
            const cooled = await Lifecycle.cooldown(party.partyId, 'raid_failed', { ignoreVisibility: true });
            assert.equal(cooled.ok, false);
            assert.equal(cooled.reason, 'synthetic_dissolve_failure');
            assert.equal(World.user.sessions.length, 0, 'sessions were already discarded after cold commit');
            assert.equal(Manager.sessions.length, 0);
            assert.equal(Lifecycle.pending.size, 0, 'pending lock must clear after post-commit throw');
            assert.deepEqual(notifyCalls.map(call => call.state.characterId).sort((a, b) => a - b), ids,
                'Parties.createOrUpdate throw must still notify every committed member once');
            assert(notifyCalls.every(call => call.state.phase === 'cold' && call.opts?.releaseFence === false));
            await flushTicks();
            const published = new Set(publishedColdIds(sent, sentStart));
            assert(ids.every(memberId => published.has(memberId)),
                'worker must still receive cold snapshots after Parties.createOrUpdate throws');
            assert(ids.every(memberId => !Coordinator.isFenced(memberId) && Coordinator.fenceCount(memberId) === 0));
        } finally {
            Parties.createOrUpdate = origCreateOrUpdate;
        }
    }

    // 4. Post-commit failure in ClanEquipmentService.recordRaidFailure still clears dissolved party membership and notifies cleared cold states.
    {
        const ids = [10, 11, 12];
        const party = await activateParty('headless-party-record-throw', ids, {
            objective: { sourceKind: 'raid', raidBoss: true, raidBossTemplateId: 10133, npcId: 10133 },
            raidEncounter: { status: 'failed', bossTemplateId: 10133, hp: 500, maxHp: 1000, revision: 2 }
        });
        const origRecordRaidFailure = ClanEquipment.recordRaidFailure;
        ClanEquipment.recordRaidFailure = async () => { throw new Error('synthetic_record_raid_failure'); };
        notifyCalls.length = 0;
        const sentStart = sent.length;
        try {
            const cooled = await Lifecycle.cooldown(party.partyId, 'raid_failed', { ignoreVisibility: true });
            assert.equal(cooled.ok, false);
            assert.equal(cooled.reason, 'synthetic_record_raid_failure');
            assert.equal(World.user.sessions.length, 0);
            assert.equal(Parties.find(party.partyId), null, 'dissolved party must leave active cache');
            assert.equal(Lifecycle.pending.size, 0);
            assert(ids.every(memberId => Life.cachedState(memberId)?.party?.partyId === null),
                'recordRaidFailure throw must still clear dissolved party membership on every member');
            assert.deepEqual(notifyCalls.map(call => call.state.characterId).sort((a, b) => a - b), ids,
                'recordRaidFailure throw must still notify every committed member once');
            assert(notifyCalls.every(call => call.state.phase === 'cold'
                && call.state.party?.partyId === null
                && call.opts?.releaseFence === false),
            'notified states after recordRaidFailure throw must carry cleared partyId=null');
            await flushTicks();
            const publishedStates = publishedColdStates(sent, sentStart);
            for (const memberId of ids) {
                const matching = publishedStates.filter(state => Number(state.characterId) === memberId);
                assert(matching.length > 0, `worker must receive cold snapshot for ${memberId}`);
                assert(matching.every(state => (state.party?.partyId ?? null) === null),
                    `worker snapshot for ${memberId} must have cleared partyId=null`);
            }
            assert(ids.every(memberId => !Coordinator.isFenced(memberId) && Coordinator.fenceCount(memberId) === 0));
        } finally {
            ClanEquipment.recordRaidFailure = origRecordRaidFailure;
        }
    }

    // 5. Partial Life.clearParty throw notifies every member once with freshest available cold state.
    {
        const ids = [13, 14, 15];
        const party = await activateParty('headless-party-clear-throw', ids, {
            objective: { sourceKind: 'raid', raidBoss: true, raidBossTemplateId: 10134, npcId: 10134 },
            raidEncounter: { status: 'failed', bossTemplateId: 10134, hp: 500, maxHp: 1000, revision: 2 }
        });
        const origRecordRaidFailure = ClanEquipment.recordRaidFailure;
        const origClearParty = Life.clearParty;
        ClanEquipment.recordRaidFailure = async () => ({ ok: true });
        Life.clearParty = async (_partyId, reason) => {
            await Life.leaveParty(Life.cachedState(ids[0]), reason);
            throw new Error('synthetic_clear_party_failure');
        };
        notifyCalls.length = 0;
        const sentStart = sent.length;
        try {
            const cooled = await Lifecycle.cooldown(party.partyId, 'raid_failed', { ignoreVisibility: true });
            assert.equal(cooled.ok, false);
            assert.equal(cooled.reason, 'synthetic_clear_party_failure');
            assert.equal(Lifecycle.pending.size, 0);
            assert.deepEqual(notifyCalls.map(call => call.state.characterId).sort((a, b) => a - b), ids);
            const firstCall = notifyCalls.find(call => call.state.characterId === ids[0]);
            assert.equal(firstCall.state.party?.partyId, null,
                'member cleared before clearParty threw must notify with fresher cleared state');
            await flushTicks();
            const published = new Set(publishedColdIds(sent, sentStart));
            assert(ids.every(memberId => published.has(memberId)));
        } finally {
            ClanEquipment.recordRaidFailure = origRecordRaidFailure;
            Life.clearParty = origClearParty;
        }
    }

    // 6. Post-commit failure in competitor raid fanout does NOT double-notify already notified party members.
    {
        const ids = [16, 17];
        const party = await activateParty('headless-party-fanout-throw', ids, {
            objective: { sourceKind: 'raid', raidBoss: true, raidBossTemplateId: 10135, npcId: 10135 },
            raidEncounter: { status: 'active', bossTemplateId: 10135, hp: 500, maxHp: 1000, revision: 2 }
        });
        const origRaidCompetitors = Parties.raidCompetitors;
        Parties.raidCompetitors = () => { throw new Error('synthetic_fanout_failure'); };
        notifyCalls.length = 0;
        const sentStart = sent.length;
        try {
            const cooled = await Lifecycle.cooldown(party.partyId, 'policy', { ignoreVisibility: true });
            assert.equal(cooled.ok, false);
            assert.equal(cooled.reason, 'synthetic_fanout_failure');
            assert.equal(Lifecycle.pending.size, 0);
            assert.deepEqual(notifyCalls.map(call => call.state.characterId).sort((a, b) => a - b), ids,
                'fanout error after notification must not double-fire notifyState in finally');
            await flushTicks();
            const published = new Set(publishedColdIds(sent, sentStart));
            assert(ids.every(memberId => published.has(memberId)));
        } finally {
            Parties.raidCompetitors = origRaidCompetitors;
        }
    }

    // 7. Concurrent external fence token survives post-commit failure notification and flushes deferred cold state on release.
    {
        const ids = [18, 19, 20];
        const party = await activateParty('headless-party-ext-fence', ids, {
            objective: { sourceKind: 'raid', raidBoss: true, raidBossTemplateId: 10136, npcId: 10136 },
            raidEncounter: { status: 'failed', bossTemplateId: 10136, hp: 500, maxHp: 1000, revision: 2 }
        });
        const extFence = await Coordinator.fenceBot(ids[0], 200);
        assert.equal(extFence.ok, true);
        assert.equal(Coordinator.isFenced(ids[0]), true);
        assert.equal(Coordinator.fenceCount(ids[0]), 1);

        const origRecordRaidFailure = ClanEquipment.recordRaidFailure;
        ClanEquipment.recordRaidFailure = async () => { throw new Error('synthetic_record_failure_with_fence'); };
        notifyCalls.length = 0;
        const sentStart = sent.length;
        try {
            const cooled = await Lifecycle.cooldown(party.partyId, 'raid_failed', { ignoreVisibility: true });
            assert.equal(cooled.ok, false);
            assert.equal(cooled.reason, 'synthetic_record_failure_with_fence');
            assert.deepEqual(notifyCalls.map(call => call.state.characterId).sort((a, b) => a - b), ids);
            assert(ids.every(memberId => Life.cachedState(memberId)?.party?.partyId === null),
                'dissolved party membership must clear even when recordRaidFailure throws under an external fence');
            assert(notifyCalls.every(call => call.state.party?.partyId === null),
                'notified states under external fence must carry cleared partyId=null');
            assert.equal(Coordinator.isFenced(ids[0]), true, 'releaseFence: false must preserve external caller fence');
            assert.equal(Coordinator.fenceCount(ids[0]), 1);
            await flushTicks();
            const publishedBeforeRelease = new Set(publishedColdIds(sent, sentStart));
            assert.equal(publishedBeforeRelease.has(ids[0]), false, 'fenced member must defer cold publish until fence drops');
            assert.equal(publishedBeforeRelease.has(ids[1]), true, 'unfenced member must publish immediately');
            assert.equal(publishedBeforeRelease.has(ids[2]), true, 'unfenced member must publish immediately');

            const sentBeforeRelease = sent.length;
            Coordinator.releaseFence(ids[0], null, extFence);
            assert.equal(Coordinator.isFenced(ids[0]), false);
            assert.equal(Coordinator.fenceCount(ids[0]), 0);
            await flushTicks();
            const flushedStates = publishedColdStates(sent, sentBeforeRelease)
                .filter(state => Number(state.characterId) === ids[0]);
            assert(flushedStates.length > 0,
                'releasing external fence must flush deferred cold state to worker');
            assert(flushedStates.every(state => (state.party?.partyId ?? null) === null),
                'deferred cold state flushed after fence release must carry cleared partyId=null');
        } finally {
            ClanEquipment.recordRaidFailure = origRecordRaidFailure;
            if (Coordinator.isFenced(ids[0])) Coordinator.releaseFence(ids[0], null, extFence);
        }
    }

    // 8. A notifyState error on one member still notifies remaining members and clears pending.
    {
        const ids = [21, 22];
        const party = await activateParty('headless-party-notify-throw', ids);
        notifyCalls.length = 0;
        const sentStart = sent.length;
        let failedFirst = false;
        notifyInterceptor = (state) => {
            if (!failedFirst && state.characterId === ids[0]) {
                failedFirst = true;
                throw new Error('synthetic_notify_error');
            }
        };
        try {
            const cooled = await Lifecycle.cooldown(party.partyId, 'policy', { ignoreVisibility: true });
            assert.equal(cooled.ok, true, JSON.stringify(cooled));
            assert.equal(Lifecycle.pending.size, 0);
            assert.deepEqual(notifyCalls.map(call => call.state.characterId).sort((a, b) => a - b), ids,
                'notifyState error on first member must not skip remaining members');
            await flushTicks();
            const published = new Set(publishedColdIds(sent, sentStart));
            assert.equal(published.has(ids[1]), true);
        } finally {
            notifyInterceptor = null;
        }
    }

    // 9. Pre-commit failure does NOT call notifyState and restores live AI.
    {
        const ids = [23, 24];
        const party = await activateParty('headless-party-precommit-throw', ids);
        const origSettleWrites = Life.settleWrites;
        Life.settleWrites = async () => { throw new Error('synthetic_settle_failure'); };
        notifyCalls.length = 0;
        try {
            const cooled = await Lifecycle.cooldown(party.partyId, 'policy', { ignoreVisibility: true });
            assert.equal(cooled.ok, false);
            assert.equal(cooled.reason, 'synthetic_settle_failure');
            assert.equal(notifyCalls.length, 0, 'pre-commit cooldown abort must not call notifyState');
            assert.equal(World.user.sessions.length, 2, 'live sessions must stay published on pre-commit abort');
            assert(Manager.sessions.every(session => session.aiActive === true), 'AI must resume on pre-commit abort');
            assert.equal(Lifecycle.pending.size, 0);
        } finally {
            Life.settleWrites = origSettleWrites;
        }
        const cleaned = await Lifecycle.cooldown(party.partyId, 'cleanup', { ignoreVisibility: true });
        assert.equal(cleaned.ok, true, JSON.stringify(cleaned));
    }

    // 10. Per-session teardown failure in discard (destructor throw on member 0) still evicts ALL sessions before cold notification.
    {
        const ids = [25, 26, 27];
        const party = await activateParty('headless-party-discard-throw', ids);
        const liveSessions = Manager.sessions.slice();
        liveSessions[0].actor.destructor = () => { throw new Error('synthetic_destructor_failure'); };
        notifyCalls.length = 0;
        const sentStart = sent.length;

        const cooled = await Lifecycle.cooldown(party.partyId, 'policy', { ignoreVisibility: true });
        assert.equal(cooled.ok, true, JSON.stringify(cooled));
        assert.equal(World.user.sessions.length, 0, 'all sessions must be evicted from World even if one destructor throws');
        assert.equal(Manager.sessions.length, 0, 'all sessions must be evicted from BotManager even if one destructor throws');
        assert(liveSessions.every(session => session.actor === null && session.populationStaging === true),
            'every discarded session must clear actor and mark populationStaging=true');
        assert.equal(Lifecycle.pending.size, 0);
        assert.deepEqual(notifyCalls.map(call => call.state.characterId).sort((a, b) => a - b), ids,
            'all members must be notified after fault-isolated discard');
        assert(notifyCalls.every(call => call.state.phase === 'cold' && call.opts?.releaseFence === false));
        await flushTicks();
        const published = new Set(publishedColdIds(sent, sentStart));
        assert(ids.every(memberId => published.has(memberId)),
            'worker must receive cold snapshot for every member after fault-isolated discard');
    }

    // 11. phase !== 'cold' guard skips stale cold notification if a member was concurrently re-activated to 'hot'.
    {
        const ids = [28, 29];
        const party = await activateParty('headless-party-reactivated-skip', ids, {
            objective: { sourceKind: 'raid', raidBoss: true, raidBossTemplateId: 10137, npcId: 10137 },
            raidEncounter: { status: 'failed', bossTemplateId: 10137, hp: 500, maxHp: 1000, revision: 2 }
        });
        const origRecordRaidFailure = ClanEquipment.recordRaidFailure;
        const origClearParty = Life.clearParty;
        ClanEquipment.recordRaidFailure = async () => ({ ok: true });
        Life.clearParty = async (dissolvedPartyId, clearReason) => {
            await origClearParty.call(Life, dissolvedPartyId, clearReason);
            const clearedFirst = Life.cachedState(ids[0]);
            const nextRev = Number(clearedFirst.simulation?.revision || 0) + 1;
            const nextUpdatedAt = Number(clearedFirst.updatedAt || Date.now()) + 1000;
            await Database.execute(
                ['UPDATE bot_life_state SET phase = ?, simulationRevision = ?, updatedAt = ? WHERE characterId = ?',
                    ['hot', nextRev, nextUpdatedAt, ids[0]]]
            );
            const [row] = await Database.execute(['SELECT * FROM bot_life_state WHERE characterId = ?', [ids[0]]]);
            Life.acceptLifecycleRow(row);
        };
        notifyCalls.length = 0;
        const sentStart = sent.length;
        try {
            const cooled = await Lifecycle.cooldown(party.partyId, 'raid_failed', { ignoreVisibility: true });
            assert.equal(cooled.ok, true, JSON.stringify(cooled));
            assert.equal(Life.cachedState(ids[0])?.phase, 'hot');
            assert.deepEqual(notifyCalls.map(call => call.state.characterId), [ids[1]],
                'concurrently re-activated hot member must NOT be notified with stale cold state');
            assert.equal(notifyCalls[0].state.phase, 'cold');
            assert.equal(Lifecycle.pending.size, 0);
            await flushTicks();
            const published = new Set(publishedColdIds(sent, sentStart));
            assert.equal(published.has(ids[1]), true);
        } finally {
            ClanEquipment.recordRaidFailure = origRecordRaidFailure;
            Life.clearParty = origClearParty;
        }
    }

    // 12. fresherState fallback on null/older Life.cachedState AND nullish non-Error throw inside notifyState.
    {
        const ids = [30, 31, 32];
        const party = await activateParty('headless-party-fresher-fallback', ids, {
            objective: { sourceKind: 'raid', raidBoss: true, raidBossTemplateId: 10138, npcId: 10138 },
            raidEncounter: { status: 'failed', bossTemplateId: 10138, hp: 500, maxHp: 1000, revision: 2 }
        });
        const origCreateOrUpdate = Parties.createOrUpdate;
        const origCachedState = Life.cachedState;
        let interceptCache = false;
        Parties.createOrUpdate = async () => {
            interceptCache = true;
            throw new Error('synthetic_dissolve_for_fresher_test');
        };
        Life.cachedState = (characterId) => {
            const real = origCachedState.call(Life, characterId);
            if (!interceptCache) return real;
            if (Number(characterId) === ids[0]) return null;
            if (Number(characterId) === ids[1] && real) {
                return {
                    ...real,
                    phase: 'hot',
                    simulation: { ...(real.simulation || {}), revision: Math.max(0, Number(real.simulation?.revision || 1) - 1) }
                };
            }
            return real;
        };
        let threwNullish = false;
        notifyInterceptor = (state) => {
            if (!threwNullish && state.characterId === ids[0]) {
                threwNullish = true;
                throw null;
            }
        };
        notifyCalls.length = 0;
        const sentStart = sent.length;
        try {
            const cooled = await Lifecycle.cooldown(party.partyId, 'raid_failed', { ignoreVisibility: true });
            assert.equal(cooled.ok, false);
            assert.equal(cooled.reason, 'synthetic_dissolve_for_fresher_test');
            assert.equal(Lifecycle.pending.size, 0, 'nullish throw in notifyState must not leak pending lock');
            assert.deepEqual(notifyCalls.map(call => call.state.characterId).sort((a, b) => a - b), ids,
                'nullish throw on first member must not abort notification loop for remaining members');
            const firstCall = notifyCalls.find(call => call.state.characterId === ids[0]);
            const secondCall = notifyCalls.find(call => call.state.characterId === ids[1]);
            assert.equal(firstCall.state.phase, 'cold', 'null cachedState must fall back to committed cold state');
            assert.equal(secondCall.state.phase, 'cold', 'older stale hot cachedState must fall back to newer committed cold state');
            await flushTicks();
            const published = new Set(publishedColdIds(sent, sentStart));
            assert.equal(published.has(ids[1]), true, 'remaining member after nullish throw must flush to worker');
            assert.equal(published.has(ids[2]), true, 'remaining member after nullish throw must flush to worker');
        } finally {
            notifyInterceptor = null;
            Parties.createOrUpdate = origCreateOrUpdate;
            Life.cachedState = origCachedState;
        }
    }

    // 13. Hot party cooldown recovers when a member's durable revision/updatedAt moved out-of-band (positive control)
    //     and still refuses when a member's phase actually left 'hot' in SQLite (negative control).
    {
        const ids = [33, 34];
        const party = await activateParty('headless-party-stale-hot-rev', ids);
        const memberState = Life.cachedState(ids[0]);
        const bumpedUpdatedAt = Number(memberState.updatedAt || Date.now()) + 2500;
        await Database.execute(
            ['UPDATE bot_life_state SET simulationRevision = simulationRevision + 1, updatedAt = ? WHERE characterId = ?',
                [bumpedUpdatedAt, ids[0]]]
        );
        notifyCalls.length = 0;
        const sentStart = sent.length;
        const cooled = await Lifecycle.cooldown(party.partyId, 'policy', { ignoreVisibility: true });
        assert.equal(cooled.ok, true, `stale hot member revision should reload and cool down cleanly: ${JSON.stringify(cooled)}`);
        assert.equal(World.user.sessions.length, 0);
        assert.equal(Manager.sessions.length, 0);
        assert.equal(Lifecycle.pending.size, 0);
        assert(ids.every(memberId => Life.cachedState(memberId)?.phase === 'cold'));
        await flushTicks();
        const published = new Set(publishedColdIds(sent, sentStart));
        assert(ids.every(memberId => published.has(memberId)));
    }
    {
        const ids = [35, 36];
        const party = await activateParty('headless-party-phase-mismatch', ids);
        // Mixed negative control: member 0 has a valid hot revision bump while member 1 cooled to 'cold'
        // in SQLite; cooldown must refuse 'member_changed' without retrying transitionBackgroundParty.
        await Database.execute(
            ['UPDATE bot_life_state SET simulationRevision = simulationRevision + 1 WHERE characterId = ?', [ids[0]]]
        );
        await Database.execute(
            ["UPDATE bot_life_state SET phase = 'cold', simulationRevision = simulationRevision + 1 WHERE characterId = ?", [ids[1]]]
        );
        let transitionCalls = 0;
        const origTransition = Database.transitionBackgroundParty;
        Database.transitionBackgroundParty = (...args) => {
            transitionCalls++;
            return origTransition.apply(Database, args);
        };
        notifyCalls.length = 0;
        try {
            const cooled = await Lifecycle.cooldown(party.partyId, 'policy', { ignoreVisibility: true });
            assert.equal(cooled.ok, false, 'party with a member cooled in SQLite must not be cooled over even if another member advanced');
            assert.equal(cooled.reason, 'member_changed');
            assert.equal(transitionCalls, 1, 'mixed hot-advance + cold-member must refuse without retrying transitionBackgroundParty');
            assert.equal(notifyCalls.length, 0);
            assert.equal(World.user.sessions.length, 2, 'live sessions remain intact on real member_changed refusal');
            assert.equal(Lifecycle.pending.size, 0);
        } finally {
            Database.transitionBackgroundParty = origTransition;
        }
        // Clean up the test sessions/state.
        await Database.execute(["UPDATE bot_life_state SET phase = 'hot' WHERE characterId = ?", [ids[1]]]);
        const cleaned = await Lifecycle.cooldown(party.partyId, 'cleanup', { ignoreVisibility: true });
        assert.equal(cleaned.ok, true, JSON.stringify(cleaned));
    }

    console.log('test_hot_party_cooldown_notify: PASS');
}

run().catch(error => {
    console.error(error);
    process.exitCode = 1;
}).finally(async () => {
    Coordinator.clearFences();
    saved.reverse().forEach(restore => restore());
    await Database.close();
    fs.rmSync(dir, { recursive: true, force: true });
});
