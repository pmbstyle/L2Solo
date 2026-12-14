const TownPathfinder = invoke('GameServer/Bot/AI/TownPathfinder');
const TownRespawn = invoke('GameServer/World/TownRespawn');

const loadAddon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanTravelTownAt',
    'botAiPlanTravelDeferRetryAt',
    'botAiPlanTravelObserveRecovery',
    'botAiPlanTravelEscapeAfterFailure',
    'botAiPlanTravelRouteTown',
    'botAiPlanTravelInteractStep'
]);

const RETRY_MS = 60000;
const STUCK_MS = 120000;
const ESCAPE_COOLDOWN_MS = 600000;
const townNames = Object.values(TownRespawn.towns).map((town) => town.name);

const pointOf = (actor) => ({
    locX: Number(actor?.fetchLocX?.() ?? actor?.locX),
    locY: Number(actor?.fetchLocY?.() ?? actor?.locY),
    locZ: Number(actor?.fetchLocZ?.() ?? actor?.locZ)
});
const packState = (s) => ({ hasState: !!s, stateKey: String(s?.key || ''), seenAt: Number(s?.seenAt || 0), anchorX: Number(s?.anchor?.locX || 0), anchorY: Number(s?.anchor?.locY || 0), anchorZ: Number(s?.anchor?.locZ || 0), stalledAt: Number(s?.stalledAt || 0), failures: Number(s?.failures || 0) });

function applyRecovery(session, res, attempt) {
    if (res.reset) session.townTravelRecovery = { key: res.key, anchor: { locX: res.anchorX, locY: res.anchorY, locZ: res.anchorZ }, stalledAt: res.stalledAt, seenAt: res.seenAt, failures: res.failures };
    else { session.townTravelRecovery.seenAt = res.seenAt; session.townTravelRecovery.failures = res.failures; }
    if (res.updateAttempt) session.townTravelRecovery.lastAttempt = attempt;
    return session.townTravelRecovery;
}

function townAt(actor, { useServiceSpawns = true } = {}) {
    const pt = pointOf(actor);
    const measured = Number.isFinite(pt.locX) && Number.isFinite(pt.locY) ? TownPathfinder.getTown(pt) : null;
    const respawns = Object.values(TownRespawn.towns).map((t) => ({ name: String(t.name), locX: Number(t.locX), locY: Number(t.locY), locZ: Number(t.locZ) }));
    const serviceSpawns = useServiceSpawns ? invoke('GameServer/Bot/Economy/TownServiceCatalog').rows().map((r) => ({ town: String(r.town), locX: Number(r.locX), locY: Number(r.locY), locZ: Number(r.locZ) })) : [];
    return loadAddon().botAiPlanTravelTownAt({ x: pt.locX, y: pt.locY, z: pt.locZ, polyName: measured?.name ?? undefined, polyZ: Number(measured?.center?.locZ ?? 0), respawns, serviceSpawns }) ?? null;
}

function defer(session, bot, reason, now = Date.now()) {
    void reason;
    session.townTravelRetryAt = loadAddon().botAiPlanTravelDeferRetryAt(now, Number(bot?.fetchId?.() || 0));
    bot?.automation?.abortAll?.(bot);
}

function observeRecovery(session, bot, key, suspended = false, now = Date.now()) {
    const pt = pointOf(bot);
    return applyRecovery(session, loadAddon().botAiPlanTravelObserveRecovery({ state: packState(session.townTravelRecovery), px: pt.locX, py: pt.locY, pz: pt.locZ, key: String(key), suspended: !!suspended, now }));
}

function escapeAfterFailure(session, bot, key, attempt, now = Date.now()) {
    const pt = pointOf(bot);
    const cur = session.townTravelRecovery;
    const out = loadAddon().botAiPlanTravelEscapeAfterFailure({ state: packState(cur), px: pt.locX, py: pt.locY, pz: pt.locZ, key: String(key), attemptMatches: !!cur && cur.lastAttempt === attempt, now, lastEmergencyAt: session.townEmergencyEscapeAt != null ? Number(session.townEmergencyEscapeAt) : undefined });
    applyRecovery(session, out.state, attempt);
    return out.escape;
}

function routeTown(from, to) {
    return loadAddon().botAiPlanTravelRouteTown(townAt(from) ?? undefined, Number(from.locX), Number(from.locY), to?.town != null ? String(to.town) : undefined, Number(to?.locX ?? 0), Number(to?.locY ?? 0), townNames) ?? null;
}

function interact(state, bot, ready, now = Date.now()) {
    const step = loadAddon().botAiPlanTravelInteractStep(!!ready, state.interactionReadyAt != null ? Number(state.interactionReadyAt) : undefined, Number(bot?.fetchId?.() || 0), now);
    if (step.clear) delete state.interactionReadyAt;
    else if (step.setReadyAt != null) { bot?.automation?.abortAll?.(bot); state.interactionReadyAt = step.setReadyAt; }
    return step.result;
}

module.exports = { RETRY_MS, STUCK_MS, ESCAPE_COOLDOWN_MS, pointOf, townAt, routeTown, defer, interact, observeRecovery, escapeAfterFailure };
