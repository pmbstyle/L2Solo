const CompanionNavigationRecovery = invoke('GameServer/Bot/AI/CompanionNavigationRecovery');
const TownGatekeeperCatalog = invoke('GameServer/Bot/AI/TownGatekeeperCatalog');
const TownNpcApproach = invoke('GameServer/Bot/AI/TownNpcApproach');
const TownNpcBodies = invoke('GameServer/Bot/AI/TownNpcBodies');
const TownRespawn = invoke('GameServer/World/TownRespawn');
const TownTransitPolicy = invoke('GameServer/Bot/AI/TownTransitPolicy');

const loadAddon = require('../../../NativeAddon').createRequiredLoader(['botAiPlanTravelCompTransitEvalTick']);
const RETRY_DELAY_MS = 5000;
const pointOf = (actor) => ({ locX: Number(actor?.fetchLocX?.() ?? actor?.locX ?? 0), locY: Number(actor?.fetchLocY?.() ?? actor?.locY ?? 0), locZ: Number(actor?.fetchLocZ?.() ?? actor?.locZ ?? 0) });

function townCenter(name) {
    const town = Object.values(TownRespawn.towns || {}).find((candidate) => candidate.name === name);
    return town ? { locX: town.locX, locY: town.locY, locZ: town.locZ } : null;
}

function context(bot, leader, options = {}) {
    const botLoc = pointOf(bot), leaderLoc = pointOf(leader);
    if (!TownTransitPolicy.townAt(botLoc) || !TownTransitPolicy.townAt(leaderLoc)) return null;
    const sourceGatekeeper = TownGatekeeperCatalog.targetNear(botLoc, options);
    const targetGatekeeper = TownGatekeeperCatalog.targetNear(leaderLoc, options);
    if (!sourceGatekeeper || !targetGatekeeper || sourceGatekeeper.town === targetGatekeeper.town) return null;
    const destination = townCenter(targetGatekeeper.town);
    return destination ? { sourceTown: sourceGatekeeper.town, targetTown: targetGatekeeper.town, gatekeeper: sourceGatekeeper, destination } : null;
}

function sameTown(bot, leader, options = {}) {
    const a = TownGatekeeperCatalog.targetNear(pointOf(bot), options), b = TownGatekeeperCatalog.targetNear(pointOf(leader), options);
    return !!a && !!b && a.town === b.town;
}

function clear(session) {
    if (!session) return;
    delete session.companionTownTransit;
    TownNpcApproach.reset(session);
    CompanionNavigationRecovery.clear(session);
}

function start(session, bot, leader, options = {}) {
    if (!session || !bot || !leader) return false;
    const transit = context(bot, leader, options);
    if (!transit) return false;
    session.companionTownTransit = { ...transit, startedAt: Date.now(), retryAt: 0 };
    TownNpcApproach.reset(session);
    CompanionNavigationRecovery.clear(session);
    return true;
}

function tick(session, bot, leader, options = {}) {
    const addon = loadAddon(), now = Date.now();
    let transit = session?.companionTownTransit;
    const current = context(bot, leader, options);
    const pack = (navStatus) => ({ now, hasTransit: !!transit, transitSource: String(transit?.sourceTown || ''), transitTarget: String(transit?.targetTown || ''), transitRetryAt: Number(transit?.retryAt || 0), hasCurrent: !!current, curSource: String(current?.sourceTown || ''), curTarget: String(current?.targetTown || ''), approachReady: false, interacted: false, navStatus });
    const ev1 = addon.botAiPlanTravelCompTransitEvalTick(pack(undefined));
    if (ev1.action === 'none') return { handled: false };
    if (ev1.action === 'clear') { clear(session); return { handled: false, completed: true }; }
    if (ev1.action === 'restart') { clear(session); start(session, bot, leader, options); transit = session.companionTownTransit; }
    else if (ev1.action === 'start') { if (!start(session, bot, leader, options)) return { handled: false }; transit = session.companionTownTransit; }
    if (ev1.action === 'waiting') return { handled: true, status: 'waiting', transit };
    const approach = TownNpcApproach.planOpen(session, bot, transit.gatekeeper, 'intertown_gatekeeper', { bodiesNear: TownNpcBodies.seenBy(bot) });
    const interacted = TownTransitPolicy.interact(transit, bot, approach?.ready === true);
    const ev2 = addon.botAiPlanTravelCompTransitEvalTick({ ...pack(undefined), approachReady: approach?.ready === true, interacted: !!interacted });
    if (ev2.action === 'interacting') return { handled: true, status: 'interacting', transit };
    if (ev2.action === 'teleport') {
        const destination = { ...transit.destination };
        clear(session);
        (options.teleportTo || invoke('GameServer/Actor/Generics/TeleportTo'))(session, bot, destination);
        return { handled: true, status: 'teleported', completed: true, destination };
    }
    const navigation = CompanionNavigationRecovery.move(session, bot, approach?.destination || transit.gatekeeper, 'intertown_gatekeeper', { targetActor: null, arrivalRadius: approach?.arrivalRadius || 300 });
    const ev3 = addon.botAiPlanTravelCompTransitEvalTick(pack(String(navigation.status || '')));
    if (ev3.action === 'exhausted') {
        TownNpcApproach.reset(session);
        transit.retryAt = ev3.retryAt;
        CompanionNavigationRecovery.clear(session);
    }
    return { handled: true, status: navigation.status, transit };
}

module.exports = { RETRY_DELAY_MS, clear, context, sameTown, start, tick, townCenter };
