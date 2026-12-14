const assert = require('assert');

require('../src/Global');

const NpcAggro = invoke('GameServer/Npc/NpcAggro');
const GeodataEngine = invoke('GameServer/Geodata/GeodataEngine');
const EffectStore = invoke('GameServer/Effects/EffectStore');

function actorAt(id, x, y = 0, z = 0) {
    return {
        fetchId: () => id,
        fetchLocX: () => x,
        fetchLocY: () => y,
        fetchLocZ: () => z,
        fetchIsOnline: () => true,
        isDead: () => false,
        state: { fetchDead: () => false }
    };
}

function hostileNpcAt(x, y = 0, z = 0) {
    const npc = {
        combats: 0,
        fetchHostile: () => true,
        fetchLocX: () => x,
        fetchLocY: () => y,
        fetchLocZ: () => z,
        state: {
            fetchDead: () => false,
            fetchCombats: () => false
        },
        enterCombatState(session, actor) {
            this.combats++;
            this.targetSession = session;
            this.target = actor;
        }
    };
    return npc;
}

const originalHasLineOfSight = GeodataEngine.hasLineOfSight;
GeodataEngine.hasLineOfSight = () => true;

const bot = actorAt(2000001, 100);
const hotSession = { constructor: { name: 'BotSession' }, accountId: 'bot_hot_aggro', actor: bot };
const npc = hostileNpcAt(0);
const world = {
    npc: {
        spawns: [npc],
        grid: { '0_0': [npc] }
    },
    user: { sessions: [hotSession] },
    fetchNpcsInRadius() { return this.npc.spawns; }
};

const spawnedAt = 5000;
assert.strictEqual(NpcAggro.armSpawnGrace(npc, spawnedAt), spawnedAt + 10000, 'spawn grace must match the source 10-second global-aggro delay');
assert.deepStrictEqual(
    NpcAggro.engageNearby(hotSession, bot, { world, now: spawnedAt + 9999 }),
    [],
    'a hot bot entering range during spawn grace must not be auto-aggroed'
);
assert.strictEqual(npc.combats, 0, 'spawn grace must suppress combat before the delay ends');

NpcAggro.engageNearby(hotSession, bot, { world, now: spawnedAt + 10000 });
assert.strictEqual(npc.combats, 1, 'a moving hot bot must trigger native hostile aggro after spawn grace');
assert.strictEqual(npc.target, bot, 'the hostile NPC must target the hot bot that entered its aggro radius');

const respawnedNpc = hostileNpcAt(0);
world.npc.spawns = [respawnedNpc];
world.npc.grid = { '0_0': [respawnedNpc] };
NpcAggro.armSpawnGrace(respawnedNpc, 9000);
NpcAggro.tickLiveActors(world, 18999);
assert.strictEqual(respawnedNpc.combats, 0, 'a respawn must not immediately aggro a stationary hot bot');
NpcAggro.tickLiveActors(world, 19000);
assert.strictEqual(respawnedNpc.combats, 1, 'a respawned hostile NPC must aggro a stationary nearby hot bot after spawn grace');
assert.strictEqual(respawnedNpc.targetSession, hotSession, 'respawn aggro must use the hot bot session for native combat delivery');

const startupNpc = hostileNpcAt(0);
world.npc.spawns = [startupNpc];
world.npc.grid = { '0_0': [startupNpc] };
NpcAggro.armSpawnGrace(startupNpc, 12000);
NpcAggro.tickLiveActors(world, 22000);
assert.strictEqual(startupNpc.combats, 1, 'the shared ticker must aggro a stationary hot bot after the initial-spawn grace period too');

const playerNpc = hostileNpcAt(0);
const player = actorAt(10001, 100);
world.npc.spawns = [playerNpc];
world.user.sessions = [{ accountId: 'player_stationary', actor: player }];
NpcAggro.armSpawnGrace(playerNpc, 20000);
NpcAggro.tickLiveActors(world, 30000);
assert.strictEqual(playerNpc.target, player, 'the shared ticker must also aggro a stationary player after initial-spawn grace');

