const assert = require('assert');

require('../src/Global');

const NpcDied = invoke('GameServer/Actor/Generics/NpcDied');
const NpcDecay = invoke('GameServer/World/Generics/NpcDecay');
const NpcObjectIndex = require('../src/GameServer/World/NpcObjectIndex');
const BotAI = invoke('GameServer/Bot/BotAI');
const World = invoke('GameServer/World/World');

const originalWorldUser = World.user;
const originalWorldNpc = World.npc;
const originalSetTimeout = global.setTimeout;
const originalClearTimeout = global.clearTimeout;

let busy = true;
const sweeper = {
    fetchClassId: () => 55,
    fetchLevel: () => 40,
    fetchId: () => 22002,
    fetchMp: () => 100,
    state: { fetchCasts: () => busy },
    skillset: {
        fetchSkill(selfId) {
            if (selfId !== 42) return null;
            return {
                selfId: 42,
                fetchSelfId: () => 42,
                fetchName: () => 'Sweeper',
                fetchConsumedMp: () => 0
            };
        }
    }
};
const session = { accountId: 'bot_sweep_retry', actor: sweeper };
const corpse = {
    fetchId: () => 22003,
    fetchSelfId: () => 777,
    fetchAttackable: () => true,
    isDead: () => true,
    state: { fetchDead: () => true },
    model: { spoil: { spoiled: true, swept: false, spoilerId: 22002 } }
};
const secondCorpse = {
    ...corpse,
    fetchId: () => 22004,
    fetchSelfId: () => 777,
    model: { spoil: { spoiled: true, swept: false, spoilerId: 22002 } }
};
const generics = {
    skills: [],
    skillExec(_session, _actor, data) {
        this.skills.push(data);
    }
};
const pendingTimers = [];

try {
    World.user = { sessions: [session] };
    invoke('GameServer/DataCache').fetchNpcRewardsFromSelfId = (_selfId, callback) => callback({ spoils: [{ items: [{}] }] });
    global.setTimeout = (callback, delay) => {
        const timer = { callback, delay, unref() {} };
        pendingTimers.push(timer);
        return timer;
    };

    assert.strictEqual(NpcDied.autoSweepSpoiledCorpse(corpse, generics), false,
        'a busy spoiler must defer Sweep instead of consuming the attempt');
    assert.strictEqual(NpcDied.autoSweepSpoiledCorpse(secondCorpse, generics), false,
        'each corpse must retain its own deferred Sweep');
    assert.strictEqual(pendingTimers.length, 2, 'busy Sweep retries must be tracked per corpse');
    assert.strictEqual(pendingTimers[0].delay, 250);

    busy = false;
    pendingTimers.shift().callback();
    pendingTimers.shift().callback();
    assert.deepStrictEqual(generics.skills[0], { id: 22003, selfId: 42, ctrl: true },
        'the deferred retry must queue Sweep after the cast finishes');
    assert.deepStrictEqual(generics.skills[1], { id: 22004, selfId: 42, ctrl: true },
        'a second corpse must not be dropped behind the first retry timer');
    assert.strictEqual(session.sweepRetriesByNpcId, undefined,
        'completed corpse retries must release their per-session tracking map');

    // Indexed live-world regression: decayed or removed corpses must not queue Sweep,
    // NpcDecay.decay must cancel pending sweep retries, and a live indexed corpse still sweeps.
    const clearedTimers = [];
    global.clearTimeout = (timer) => {
        clearedTimers.push(timer);
    };
    const liveCorpse = {
        ...corpse,
        fetchId: () => 22005,
        fetchSelfId: () => 777,
        corpseDecayState: 'scheduled',
        corpseDecayAt: Date.now() + 20000,
        model: { spoil: { spoiled: true, swept: false, spoilerId: 22002 } }
    };
    const decayingCorpse = {
        ...corpse,
        fetchId: () => 22006,
        fetchSelfId: () => 777,
        corpseDecayState: 'scheduled',
        corpseDecayAt: Date.now() + 20000,
        model: { spoil: { spoiled: true, swept: false, spoilerId: 22002 } }
    };
    const removedCorpse = {
        ...corpse,
        fetchId: () => 22007,
        fetchSelfId: () => 777,
        corpseDecayState: 'scheduled',
        corpseDecayAt: Date.now() + 20000,
        model: { spoil: { spoiled: true, swept: false, spoilerId: 22002 } }
    };
    World.npc = { spawns: [liveCorpse, decayingCorpse], grid: {} };
    NpcObjectIndex.reset(World);
    NpcObjectIndex.add(World, liveCorpse);
    NpcObjectIndex.add(World, decayingCorpse);

    busy = true;
    session.sweepAttemptedTargetId = undefined;
    assert.strictEqual(NpcDied.autoSweepSpoiledCorpse(decayingCorpse, generics), false,
        'busy spoiler schedules a deferred retry for a live indexed corpse');
    assert.strictEqual(session.sweepRetriesByNpcId.has(22006), true);

    const decayWorld = {
        user: World.user,
        npc: World.npc,
        removeNpcFromGrid(target) {
            NpcObjectIndex.remove(World, target);
        }
    };
    assert.strictEqual(NpcDecay.decay(decayWorld, decayingCorpse), true,
        'decaying the spoiled corpse removes it from the world');
    assert.strictEqual(session.sweepRetriesByNpcId, undefined,
        'NpcDecay.decay must cancel pending sweep retries for the decayed corpse');
    assert.strictEqual(clearedTimers.length, 1, 'decay must clear the scheduled sweep retry timer');

    busy = false;
    const skillCountBeforeExpired = generics.skills.length;
    assert.strictEqual(NpcDied.autoSweepSpoiledCorpse(decayingCorpse, generics), false,
        'autoSweepSpoiledCorpse must reject a decayed corpse');
    assert.strictEqual(BotAI.trySweep(session, sweeper, decayingCorpse, generics), false,
        'BotAI.trySweep must reject a decayed corpse');
    assert.strictEqual(NpcDied.autoSweepSpoiledCorpse(removedCorpse, generics), false,
        'autoSweepSpoiledCorpse must reject a corpse absent from NpcObjectIndex');
    assert.strictEqual(BotAI.trySweep(session, sweeper, removedCorpse, generics), false,
        'BotAI.trySweep must reject a corpse absent from NpcObjectIndex');
    assert.strictEqual(generics.skills.length, skillCountBeforeExpired,
        'rejected decayed/removed corpses must never dispatch skillExec');

    // Positive control on the same indexed fixture: live spoiled corpse still sweeps cleanly.
    assert.strictEqual(NpcDied.autoSweepSpoiledCorpse(liveCorpse, generics), true,
        'positive control: a live, non-expired indexed corpse must still sweep');
    assert.deepStrictEqual(generics.skills[generics.skills.length - 1], { id: 22005, selfId: 42, ctrl: true });
} finally {
    global.setTimeout = originalSetTimeout;
    global.clearTimeout = originalClearTimeout;
    World.user = originalWorldUser;
    World.npc = originalWorldNpc;
}

console.log('test_bot_sweep_retry: ok');
