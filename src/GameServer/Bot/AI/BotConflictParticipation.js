const addon = require('../../../NativeAddon').createRequiredLoader(['botAiCombatConflictSidesMatch', 'botAiCombatConflictSupports'])();
const Policy = require('../../Social/ConflictParticipationPolicy'), Memory = invoke('GameServer/Social/InteractionMemoryRuntime');
const Threats = invoke('GameServer/Bot/AI/BotPvpThreats'), Voice = invoke('GameServer/Bot/AI/BotChatVoice');

const id = (session) => Number(session?.actor?.fetchId?.() || 0), partyId = (session) => session?.coldLifeState?.party?.partyId || null;
const autonomous = (session) => String(session?.accountId || '').startsWith('bot_') && !session.partyCompanion;
const available = (session, now) => autonomous(session) && session.aiActive !== false && !session.staticService && !session.arenaEphemeral
    && ['hunting', 'following', 'resting'].includes(session.plan) && !session.pvpDefense && !session.pvpRevenge && !session.pendingPvpProvocation
    && !Threats.context(session, now).threats.length && invoke('GameServer/Effects/EffectRestrictions').canUseBasicAction(session.actor);

function side(principal, now, decisions = true) {
    const grouped = autonomous(principal) && partyId(principal) && partyId(principal) !== 'forming';
    const sessions = (grouped ? Threats.members(principal) : [principal]).filter((s) => Threats.alive(s.actor) && Threats.distance(s.actor, principal.actor) <= Threats.PARTY_RADIUS);
    if (!sessions.includes(principal)) sessions.push(principal);
    if (sessions.length > 9) return null;
    const members = sessions.map((s) => ({ characterId: id(s), ...(decisions ? { persona: Voice.profile(s), canParticipate: available(s, now) } : {}) }));
    return { principal: members.find((s) => s.characterId === id(principal)), members, party: grouped ? { partyId: partyId(principal), leaderId: Number(principal.coldLifeState?.party?.leaderId || 0) } : null };
}

function prepare(session, target, now, rng) {
    if (!autonomous(session)) return null;
    const sides = [side(session, now), side(target.session || { actor: target }, now)];
    if (sides.some((s) => !s)) return { blocked: true };
    const { roles, deescalated } = Policy.select(sides, Memory, (s) => s.persona, rng, now);
    return { at: now, deescalated, participants: [...roles].map(([pid, role]) => ({ id: pid, role })),
        sides: sides.map((s) => ({ principalId: s.principal.characterId, partyId: s.party?.partyId || null, leaderId: s.party?.leaderId || 0, memberIds: s.members.map((m) => m.characterId).sort((a, b) => a - b) })) };
}

const snapCur = (s) => s ? { valid: true, principalId: s.principal.characterId, partyId: s.party?.partyId || undefined, leaderId: s.party?.leaderId || 0, memberIds: s.members.map((m) => m.characterId) } : { valid: false, principalId: 0, partyId: undefined, leaderId: 0, memberIds: [] };
const valid = (episode, session, target, now) => !episode ? true : episode.blocked ? false : addon.botAiCombatConflictSidesMatch(
    episode.sides.map((b) => ({ valid: true, principalId: b.principalId, partyId: b.partyId || undefined, leaderId: b.leaderId || 0, memberIds: b.memberIds })),
    [session, target.session || { actor: target }].map((p) => snapCur(side(p, now, false))));
const supports = (episode, member) => !episode ? true : (episode.blocked || episode.deescalated) ? false : addon.botAiCombatConflictSupports(false, false,
    Float64Array.from(episode.sides[0].memberIds), Float64Array.from(episode.participants, (p) => p.id), episode.participants.map((p) => p.role), id(member));

module.exports = { prepare, valid, supports, side, autonomous, available };
