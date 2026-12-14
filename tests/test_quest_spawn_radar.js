const assert = require('assert');

require('../src/Global');

const DataCache = invoke('GameServer/DataCache');
const QuestService = invoke('GameServer/Quest/QuestService');
const NpcVisibility = invoke('GameServer/World/NpcVisibility');
const SpawnNpcs = invoke('GameServer/World/Generics/SpawnNpcs');

DataCache.init();

function viewer(locX, locY) {
    return {
        actor: {
            fetchIsOnline: () => true,
            fetchLocX: () => locX,
            fetchLocY: () => locY
        },
        sent: [],
        dataSendToMe(packet) {
            this.sent.push(packet);
            NpcVisibility.trackNpcPacket(this, packet);
        }
    };
}

const nearby = viewer(1000, 2000);
const distant = viewer(10000, 2000);
const world = {
    npc: { nextId: 4000000, spawns: [], grid: {} },
    user: { sessions: [nearby, distant] },
    addNpcToGrid(npc) {
        const key = `${Math.floor(npc.fetchLocX() / 6000)}_${Math.floor(npc.fetchLocY() / 6000)}`;
        (this.npc.grid[key] ||= []).push(npc);
    },
    removeNpcFromGrid(npc) {
        Object.values(this.npc.grid).forEach((cell) => {
            const index = cell.indexOf(npc);
            if (index >= 0) cell.splice(index, 1);
        });
    }
};

const questNpc = SpawnNpcs.spawnQuestNpc(world, {
    selfId: 5032,
    locX: 1000,
    locY: 2000,
    locZ: -3000,
    ownerId: 77,
    questId: 409
});
assert.ok(questNpc, 'a valid quest NPC template must spawn');
assert.strictEqual(questNpc.spawnDefinition, null, 'quest NPCs must not enter static respawn');
assert.deepStrictEqual(
    { ownerId: questNpc.questSpawn.ownerId, questId: questNpc.questSpawn.questId },
    { ownerId: 77, questId: 409 },
    'quest spawn ownership must stay attached to the NPC'
);
assert.strictEqual(world.npc.spawns.length, 1);
assert.strictEqual(nearby.sent[0][0], 0x16, 'nearby clients must receive NpcInfo immediately');
assert.strictEqual(distant.sent.length, 0, 'distant clients must not receive unrelated quest NPCs');
assert.ok(Object.values(world.npc.grid).flat().includes(questNpc), 'quest NPC must enter the spatial grid');
assert.strictEqual(SpawnNpcs.despawnQuestNpc(world, questNpc), true);
assert.strictEqual(world.npc.spawns.length, 0, 'despawn must remove the temporary NPC');
assert.strictEqual(nearby.sent.at(-1)[0], 0x12, 'despawn must clean the object from known clients');

