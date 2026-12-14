// Lisvus L2AttackableAI starts every spawned attackable with global aggro -10
// and decrements it once per second.  A mob therefore cannot auto-attack for
// its first ten seconds in the world.
const SPAWN_AGGRO_DELAY_MS = 10000;
const AggroRange = invoke('GameServer/Npc/NpcAggroRange');
// The author's range for an NPC without a C4 one (NpcAggroRange).
const AGGRO_RADIUS = AggroRange.DEFAULT_RANGE;
const MAX_AGGRO_Z_DIFFERENCE = 400;
// The longest C4 siege bow range is 1100, plus both collision radii.
const SCAN_RADIUS = Math.max(AggroRange.MAX_RANGE, 1200);
const AttackRange = invoke('GameServer/Actor/AttackRange');
const GeodataEngine = invoke('GameServer/Geodata/GeodataEngine');
const TownGuard = invoke('GameServer/Npc/TownGuard');
const HotWorldNative = require('../World/HotWorldNative');
const ACTOR_HANDLE_BASE = 0x80000000;
const MAX_HOT_WORLD_COORD = 16_777_216;
let actorBatchBuffer = new Float64Array(64 * HotWorldNative.ENTITY_SPEC_STRIDE);
let siegeRuntime;

function isHotBotSession(session) {
    return !!(
        session?.actor &&
        (session.constructor?.name === 'BotSession' || String(session.accountId || '').startsWith('bot_'))
    );
}

function isAlive(actor) {
    return !!actor && actor.isDead?.() !== true && actor.state?.fetchDead?.() !== true && actor.fakeDeath !== true;
}

function isLiveSession(session) {
    return !!(
        session?.actor &&
        session.actor.fetchIsOnline?.() !== false &&
        isAlive(session.actor)
    );
}

function isEligible(npc, now = Date.now()) {
    return !!(
        npc?.fetchHostile?.() &&
        !TownGuard.isTownGuard(npc) &&
        npc.state?.fetchDead?.() !== true &&
        npc.state?.fetchCombats?.() !== true &&
        Number(npc.aggroEligibleAt || 0) <= now
    );
}

function distanceSquared(first, second) {
    const dx = first.fetchLocX() - second.fetchLocX();
    const dy = first.fetchLocY() - second.fetchLocY();
    return (dx * dx) + (dy * dy);
}

function isSilentMoving(actor, now = Date.now()) {
    if (actor?.silentMoving === true) return true;
    return Object.values(actor?.effects || {}).some((effect) => (
        effect?.stats?.silentMoving === true &&
        (!effect.expiresAt || Number(effect.expiresAt) > now)
    ));
}

// How far this NPC sees a target (NpcAggroRange: its C4 range, else 500).
function aggroRadius(npc) {
    if (npc?.siegeType === 'guard') return Number(npc.fetchAtkRadius?.()) || 0;
    return AggroRange.of(Number(npc?.fetchSelfId?.() || 0));
}

function canEngage(npc, actor, now = Date.now()) {
    return isAlive(actor) && engages(npc, actor, now, isSilentMoving(actor, now));
}

// The one auto-aggro test. Number checks first (the NPC's own range, the
// floor), so the many NPCs a radius query returns out of their own reach cost
// no state or effect reads; the actor's SilentMove is read once per sweep.
function engages(npc, actor, now, silent) {
    const siegeGuard = npc.siegeType === 'guard';
    const horizontal = distanceSquared(npc, actor);
    const dz = npc.fetchLocZ() - actor.fetchLocZ();
    let range = aggroRadius(npc);
    if (npc.festivalRun) {
        if (!npc.festivalRun.members.includes(actor.fetchId?.())) return false;
        if (now >= npc.festivalRun.swarmAt) range = 1200;
    }
    if (siegeGuard) {
        // Lisvus L2SiegeGuardAI searches by physical attack range in 3D.
        range = AttackRange.effectiveRange(npc, actor, range);
        if (horizontal + dz * dz > range * range) return false;
    } else if (horizontal > range * range || Math.abs(dz) > MAX_AGGRO_Z_DIFFERENCE) return false;
    if (!isEligible(npc, now)) return false;
    if (siegeGuard && !(siegeRuntime ||= require('../Siege/Runtime')).canGuardAttack(npc, actor)) return false;
    if (silent && npc.fetchIsRaidBoss?.() !== true && (!siegeGuard || horizontal > 250 * 250)) return false;

    return GeodataEngine.hasLineOfSight(
        npc.fetchLocX(), npc.fetchLocY(), npc.fetchLocZ(),
        actor.fetchLocX(), actor.fetchLocY(), actor.fetchLocZ()
    );
}

