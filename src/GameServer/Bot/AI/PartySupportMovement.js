const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanClanSupportConstants', 'botAiPlanClanSupportCastPosition', 'botAiPlanClanSupportFollowCandidates',
    'botAiPlanClanSupportCastCandidates', 'botAiPlanClanSupportFilterRejections', 'botAiPlanClanSupportPushRejection',
    'botAiPlanClanSupportRoutePrecheck', 'botAiPlanClanSupportHazardSamples'
])();
const World = invoke('GameServer/World/World'), NpcAggro = invoke('GameServer/Npc/NpcAggro'), Geodata = invoke('GameServer/Geodata/GeodataEngine');
const { partyRadius: PARTY_RADIUS, targetDrift: TARGET_DRIFT, castRangeMargin: CAST_RANGE_MARGIN } = addon.botAiPlanClanSupportConstants();
const loc = (a) => ({ locX: Number(a.fetchLocX?.() ?? a.locX), locY: Number(a.fetchLocY?.() ?? a.locY), locZ: Number(a.fetchLocZ?.() ?? a.locZ) });
const visibleFrom = (h, t) => Math.abs(t.locZ - h.locZ) <= NpcAggro.MAX_AGGRO_Z_DIFFERENCE
    && Geodata.hasLineOfSight(h.locX, h.locY, h.locZ, t.locX, t.locY, t.locZ);

function anchorFor(session) {
    const owner = invoke('GameServer/Bot/AI/ClanCommandParty').followBody(session)?.actor;
    return session.clanCommandParty?.active
        ? invoke('GameServer/Bot/AI/ClanCommandParty').formationTarget(session.clanCommandParty.owner) || owner : owner;
}

function routeAllowed(session, bot, route, goal, { complete = true, endpointOnly = false } = {}) {
    const leader = anchorFor(session);
    if (!leader || session.partyCompanion !== true) return false;
    const anchor = loc(leader), from = loc(bot), goalLoc = loc(goal), routePts = route.map(loc);
    const pre = addon.botAiPlanClanSupportRoutePrecheck(from, anchor, routePts, goalLoc, Boolean(complete), NpcAggro.MAX_AGGRO_RADIUS);
    if (!pre.ok) return false;
    const waypoints = [from, ...routePts];
    return World.fetchNpcsInRadius(from.locX, from.locY, pre.scanRadius)
        .filter((npc) => NpcAggro.isEligible(npc, Infinity) && !npc.isDead?.())
        .every((npc) => {
            const hazard = loc(npc), reach = NpcAggro.aggroRadius(npc) + 64;
            const d0 = Math.hypot(from.locX - hazard.locX, from.locY - hazard.locY);
            const clearance = d0 < reach && visibleFrom(hazard, from) ? d0 : reach;
            const samples = addon.botAiPlanClanSupportHazardSamples(waypoints, goalLoc, hazard, clearance, NpcAggro.MAX_AGGRO_Z_DIFFERENCE, Boolean(endpointOnly));
            return !samples.some((p) => Geodata.hasLineOfSight(hazard.locX, hazard.locY, hazard.locZ, p.locX, p.locY, p.locZ));
        });
}

function selectDestination(session, bot, candidates) {
    const anchor = loc(anchorFor(session));
    return candidates.find((goal) => {
        const check = addon.botAiPlanClanSupportFilterRejections(session.supportRouteRejections || [], goal, anchor, Date.now());
        session.supportRouteRejections = check.rejections;
        return !check.rejected && routeAllowed(session, bot, [goal], goal, { endpointOnly: true });
    }) || null;
}

const castPosition = (from, target, range) => addon.botAiPlanClanSupportCastPosition(from, target, range);
const followDestination = (s, bot, formation) => selectDestination(s, bot, addon.botAiPlanClanSupportFollowCandidates(formation, loc(anchorFor(s))));
const supportDestination = (s, bot, target, range) => selectDestination(s, bot, addon.botAiPlanClanSupportCastCandidates(loc(bot), loc(target), loc(anchorFor(s)), range));

function routeGuard(session, bot, destination) {
    const goal = { ...destination };
    return (route, options) => {
        if (routeAllowed(session, bot, route, goal, options)) return true;
        if (session.followPlayerSession?.actor) {
            session.supportRouteRejections = addon.botAiPlanClanSupportPushRejection(session.supportRouteRejections || [], goal, loc(anchorFor(session)), Date.now());
        }
        return false;
    };
}

module.exports = { PARTY_RADIUS, TARGET_DRIFT, CAST_RANGE_MARGIN, castPosition, followDestination, supportDestination, routeGuard };
