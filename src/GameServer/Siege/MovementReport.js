'use strict';

const { position } = require('./Rules');
const windows = new Map();

// Keep one example per category, even if a late timer affects every party.
function record(session, kind, value, details) {
    const castle = session.playerSiegeCastle;
    if (!castle) return;
    let window = windows.get(castle);
    if (!window) windows.set(castle, window = { since: Date.now(), events: {} });
    const stat = window.events[kind] ||= { count: 0, max: -1 };
    stat.count++;
    if (value > stat.max) Object.assign(stat, { max: value, actor: session.actor.fetchName(), ...details });
}

function flush(castle, force = false) {
    const window = windows.get(castle);
    if (!window || !force && Date.now() - window.since < 30000) return;
    console.info('Siege movement :: castle=%d %s', castle, JSON.stringify(window.events));
    windows.delete(castle);
}

function observe(session, prior) {
    const actor = session.actor;
    const walking = actor.state.fetchWalkin();
    const speed = Math.round(walking ? actor.fetchCollectiveWalkSpd() : actor.fetchCollectiveRunSpd());
    if (prior?.speed !== speed || prior.walking !== walking) {
        const effects = invoke('GameServer/Effects/EffectStore').list(actor)
            .filter(effect => effect.type === 'debuff' || effect.stats?.runSpdMul || effect.stats?.runSpdAdd);
        console.info('Siege speed :: castle=%d bot=%s speed=%d walking=%s load=%d/%d effects=%s',
            session.playerSiegeCastle, actor.fetchName(), speed, walking, actor.backpack.fetchTotalLoad(),
            Math.round(actor.fetchMaxLoad()), effects.map(effect => effect.id).join(','));
    }
    const route = session.lastPathfinding;
    if (route?.routeUsable === false && prior?.failedRoute !== route) {
        record(session, 'failedRouteMs', route.elapsedMs || 0, { from: position(actor), to: route.requestedTo,
            strategy: route.strategy, reason: route.error || (route.movementRejected ? 'step rejected' : 'no route') });
    }
    return { speed, walking, failedRoute: route?.routeUsable === false ? route : null };
}

module.exports = { record, flush, observe };