// Cover the farthest bow guard as well as regular mobs. Each NPC is then
// judged at its own range.
function engageNearby(session, actor, { world = invoke('GameServer/World/World'), now = Date.now(), npcs = null } = {}) {
    if (!isAlive(actor)) return [];

    const nearby = npcs || world.fetchNpcsInRadius(actor.fetchLocX(), actor.fetchLocY(), SCAN_RADIUS);
    const silent = isSilentMoving(actor, now);
    // All tests before any NPC enters combat: an engagement may change another's state.
    const engaging = nearby.filter((npc) => engages(npc, actor, now, silent));
    for (const npc of engaging) npc.enterCombatState(session, actor);
    return engaging;
}

function armSpawnGrace(npc, now = Date.now()) {
    if (!npc) return 0;
    npc.aggroEligibleAt = now + SPAWN_AGGRO_DELAY_MS;
    return npc.aggroEligibleAt;
}

// A red name standing still never reaches the movement gate: guards look too.
function engageGuards(session, actor, world) {
    if (!(Number(actor.fetchKarma?.()) > 0)) return;
    TownGuard.engageNearby(session, actor, world.fetchNpcsInRadius(actor.fetchLocX(), actor.fetchLocY(), TownGuard.AGGRO_RADIUS));
}

function clearNativeActors(state) {
    if (!state?.hotWorld || !(state.activeActorHandles > 0)) return;
    for (let stale = 0; stale < state.activeActorHandles; stale++) {
        state.hotWorld.removeEntity(ACTOR_HANDLE_BASE + stale);
    }
    state.activeActorHandles = 0;
}

