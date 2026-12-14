const PartyAwareness = invoke('GameServer/Bot/AI/PartyAwareness');
const NpcObjectIndex = require('../../World/NpcObjectIndex');

const loadAddon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanTravelPartyCombatFightingCorpse',
    'botAiPlanTravelPartyCombatEval'
]);

const world = () => invoke('GameServer/World/World');
const actorId = (actor) => Number(actor?.fetchId?.() || 0) || null;
const isAlive = (session) => !!session?.actor && session.actor.fetchIsOnline?.() === true && !session.actor.isDead?.();
const partySessions = (leaderSession, options) => PartyAwareness.partySessions(leaderSession, options);
const npcById = (id) => (Number(id || 0) ? NpcObjectIndex.find(world(), Number(id)) : null);
const isHostileNpc = (npc) => !!npc && npc.fetchAttackable?.() === true && npc.isDead?.() !== true;
const CORPSE_COMBAT_DANGER_DISTANCE = 1400;

function fightingCorpse(npc, corpse) {
    return loadAddon().botAiPlanTravelPartyCombatFightingCorpse({
        hostileOk: isHostileNpc(npc), combats: npc?.state?.fetchCombats?.() === true, stateAttack: npc?.fetchStateAttack?.() === true,
        destId: Number(npc?.fetchDestId?.() || 0), corpseId: Number(actorId(corpse) || 0),
        nx: Number(npc?.fetchLocX?.() || 0), ny: Number(npc?.fetchLocY?.() || 0),
        cx: Number(corpse?.fetchLocX?.() || 0), cy: Number(corpse?.fetchLocY?.() || 0),
        heightOk: !!corpse && !!npc && PartyAwareness.withinCombatHeight(corpse, npc)
    });
}

function corpseUnderAttack(corpse) {
    return world().fetchNpcsInRadius(corpse.fetchLocX(), corpse.fetchLocY(), CORPSE_COMBAT_DANGER_DISTANCE).some((npc) => fightingCorpse(npc, corpse));
}

function activeActionTarget(session) {
    const actor = session?.actor, state = actor?.state;
    if (!state?.fetchHits?.() && !state?.fetchCasts?.()) return null;
    const target = npcById(actor?.fetchDestId?.());
    return isHostileNpc(target) && PartyAwareness.withinCombatHeight(actor, target) ? target : null;
}

function combatState(leaderSession, options = {}) {
    const anchor = options.observer || leaderSession;
    const separated = !!anchor?.actor && !PartyAwareness.withinPartyDefenseRange(leaderSession, anchor.actor);
    const observer = options.observer || (separated ? anchor : undefined);
    const members = partySessions(leaderSession, { includeDead: true }).filter((s) => PartyAwareness.withinPartyDefenseRange(leaderSession, s.actor, observer));
    const living = members.filter(isAlive);
    const pull = leaderSession?.partyPullState || {};
    const ignoreTargetIds = (options.ignoreTargetIds || []).map((id) => Number(id || 0)).filter(Boolean);
    const threat = separated ? PartyAwareness.findThreatTargetingParty(leaderSession, { observer }) : PartyAwareness.findThreatTargetingPartyProjected(leaderSession);
    const leaderTargetId = options.ignoreLeaderSelection || separated ? 0 : Number(PartyAwareness.leaderCombatTargetId(leaderSession) || 0);
    const livingTargets = living.map((s, idx) => ({ idx, session: s, target: activeActionTarget(s) }));
    const fallen = members.filter((m) => !isAlive(m));
    let corpseNpc = null;
    if (fallen.length > 0) {
        const fallenById = new Map(fallen.map((m) => [actorId(m.actor), m.actor]));
        corpseNpc = (world().npc?.spawns || []).find((npc) => {
            const corpse = fallenById.get(Number(npc.fetchDestId?.()));
            return corpse && fightingCorpse(npc, corpse) && !ignoreTargetIds.includes(actorId(npc));
        }) || null;
    }
    const ev = loadAddon().botAiPlanTravelPartyCombatEval({
        pullActive: ['approach', 'aggro', 'return'].includes(pull.phase), pullerId: Number(pull.pullerId || 0), pullTargetId: Number(pull.targetId || 0),
        ignoreTravellingPuller: options.ignoreTravellingPuller === true, ignoreLeaderSelection: !!options.ignoreLeaderSelection, separated,
        ignoreTargetIds, hasThreat: !!threat?.actor, threatActorId: Number(actorId(threat?.actor) || 0), threatTargetId: Number(threat?.targetId || 0),
        leaderTargetId,
        livingActions: livingTargets.filter((x) => x.target).map((x) => ({ memberIdx: x.idx, memberActorId: Number(actorId(x.session.actor) || 0), targetId: Number(actorId(x.target) || 0) })),
        corpseAttackerId: corpseNpc ? Number(actorId(corpseNpc) || 0) : undefined
    });
    if (!ev.active) return { active: false, reason: null, target: null };
    if (ev.source === 'threat') return { active: true, reason: ev.reason, target: threat.actor };
    if (ev.source === 'leader') return { active: true, reason: ev.reason, target: npcById(leaderTargetId) };
    if (ev.source === 'member') return { active: true, reason: ev.reason, target: livingTargets[ev.memberIdx].target, memberSession: livingTargets[ev.memberIdx].session };
    return { active: true, reason: ev.reason, target: corpseNpc };
}

module.exports = { partySessions, corpseUnderAttack, combatState, isActive: (leaderSession, options) => combatState(leaderSession, options).active };
