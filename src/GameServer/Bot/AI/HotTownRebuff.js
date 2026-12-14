const BotBuffs = invoke('GameServer/Bot/AI/BotBuffs');
const Rebuff = invoke('GameServer/Bot/AI/Rebuff');
const EffectStore = invoke('GameServer/Effects/EffectStore');
const TownPathfinder = invoke('GameServer/Bot/AI/TownPathfinder');
const TownRespawn = invoke('GameServer/World/TownRespawn');

const loadAddon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanTravelRebuffEvalVisit',
    'botAiPlanTravelRebuffCanRaiseBuffEnded'
]);

const GUIDE_TOWN_RADIUS = BotBuffs.GUIDE_TOWN_RADIUS;
const TOWN_CENTER_RADIUS = 1500;
const GUIDE_CORE_RADIUS = 1500;
const pointOf = (actor) => ({ locX: Number(actor?.fetchLocX?.() ?? actor?.locX ?? 0), locY: Number(actor?.fetchLocY?.() ?? actor?.locY ?? 0), locZ: Number(actor?.fetchLocZ?.() ?? actor?.locZ ?? 0) });
const guideInReach = (point, guide) => BotBuffs.guideInReach(pointOf(point), guide);

function nearGuide(point, BotAI) {
    const at = pointOf(point);
    const guide = BotAI?.getClosestNewbieGuide?.(at.locX, at.locY);
    return guideInReach(at, guide) ? guide : null;
}

const tripGuide = (session, actor, BotAI) => (Number(session?.newbieGuideRetryAt || 0) > Date.now() ? null : nearGuide(actor, BotAI));

function currentVisit(actor, BotAI) {
    const eligible = !!BotBuffs.isNewbieEligible(actor);
    const pt = eligible ? pointOf(actor) : null;
    const guide = pt ? nearGuide(pt, BotAI) : null;
    const town = guide ? TownRespawn.getClosestTown(pt.locX, pt.locY, pt.locZ) : null;
    const res = loadAddon().botAiPlanTravelRebuffEvalVisit({
        eligible, bx: Number(pt?.locX || 0), by: Number(pt?.locY || 0),
        hasGuide: !!guide, guideId: Number(guide?.npcSelfId || 0), guideName: String(guide?.name || ''),
        guideX: Number(guide?.locX || 0), guideY: Number(guide?.locY || 0), guideInReach: !!guide,
        insidePoly: !!pt && !!guide && !!TownPathfinder.isInsideTown(pt),
        hasTown: !!town, townName: String(town?.name || ''), townX: Number(town?.locX || 0), townY: Number(town?.locY || 0)
    });
    return res.valid ? { key: res.key, guide, town: res.town ?? null } : null;
}

function syncVisit(session, actor, BotAI) {
    const visit = currentVisit(actor, BotAI);
    if (!visit && session) delete session.hotTownRebuffCompletedVisitKey;
    return visit;
}

const needsVisit = (session, visit) => !!visit && session?.hotTownRebuffCompletedVisitKey !== visit.key;

function markCompleted(session, actor, BotAI, key = null) {
    if (!session) return null;
    const visitKey = key || currentVisit(actor, BotAI)?.key || null;
    if (!visitKey) return null;
    session.hotTownRebuffCompletedVisitKey = visitKey;
    return visitKey;
}

function buffEnded(actor, timestamp = Date.now()) {
    const session = invoke('GameServer/Bot/BotManager').findSessionById(actor?.fetchId?.());
    const Events = invoke('GameServer/Bot/AI/DecisionEvents');
    const can = !!session && loadAddon().botAiPlanTravelRebuffCanRaiseBuffEnded(
        session.actor === actor, !!session.followPlayerSession, !!session.partyCompanion, !!session.hotBackgroundPartyId,
        !!BotBuffs.buffedAt(EffectStore.list(actor), timestamp), !!Events.inBag(session, 'buffs_expired'),
        !!invoke('GameServer/Bot/Situations').raised(Events.statsFor(session), 'rebuff')
    );
    if (!can) return false;
    Events.raiseDecision(session, 'buffs_expired');
    return true;
}

function takeAnswer(session, via) {
    const Events = invoke('GameServer/Bot/AI/DecisionEvents');
    const stats = Events.statsFor(session), answer = Rebuff.pending(stats, via);
    if (answer) Events.replaceStats(session, { ...stats, rebuff: Rebuff.done(answer) });
    return answer;
}

module.exports = { buffEnded, takeAnswer, GUIDE_CORE_RADIUS, GUIDE_TOWN_RADIUS, TOWN_CENTER_RADIUS, currentVisit, guideInReach, markCompleted, nearGuide, needsVisit, syncVisit, tripGuide };
