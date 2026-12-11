'use strict';
const assert = require('node:assert/strict');

require('../src/Global');
const World = invoke('GameServer/World/World');
const NpcObjectIndex = invoke('GameServer/World/NpcObjectIndex');
const Recovery = invoke('GameServer/Bot/AI/CompanionNavigationRecovery');

const originalUser = World.user;
const originalNpc = World.npc;

function makeNpc(id, x, y, z) {
    return {
        fetchId: () => id,
        fetchSelfId: () => 30001,
        fetchKind: () => 'npc',
        fetchLocX: () => x,
        fetchLocY: () => y,
        fetchLocZ: () => z,
        fetchHead: () => 0,
        fetchIsOnline: () => true,
        isDead: () => false
    };
}

try {
    World.user = { sessions: [], revision: 0 };

    // 1. Indexed live world: resolveTargetActor uses NpcObjectIndex in O(1) without touching World.npc.spawns.
    let spawnReads = 0;
    const npcState = {
        get spawns() {
            spawnReads += 1;
            throw new Error('World.npc.spawns must not be scanned on an indexed world');
        }
    };
    World.npc = npcState;
    NpcObjectIndex.reset(World);
    const indexedNpc = makeNpc(910001, 83400, 148000, -3400);
    NpcObjectIndex.add(World, indexedNpc);

    const hitTarget = { actorId: 910001, locX: 0, locY: 0, locZ: 0 };
    assert.strictEqual(Recovery.resolveTargetActor(hitTarget), indexedNpc);
    assert.strictEqual(spawnReads, 0, 'indexed lookup must not scan World.npc.spawns');

    // String numeric actorId coerces cleanly to the indexed numeric ID.
    assert.strictEqual(Recovery.resolveTargetActor({ actorId: '910001', locX: 0, locY: 0, locZ: 0 }), indexedNpc);
    assert.strictEqual(spawnReads, 0, 'string actorId lookup must not scan World.npc.spawns');

    // Falsy/zero actorIds return null immediately without touching World.npc.spawns.
    for (const emptyId of [0, null, undefined, '']) {
        assert.strictEqual(Recovery.resolveTargetActor({ actorId: emptyId, locX: 0, locY: 0, locZ: 0 }), null);
    }
    assert.strictEqual(spawnReads, 0, 'empty actorId lookup must not scan World.npc.spawns');

    // Missing NPC on indexed world must also avoid scanning World.npc.spawns.
    const missTarget = { actorId: 919999, locX: 0, locY: 0, locZ: 0 };
    assert.strictEqual(Recovery.resolveTargetActor(missTarget), null);
    assert.strictEqual(spawnReads, 0, 'indexed cache miss must not scan World.npc.spawns');

    // Removed NPC is no longer returned and does not fall back to World.npc.spawns.
    NpcObjectIndex.remove(World, indexedNpc);
    assert.strictEqual(Recovery.resolveTargetActor({ actorId: 910001, locX: 0, locY: 0, locZ: 0 }), null);
    assert.strictEqual(spawnReads, 0, 'removed NPC lookup must not scan World.npc.spawns');

    // 2. Unindexed lightweight test world: retains fallback to World.npc.spawns.
    const fallbackNpc = makeNpc(920002, 18800, 145600, -3100);
    World.npc = { spawns: [fallbackNpc] };
    const fallbackTarget = { actorId: 920002, locX: 0, locY: 0, locZ: 0 };
    assert.strictEqual(Recovery.resolveTargetActor(fallbackTarget), fallbackNpc);
    assert.strictEqual(Recovery.resolveTargetActor({ actorId: 929999, locX: 0, locY: 0, locZ: 0 }), null);

    console.log('CompanionNavigationRecovery O(1) NPC lookup checks passed');
} finally {
    World.user = originalUser;
    World.npc = originalNpc;
}