const shadowedActor = actorAt(10004, 100);
EffectStore.apply(shadowedActor, {
    key: 'dance_of_shadow', id: 366, name: 'Dance of Shadow', durationMs: 120000,
    stats: { runSpdMul: 0.5, silentMoving: true }
});
assert.strictEqual(
    NpcAggro.canEngage(hostileNpcAt(0), shadowedActor),
    false,
    'Dance of Shadow SilentMove must suppress ordinary hostile NPC auto-aggro'
);
const raidNpc = hostileNpcAt(0);
raidNpc.fetchIsRaidBoss = () => true;
assert.strictEqual(
    NpcAggro.canEngage(raidNpc, shadowedActor),
    true,
    'SilentMove must not suppress raid-boss aggro'
);

const crumaFirstFloorNpc = hostileNpcAt(23741, 117274, -12089);
const crumaSecondFloorActor = actorAt(10002, 23765, 117288, -9047);
assert.deepStrictEqual(
    NpcAggro.engageNearby({ actor: crumaSecondFloorActor }, crumaSecondFloorActor, {
        npcs: [crumaFirstFloorNpc],
        now: Date.now()
    }),
    [],
    'a hostile NPC must not auto-aggro a target on another Cruma floor even when their XY positions overlap'
);

const hiddenNpc = hostileNpcAt(0, 0, 0);
const hiddenActor = actorAt(10003, 100, 0, 0);
GeodataEngine.hasLineOfSight = () => false;
assert.strictEqual(
    NpcAggro.canEngage(hiddenNpc, hiddenActor),
    false,
    'a hostile NPC must not auto-aggro a target hidden behind geodata'
);

// T114: each aggressive NPC sees as far as its C4 aggro range (Lisvus npc.sql):
// Splinter Stakato 150; an NPC without one keeps the author's 500.
GeodataEngine.hasLineOfSight = () => true;
const stakato = Object.assign(hostileNpcAt(0), { fetchSelfId: () => 1508 });
assert.strictEqual(NpcAggro.aggroRadius(stakato), 150);
assert.strictEqual(NpcAggro.canEngage(stakato, actorAt(10005, 300)), false, 'out of its own range');
assert.strictEqual(NpcAggro.canEngage(stakato, actorAt(10006, 140)), true, 'inside its own range');
assert.strictEqual(NpcAggro.canEngage(hostileNpcAt(0), actorAt(10007, 300)), true, 'no C4 range: the author\'s 500');

// T127: the live sweep queries the world grid once and judges every NPC at its
// own range: a range-1000 NPC still aggroes a bot 900 away, not one 1100 away;
// a 500 NPC does not see 900. Through the real grid query of World.
const World = invoke('GameServer/World/World');
const sweepAt = (npc, distance) => {
    const actor = actorAt(10010 + distance, 3000 + distance, 3000);
    const grid = {};
    (grid[World.npcGridKey(npc)] ||= []).push(npc);
    const sweepWorld = {
        npc: { grid },
        user: { sessions: [{ constructor: { name: 'BotSession' }, accountId: 'bot_far', actor }] },
        fetchNpcsInRadius: World.fetchNpcsInRadius
    };
    return NpcAggro.tickLiveActors(sweepWorld, Date.now()).includes(npc);
};
const farSighted = () => Object.assign(hostileNpcAt(3000, 3000), { fetchSelfId: () => 7039 });
assert.strictEqual(NpcAggro.aggroRadius(farSighted()), 1000, 'fixture: a C4 range of 1000');
assert.strictEqual(sweepAt(farSighted(), 900), true, 'a range-1000 NPC aggroes a bot 900 away');
assert.strictEqual(sweepAt(farSighted(), 1100), false, 'a range-1000 NPC does not see 1100');
assert.strictEqual(sweepAt(hostileNpcAt(3000, 3000), 900), false, 'a 500 NPC does not see 900');