// Regression checks for despawnQuestNpc: order preservation, objectId fallback,
// duplicate removal, re-entrant spawns replacement in destructor, and undefined id isolation.
{
    const mkNpc = (id, onDestroy) => ({
        fetchId: id === undefined ? undefined : () => id,
        fetchLocX: () => 0,
        fetchLocY: () => 0,
        destructor: onDestroy || (() => {})
    });

    // 1. Order preservation on removal from middle/tail.
    const a = mkNpc(1), b = mkNpc(2), c = mkNpc(3), d = mkNpc(4);
    const wOrder = { npc: { spawns: [a, b, c, d] }, user: { sessions: [] }, removeNpcFromGrid() {} };
    assert.strictEqual(SpawnNpcs.despawnQuestNpc(wOrder, c), true);
    assert.deepStrictEqual(wOrder.npc.spawns, [a, b, d], 'despawn must preserve spawn list order');

    // 2. objectId-only fallback must remove the matching entry so a second call is false.
    let destroyCount = 0;
    const orig = mkNpc(4242);
    const wrapper = mkNpc(4242, () => { destroyCount += 1; });
    const wId = { npc: { spawns: [a, orig] }, user: { sessions: [] }, removeNpcFromGrid() {} };
    assert.strictEqual(SpawnNpcs.despawnQuestNpc(wId, wrapper), true);
    assert.strictEqual(SpawnNpcs.despawnQuestNpc(wId, wrapper), false);
    assert.deepStrictEqual(wId.npc.spawns, [a]);
    assert.strictEqual(destroyCount, 1);

    // 3. Duplicate references must all be cleared in one call.
    const dup = mkNpc(5151);
    const wDup = { npc: { spawns: [dup, b, dup] }, user: { sessions: [] }, removeNpcFromGrid() {} };
    assert.strictEqual(SpawnNpcs.despawnQuestNpc(wDup, dup), true);
    assert.deepStrictEqual(wDup.npc.spawns, [b]);

    // 4. Re-entrant destructor replacing world.npc.spawns must still remove from the live array.
    const wReplace = { npc: { spawns: [] }, user: { sessions: [] }, removeNpcFromGrid() {} };
    const reentrant = mkNpc(6161, () => { wReplace.npc.spawns = [...wReplace.npc.spawns]; });
    wReplace.npc.spawns = [a, reentrant, b];
    assert.strictEqual(SpawnNpcs.despawnQuestNpc(wReplace, reentrant), true);
    assert.deepStrictEqual(wReplace.npc.spawns, [a, b]);

    // 5. Bare mock with undefined objectId must not match other bare mocks.
    const bareA = { destructor() {} };
    const bareB = { destructor() {} };
    const wBare = { npc: { spawns: [bareA] }, user: { sessions: [] }, removeNpcFromGrid() {} };
    assert.strictEqual(SpawnNpcs.despawnQuestNpc(wBare, bareB), false);
    assert.deepStrictEqual(wBare.npc.spawns, [bareA]);
    assert.strictEqual(SpawnNpcs.despawnQuestNpc(wBare, bareA), true);
    assert.deepStrictEqual(wBare.npc.spawns, []);
}

const radarSession = { sent: [], dataSendToMe(packet) { this.sent.push(packet); } };
assert.strictEqual(QuestService.addRadar(radarSession, -16760, 78268, -3480), true);
assert.strictEqual(radarSession.sent.length, 2, 'a waypoint requires the C4 arm and marker packets');
assert.strictEqual(radarSession.sent[0][0], 0xeb);
assert.strictEqual(radarSession.sent[0].readInt32LE(1), 2);
assert.strictEqual(radarSession.sent[0].readInt32LE(5), 2);
assert.strictEqual(radarSession.sent[1].readInt32LE(1), 0);
assert.strictEqual(radarSession.sent[1].readInt32LE(5), 1);
assert.strictEqual(QuestService.removeRadar(radarSession, -16760, 78268, -3480), true);
assert.strictEqual(radarSession.sent.at(-1).readInt32LE(1), 1, 'removal must send RadarControl delete');

// Cat's Eye Bandit (Q403 Path to Rogue target) stands at its nine Mobius C4 points.
const bandits = DataCache.npcSpawns.flatMap((entry) => entry.spawns).filter((spawn) => spawn.selfId === 5038);
assert.strictEqual(bandits.flatMap((spawn) => spawn.coords).length, 9, 'Cat’s Eye Bandit must have all nine source spawns');
assert.ok(bandits.flatMap((spawn) => spawn.coords).some((coord) =>
    coord.locX === -49201 && coord.locY === 147781 && coord.locZ === -2784 && coord.head === 14037));

// Synthetic duplicate references on an indexed world must all be removed by despawnQuestNpc.
{
    const NpcObjectIndex = require('../src/GameServer/World/NpcObjectIndex');
    const dup = {
        spawnDefinition: null,
        fetchId: () => 999123,
        fetchLocX: () => 0,
        fetchLocY: () => 0,
        destructor: () => {}
    };
    const dupWorld = {
        npc: { spawns: [dup, dup], grid: {} },
        user: { sessions: [] },
        removeNpcFromGrid: () => true
    };
    NpcObjectIndex.reset(dupWorld);
    NpcObjectIndex.add(dupWorld, dup);
    assert.strictEqual(SpawnNpcs.despawnQuestNpc(dupWorld, dup), true);
    assert.strictEqual(dupWorld.npc.spawns.length, 0, 'duplicate synthetic dynamic spawns must both be purged');
}

console.log('quest spawn and radar checks passed');
