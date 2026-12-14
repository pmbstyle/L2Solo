const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAvailReasonTemplate', 'botAvailSocialRefusal', 'botAvailDecideReason',
    'botAvailRankList', 'botAvailFilterCatalog'
])();
const { speech: botText } = require('./BotSpeechLanguage');
const BotSocialMemory = invoke('GameServer/Bot/AI/BotSocialMemory');
const BotServiceIdentity = invoke('GameServer/Bot/AI/BotServiceIdentity');
const SpeckMath = invoke('GameServer/SpeckMath');
const InteractionMemory = invoke('GameServer/Social/InteractionMemoryRuntime');
const PlayerPartyRelationship = require('../../Social/PlayerPartyRelationship');

const actorLocation = (actor) => ({ locX: actor.fetchLocX(), locY: actor.fetchLocY(), locZ: actor.fetchLocZ() });
const distance = (a, b) => (!a || !b ? null : new SpeckMath.Point3D(a.locX, a.locY, a.locZ).distance(new SpeckMath.Point3D(b.locX, b.locY, b.locZ)));
const reasonText = (reason) => botText(typeof reason === 'string' ? addon.botAvailReasonTemplate(reason) : reason);
const socialRefusal = (memory) => addon.botAvailSocialRefusal(Number(memory?.trust || 0), Number(memory?.hostility || 0)) ?? null;

function clanIdOf(subject) {
    if (subject?.actor?.fetchClanId) return Number(subject.actor.fetchClanId()) || 0;
    if (subject?.fetchClanId) return Number(subject.fetchClanId()) || 0;
    return Number(subject?.clanId || subject?.stats?.clanId || 0);
}

function subjectName(subject) {
    if (subject?.actor?.fetchName) return String(subject.actor.fetchName());
    if (subject?.fetchName) return String(subject.fetchName());
    return String(subject?.name || subject?.characterName || '');
}

function subjectId(subject) {
    if (subject?.actor?.fetchId) return Number(subject.actor.fetchId()) || 0;
    if (subject?.fetchId) return Number(subject.fetchId()) || 0;
    return Number(subject?.characterId || subject?.id || 0);
}

function sameClan(player, botSubject) {
    const playerClanId = clanIdOf(player);
    if (playerClanId === 0) return false;
    if (botSubject?.actor || botSubject?.fetchClanId) return playerClanId === clanIdOf(botSubject);
    const clan = invoke('GameServer/Clan/ClanService').findById(playerClanId);
    const botId = subjectId(botSubject);
    return botId > 0 && !!clan?.members?.some((m) => Number(m.id) === botId);
}

function emptyResult(playerSession, botSubject, options = {}) {
    const legacy = options.loadMemory === false
        ? BotSocialMemory.peekSnapshot(playerSession, botSubject)
        : BotSocialMemory.getSnapshot(playerSession, botSubject);
    const sourceId = subjectId(botSubject), targetId = subjectId(playerSession);
    const at = options.timestamp ?? Date.now();
    const botSession = botSubject?.actor ? botSubject : botSubject?.session;
    const aggressor = botSession?.pvpAggressors?.get(targetId);
    const relation = Number.isSafeInteger(sourceId) && sourceId > 0 && Number.isSafeInteger(targetId) && targetId > 0
        ? InteractionMemory.assess({ id: sourceId, clanId: clanIdOf(botSubject) }, { id: targetId, clanId: clanIdOf(playerSession) },
            { attackingMe: !!aggressor && at >= aggressor.at && at - aggressor.at <= invoke('GameServer/Bot/AI/BotPvpThreats').MEMORY_MS }, at)
        : null;
    const shared = PlayerPartyRelationship.combine(legacy, relation);
    const memory = shared.memory;
    return {
        available: false,
        reason: 'missing_actor',
        reasonText: reasonText('missing_actor'),
        distance: null,
        clanmate: false,
        clanLeader: false,
        relationship: shared.reason === 'relationship_hostile' ? 'hostile' : BotSocialMemory.relationship(memory),
        memory,
        sharedRelationship: shared.relation,
        relationshipReason: shared.reason
    };
}