// Live indexed World path (Rust NativeHotWorld.sweepAggro): verifies exact range,
// Z-floor filtering, SilentMove + RaidBoss bypass, spawn grace, and stale actor cleanup.
{
    const savedNpc = World.npc;
    const savedUser = World.user;
    try {
        const mobNear = Object.assign(hostileNpcAt(3000, 3000, 0), { fetchId: () => 88001, fetchSelfId: () => 7039 });
        const mobOtherFloor = Object.assign(hostileNpcAt(3000, 3000, 900), { fetchId: () => 88002, fetchSelfId: () => 7039 });
        const mobRaid = Object.assign(hostileNpcAt(3100, 3000, 0), { fetchId: () => 88003, fetchIsRaidBoss: () => true });
        const mobGraced = Object.assign(hostileNpcAt(3050, 3000, 0), { fetchId: () => 88004 });
        NpcAggro.armSpawnGrace(mobGraced, 50_000);
        World.npc = { spawns: [mobNear, mobOtherFloor, mobRaid, mobGraced], grid: {} };
        World.indexSpawnsInGrid();
        assert.ok(World.npc.hotWorld, 'indexed world must expose native hotWorld');

        const botNormal = actorAt(99001, 3200, 3000, 0);
        const botSilent = actorAt(99002, 3200, 3000, 0);
        botSilent.silentMoving = true;
        World.user = {
            sessions: [
                { constructor: { name: 'BotSession' }, accountId: 'bot_native_1', actor: botNormal },
                { constructor: { name: 'BotSession' }, accountId: 'bot_native_2', actor: botSilent }
            ]
        };

        const hitBeforeGrace = NpcAggro.tickLiveActors(World, 55_000);
        assert.strictEqual(hitBeforeGrace.includes(mobNear), true, 'normal mob aggros normal bot');
        assert.strictEqual(hitBeforeGrace.includes(mobOtherFloor), false, 'Z-floor diff blocks aggro');
        assert.strictEqual(hitBeforeGrace.includes(mobGraced), false, 'spawn grace blocks aggro');
        assert.strictEqual(mobNear.target, botNormal, 'ordinary mob must ignore silent bot');
        assert.strictEqual(mobRaid.combats, 2, 'raid boss engages both normal and silent bots');

        // Remove second session (tests stale actor handle cleanup) and advance past spawn grace.
        World.user.sessions = [World.user.sessions[0]];
        const hitAfterGrace = NpcAggro.tickLiveActors(World, 60_000);
        assert.strictEqual(hitAfterGrace.includes(mobGraced), true, 'graced mob engages after spawn grace expires');

        // Dropping to 0 live sessions must purge all remaining actor handles from hotWorld.
        World.user.sessions = [];
        assert.deepStrictEqual(NpcAggro.tickLiveActors(World, 61_000), []);
        assert.strictEqual(World.npc.nativeState.activeActorHandles, 0);
        assert.strictEqual(World.npc.hotWorld.len(), 4, 'only the 4 hostile NPCs remain after 0-session cleanup');

        // Monkey-patching world.fetchNpcsInRadius on an indexed world must still be honored.
        let customScanCalls = 0;
        const customWorld = {
            npc: World.npc,
            user: { sessions: [{ constructor: { name: 'BotSession' }, accountId: 'bot_patch', actor: botNormal }] },
            fetchNpcsInRadius() {
                customScanCalls += 1;
                return [];
            }
        };
        assert.deepStrictEqual(NpcAggro.tickLiveActors(customWorld, 62_000), []);
        assert.strictEqual(customScanCalls, 1, 'custom fetchNpcsInRadius override must not be bypassed');
    } finally {
        World.npc = savedNpc;
        World.user = savedUser;
    }
}

GeodataEngine.hasLineOfSight = originalHasLineOfSight;

console.log('NPC hot-bot aggro regression checks passed');