// Lisvus runs L2AttackableAI once per second. Sweep live actors at the same
// cadence: this catches both a bot entering range and a stationary actor
// whose nearby NPC has just completed its spawn grace, without doing a world
// grid scan for every movement interpolation frame.
function tickLiveActors(world = invoke('GameServer/World/World'), now = Date.now()) {
    const state = world?.npc?.nativeMirror === world?.npc?.grid ? world?.npc?.nativeState : null;
    const liveSessions = (world?.user?.sessions || []).filter(isLiveSession);
    if (!liveSessions.length) {
        clearNativeActors(state);
        return [];
    }

    const defaultWorld = invoke('GameServer/World/World');
    // Use the native Rust aggro sweep only when the world uses standard
    // `World.fetchNpcsInRadius` (honoring monkey-patched overrides in callers/tests).
    // NPC hostility/siege/festival/aggro-range changes must re-index via `World.addNpcToGrid`.
    if (!state?.hotWorld || world.fetchNpcsInRadius !== defaultWorld.fetchNpcsInRadius) {
        clearNativeActors(state);
        return liveSessions.flatMap((session) => {
            engageGuards(session, session.actor, world);
            return engageNearby(session, session.actor, { world, now });
        });
    }

    const stride = HotWorldNative.ENTITY_SPEC_STRIDE;
    const needed = liveSessions.length * stride;
    if (actorBatchBuffer.length < needed) {
        actorBatchBuffer = new Float64Array(Math.max(needed, actorBatchBuffer.length * 2));
    }

    const nativeSessions = [];
    const nativeSilent = [];
    const fallbackSessions = [];
    for (let i = 0; i < liveSessions.length; i++) {
        const session = liveSessions[i];
        const actor = session.actor;
        engageGuards(session, actor, world);
        const x = Number(actor.fetchLocX?.());
        const y = Number(actor.fetchLocY?.());
        const z = Number(actor.fetchLocZ?.() ?? 0);
        const silent = isSilentMoving(actor, now);
        if (Number.isFinite(x) && Number.isFinite(y) && Number.isFinite(z)
            && Math.abs(x) <= MAX_HOT_WORLD_COORD
            && Math.abs(y) <= MAX_HOT_WORLD_COORD
            && Math.abs(z) <= MAX_HOT_WORLD_COORD) {
            const idx = nativeSessions.length;
            const off = idx * stride;
            let flags = HotWorldNative.FLAG_ALIVE | HotWorldNative.FLAG_BOT;
            if (silent) flags |= HotWorldNative.FLAG_SILENT_MOVING;
            actorBatchBuffer[off + 0] = ACTOR_HANDLE_BASE + idx;
            actorBatchBuffer[off + 1] = flags;
            actorBatchBuffer[off + 2] = 1;
            actorBatchBuffer[off + 3] = 1;
            actorBatchBuffer[off + 4] = 0;
            actorBatchBuffer[off + 5] = 0;
            actorBatchBuffer[off + 6] = 0;
            actorBatchBuffer[off + 7] = 0;
            actorBatchBuffer[off + 8] = 0;
            actorBatchBuffer[off + 9] = 0;
            actorBatchBuffer[off + 10] = 0;
            actorBatchBuffer[off + 11] = x;
            actorBatchBuffer[off + 12] = y;
            actorBatchBuffer[off + 13] = z;
            actorBatchBuffer[off + 14] = 0;
            actorBatchBuffer[off + 15] = 0;
            actorBatchBuffer[off + 16] = 0;
            actorBatchBuffer[off + 17] = 0;
            nativeSessions.push(session);
            nativeSilent.push(silent);
        } else {
            fallbackSessions.push(session);
        }
    }

    const prevActors = state.activeActorHandles || 0;
    for (let stale = nativeSessions.length; stale < prevActors; stale++) {
        state.hotWorld.removeEntity(ACTOR_HANDLE_BASE + stale);
    }
    state.activeActorHandles = nativeSessions.length;

    const engagedAll = [];
    if (nativeSessions.length > 0) {
        const packed = actorBatchBuffer.subarray(0, nativeSessions.length * stride);
        state.hotWorld.upsertEntitiesBatch(packed);
        const safeNow = Number.isFinite(now) && now >= 0
            ? Math.min(Number.MAX_SAFE_INTEGER, Math.floor(now))
            : 0;
        const flatPairs = state.hotWorld.sweepAggro(safeNow, SCAN_RADIUS, MAX_AGGRO_Z_DIFFERENCE, 250);
        // flatPairs is sorted by (actorHandle, npcHandle): process each actor's candidates in order.
        let cursor = 0;
        while (cursor + 1 < flatPairs.length) {
            const actorHandle = flatPairs[cursor];
            const idx = actorHandle - ACTOR_HANDLE_BASE;
            const candidates = [];
            while (cursor + 1 < flatPairs.length && flatPairs[cursor] === actorHandle) {
                const npc = state.handleToNpc.get(flatPairs[cursor + 1]);
                if (npc) candidates.push(npc);
                cursor += 2;
            }
            if (idx < 0 || idx >= nativeSessions.length || !candidates.length) continue;
            const session = nativeSessions[idx];
            const actor = session.actor;
            if (!isAlive(actor)) continue;
            const silent = nativeSilent[idx];
            const engaging = candidates.filter((npc) => engages(npc, actor, now, silent));
            for (const npc of engaging) {
                npc.enterCombatState(session, actor);
                engagedAll.push(npc);
            }
        }
    }

    for (const session of fallbackSessions) {
        const res = engageNearby(session, session.actor, { world, now });
        for (const npc of res) engagedAll.push(npc);
    }
    return engagedAll;
}

function startAggroTicker(world = invoke('GameServer/World/World'), {
    setTicker = setInterval
} = {}) {
    if (!world || world.npcAggroTicker) return world?.npcAggroTicker;

    const ticker = setTicker(() => {
        tickLiveActors(world);
        invoke('GameServer/Npc/NpcWander').tick(world);
    }, 1000);
    ticker?.unref?.();
    world.npcAggroTicker = ticker;
    return ticker;
}

module.exports = {
    AGGRO_RADIUS,
    MAX_AGGRO_RADIUS: AggroRange.MAX_RANGE,
    aggroRadius,
    SPAWN_AGGRO_DELAY_MS,
    MAX_AGGRO_Z_DIFFERENCE,
    isHotBotSession,
    isLiveSession,
    isEligible,
    canEngage,
    engageNearby,
    armSpawnGrace,
    tickLiveActors,
    startAggroTicker
};
