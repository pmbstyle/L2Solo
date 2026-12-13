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

// Lisvus runs L2AttackableAI once per second. Sweep live actors at the same
// cadence: this catches both a bot entering range and a stationary actor
// whose nearby NPC has just completed its spawn grace, without doing a world
// grid scan for every movement interpolation frame.
function tickLiveActors(world = invoke('GameServer/World/World'), now = Date.now()) {
    return (world?.user?.sessions || [])
        .filter(isLiveSession)
        .flatMap((session) => {
            engageGuards(session, session.actor, world);
            return engageNearby(session, session.actor, { world, now });
        });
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