function applyDecision(result, playerSession, subject, options, botLevel, playerLevel, alreadyGrouped) {
    const staticService = BotServiceIdentity.isStaticService(subject);
    const constParty = options.constParty === true;
    const constPartyCurrent = !staticService && constParty
        ? Boolean(invoke('GameServer/Bot/AI/ConstPartySession').isCurrent(playerSession, subject))
        : false;
    const dec = addon.botAvailDecideReason({
        staticService,
        constParty,
        constPartyCurrent,
        clanLeader: Boolean(result.clanLeader),
        alreadyGrouped: Boolean(alreadyGrouped),
        relationshipReason: result.relationshipReason ? String(result.relationshipReason) : undefined,
        memoryTrust: Number(result.memory?.trust || 0),
        memoryHostility: Number(result.memory?.hostility || 0),
        botLevel: Number(botLevel),
        playerLevel: Number(playerLevel)
    });
    result.available = dec.available;
    result.reason = dec.reason;
    result.reasonText = botText(dec.reasonTemplate);
    return result;
}

const BotAvailability = {
    socialRefusal,
    reasonText,

    evaluate(playerSession, botSession, options = {}) {
        const player = playerSession?.actor, bot = botSession?.actor;
        const result = emptyResult(playerSession, botSession, options);
        if (!player || !bot) return result;
        result.distance = distance(actorLocation(player), actorLocation(bot));
        result.clanmate = sameClan(player, bot);
        result.clanLeader = invoke('GameServer/Bot/AI/ClanLeaderPartyInvite').isLeaderFor(playerSession, botSession);
        const grouped = Boolean(botSession.hotBackgroundPartyId || botSession.hotCompetitionCommit
            || botSession.coldLifeState?.party?.partyId || botSession.partyCompanion || botSession.followPlayerSession);
        return applyDecision(result, playerSession, botSession, options, bot.fetchLevel(), player.fetchLevel(), grouped);
    },

    evaluateState(playerSession, state, options = {}) {
        const player = playerSession?.actor;
        const result = emptyResult(playerSession, state, options);
        const timestamp = Number(options.timestamp ?? Date.now());
        if (!player || !state) return result;
        result.distance = distance(actorLocation(player), state.activity === 'traveling'
            ? invoke('GameServer/Bot/Population/ColdTrip').positionAt(state, timestamp) : state.loc);
        result.clanmate = sameClan(player, state);
        result.clanLeader = invoke('GameServer/Bot/AI/ClanLeaderPartyInvite').isLeaderFor(playerSession, state);
        const grouped = Boolean(state.party?.partyId || state.partyId || state.stats?.backgroundPartyId
            || state.stats?.playerPartyTakeover?.playerId);
        return applyDecision(result, playerSession, state, options, Number(state.level || 1), player.fetchLevel(), grouped);
    },

    listForPlayer(playerSession, botSessions) {
        const rows = botSessions
            .filter((s) => s.actor && !BotServiceIdentity.isStaticService(s))
            .filter((s) => !(s.partyCompanion === true && s.followPlayerSession === playerSession))
            .map((session) => ({ session, bot: session.actor, availability: this.evaluate(playerSession, session) }));
        const order = addon.botAvailRankList(rows.map((r, index) => ({
            index, available: Boolean(r.availability.available),
            distance: r.availability.distance ?? undefined
        })));
        return order.map((i) => rows[i]);
    },

    catalogForPlayer(playerSession, botSessions = [], lifeStates = []) {
        const hotList = botSessions || [], coldList = lifeStates || [];
        const filtered = addon.botAvailFilterCatalog(
            hotList.map((s) => ({
                id: subjectId(s), name: subjectName(s),
                eligible: Boolean(s?.actor && !BotServiceIdentity.isStaticService(s)
                    && !(s.partyCompanion === true && s.followPlayerSession === playerSession))
            })),
            coldList.map((st) => ({
                id: subjectId(st), name: subjectName(st),
                eligible: Boolean(st && !BotServiceIdentity.isStaticService(st))
            }))
        );
        return [
            ...filtered.hotIndices.map((i) => {
                const session = hotList[i];
                return { session, state: session.coldLifeState || null, subject: session.actor,
                    name: subjectName(session), level: Number(session.actor.fetchLevel?.() || 1), phase: 'hot' };
            }),
            ...filtered.coldIndices.map((i) => {
                const state = coldList[i];
                return { session: null, state, subject: state,
                    name: subjectName(state), level: Number(state.level || 1), phase: 'cold' };
            })
        ];
    }
};

module.exports = BotAvailability;
