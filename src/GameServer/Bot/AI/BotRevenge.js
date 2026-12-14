const addon = require('../../../NativeAddon').createRequiredLoader([
    'botRevengeConstants', 'botRevengeStillWanted', 'botRevengeAllowsPrecheck',
    'botRevengeAllowsContinued', 'botRevengeAllowsParticipation', 'botRevengePendingPrecheck',
    'botRevengePendingPostSpeak', 'botRevengeReady', 'botRevengeWarAlly',
    'botRevengeMeetGate', 'botRevengeProvocationTemplates', 'botRevengeSanitizeName',
    'botRevengeMeetOutcome', 'botRevengePlayerSeenGate', 'botRevengeOnAttackMemberEligible'
])();
const { speech: botText } = require('./BotSpeechLanguage');
const Memory = invoke('GameServer/Social/InteractionMemoryRuntime');
const Policy = require('../../Social/RevengePolicy');
const { hotStanding } = require('../../Social/PvpAggression');
const Threats = invoke('GameServer/Bot/AI/BotPvpThreats');
const Risk = invoke('GameServer/Bot/AI/BotPvpRisk');
const Arena = invoke('GameServer/World/ArenaCombatRules');
const Voice = invoke('GameServer/Bot/AI/BotChatVoice');
const Budget = invoke('GameServer/Bot/AI/BotPvpChat');
const Participation = invoke('GameServer/Bot/AI/BotConflictParticipation');
const EnemyMet = require('../Population/EnemyMet');
const Situations = require('../Situations');
const { seeded } = require('./TendencyRoll');

const { encounterMs: ENCOUNTER_MS } = addon.botRevengeConstants();
const NOTICE_RADIUS = Policy.NOTICE_RADIUS;
const isBotSession = (s) => String(s?.accountId || '').startsWith('bot_');

function relationTo(session, target, now) {
    const id = (actor) => ({ id: Number(actor.fetchId()), clanId: Number(actor.fetchClanId?.() || 0), partyId: actor.session?.coldLifeState?.party?.partyId });
    return Memory.assess(id(session.actor), id(target), {}, now);
}

function assessment(session, target, now, relation = relationTo(session, target, now)) {
    const standing = hotStanding(target);
    return Policy.evaluate(relation, Voice.profile(session), {
        ownKarma: hotStanding(session.actor).karma, targetKarma: standing.karma,
        targetFlagged: standing.flagged, war: relation.war?.mutual === true
    });
}

function stillWanted(session, objective, now) {
    if (objective.reason === 'revenge') {
        const roll = objective.revengeRoll === undefined ? Number.NaN : Number(objective.revengeRoll);
        return addon.botRevengeStillWanted('revenge', Number(assessment(session, objective.target, now).chance), roll, false);
    }
    const noFight = Policy.startsNoFight({
        ownKarma: hotStanding(session.actor).karma,
        war: invoke('GameServer/Clan/ClanWarRuntime').between(session.actor, objective.target).mutual === true
    });
    return addon.botRevengeStillWanted(String(objective.reason || ''), 0, 0, Boolean(noFight));
}

function eligible(session, target) {
    const bot = session?.actor;
    return !!bot && !!target && bot !== target && Threats.alive(bot) && Threats.alive(target)
        && !session.arenaEphemeral && !Arena.isArenaParticipant(bot) && !Arena.isArenaParticipant(target)
        && Arena.canInteract(bot, target) && !Threats.inPeace(bot) && !Threats.inPeace(target)
        && !Risk.sameParty(session, target.session) && !Risk.sameClan(bot, target);
}

function allows(session, target, now = Date.now()) {
    const objective = session?.pvpRevenge;
    if (!objective || objective.target !== target || !(objective.expiresAt > now) || !eligible(session, target)) return false;
    const mode = addon.botRevengeAllowsPrecheck(
        true, true, Number(objective.expiresAt), Number(now), true,
        Number(Threats.distance(session.actor, target)), Threats.PARTY_RADIUS, String(objective.reason || '')
    );
    if (mode === 'false') return false;
    if (mode === 'check_clan_war') return invoke('GameServer/Clan/ClanWarRuntime').between(session.actor, target).mutual;
    if (mode === 'check_continued') {
        const e = session.pvpEncounter, ownId = Number(session.actor.fetchId()), targetId = Number(target.fetchId());
        if (!e) return false;
        const ownRole = new Map(e.roles).get(ownId);
        return addon.botRevengeAllowsContinued(
            Number(e.expiresAt), Number(now), String(e.reason || ''),
            e.reason === 'clan_war' ? Boolean(invoke('GameServer/Clan/ClanWarRuntime').between(session.actor, target).mutual) : false,
            ownId, targetId, e.sides.map((s) => s.memberIds), ownRole === undefined ? undefined : String(ownRole)
        );
    }
    const valid = objective.startedAt ? true : Boolean(Participation.valid(objective.participation, objective.initiator, target, now));
    const wanted = objective.startedAt || !valid ? true : stillWanted(objective.initiator, objective, now);
    const dec = addon.botRevengeAllowsParticipation(
        Boolean(objective.startedAt), valid, wanted,
        Boolean(Participation.supports(objective.participation, session)),
        objective.initiator === session, Boolean(Risk.sameParty(session, objective.initiator))
    );
    if (dec.blockParticipation) objective.participation = { blocked: true };
    return dec.allowed;
}

function flushPending(session, now = Date.now()) {
    const pending = session?.pendingPvpProvocation;
    if (!pending) return false;
    if (pending.expiresAt <= now || session.pvpDefense || session.pvpRevenge
        || !['hunting', 'following', 'resting'].includes(session.plan)) {
        delete session.pendingPvpProvocation;
        return false;
    }
    const okElig = eligible(session, pending.target);
    const dist = okElig ? Number(Threats.distance(session.actor, pending.target)) : Infinity;
    const hasThreats = okElig && dist <= NOTICE_RADIUS ? Threats.context(session, now).threats.length > 0 : false;
    if (addon.botRevengePendingPrecheck(
        Number(pending.expiresAt), Number(now), false, false,
        String(session.plan), okElig, dist, NOTICE_RADIUS, hasThreats
    ) === 'clear') {
        delete session.pendingPvpProvocation;
        return false;
    }
    if (!stillWanted(session, pending, now) || !Participation.valid(pending.participation, session, pending.target, now)) {
        delete session.pendingPvpProvocation;
        return false;
    }
    if (!invoke('GameServer/Effects/EffectRestrictions').canUseBasicAction(session.actor)
        || !session.dataSendToOthers || !Budget.canSend(session, pending.reason, now)) return false;
    session.dataSendToOthers(invoke('GameServer/Network/Response').speak(session.actor, { kind: 0, text: pending.text }), session.actor);
    Budget.record(session, pending.reason, now);
    session.nextPvpChatAt = now + ENCOUNTER_MS;
    delete session.pendingPvpProvocation;
    const allyAllowed = pending.reason === 'clan_war'
        ? (member) => warAlly(member, session, pending.target)
        : (member) => Participation.supports(pending.participation, member) && (!pending.participation || Participation.available(member, now));
    const decision = pending.attack ? Risk.defenseDecision(session, [pending.target], { key: pending.key, allyAllowed }).action : '';
    if (!addon.botRevengePendingPostSpeak(Boolean(pending.attack), String(decision || ''))) return false;
    session.pvpRevenge = {
        target: pending.target, initiator: session, expiresAt: now + ENCOUNTER_MS,
        reason: pending.reason, participation: pending.participation, revengeRoll: pending.revengeRoll
    };
    return true;
}

const decisionKey = (session, target, reason, now) => [reason, Number(session.actor.fetchId()), Number(target.fetchId()), now];

function warAlly(member, initiator, target) {
    if (member === initiator) return true;
    const elig = isBotSession(member) && !member.partyCompanion && !member.followPlayerSession && !member.staticService
        && !member.arenaEphemeral && !member.pvpDefense && !member.pvpRevenge && !member.pvpEncounter && eligible(member, target);
    return elig && addon.botRevengeWarAlly({
        sameAsInitiator: false, isBot: true, partyCompanion: false, hasFollowPlayerSession: false,
        staticService: false, arenaEphemeral: false, hasPvpDefense: false, hasPvpRevenge: false,
        hasPvpEncounter: false, eligible: true,
        mutualWar: Boolean(invoke('GameServer/Clan/ClanWarRuntime').between(member.actor, target).mutual),
        distance: Number(Threats.distance(initiator.actor, member.actor)), partyRadius: Threats.PARTY_RADIUS
    });
}

function request(session, target, reason, lines, attack = true, now = Date.now(), rng = Math.random, revengeRoll = null) {
    if (session.pendingPvpProvocation || session.pvpDefense || session.pvpRevenge || !eligible(session, target)) return false;
    const participation = attack && reason !== 'clan_war' ? Participation.prepare(session, target, now, rng) : null;
    session.pendingPvpProvocation = {
        target, reason, attack: attack && !participation?.blocked && !participation?.deescalated,
        participation, revengeRoll, text: lines[Math.floor(rng() * lines.length)],
        key: decisionKey(session, target, reason, now), expiresAt: now + ENCOUNTER_MS
    };
    const started = flushPending(session, now);
    if (started || session.pendingPvpProvocation) invoke('GameServer/Bot/BotAI').promoteForPlayerInteraction(session, reason);
    return started;
}

function ready(session, reason) {
    return addon.botRevengeReady({
        isBot: isBotSession(session), arenaEphemeral: Boolean(session?.arenaEphemeral),
        staticService: Boolean(session?.staticService), partyCompanion: Boolean(session?.partyCompanion),
        hasPvpDefense: Boolean(session?.pvpDefense), hasPvpRevenge: Boolean(session?.pvpRevenge),
        aggressorsCount: Number(session?.pvpAggressors?.size || 0),
        hasPendingProvocation: Boolean(session?.pendingPvpProvocation),
        plan: String(session?.plan || ''), reason: String(reason || ''),
        clanWarEnabled: reason === 'clan_war' ? Boolean(require('../../Clan/ClanWarConfig').enabled) : false,
        hasFollowPlayerSession: Boolean(session?.followPlayerSession), hasPvpEncounter: Boolean(session?.pvpEncounter),
        canUseBasicAction: Boolean(session?.actor && invoke('GameServer/Effects/EffectRestrictions').canUseBasicAction(session.actor))
    });
}

function meet(session, target, { reason, roll, key, rng = seeded(String(key)) }, now = Date.now()) {
    if (!ready(session, reason)) return 'not_ready';
    if (!eligible(session, target)) return 'not_eligible';
    const gate = addon.botRevengeMeetGate(
        true, true, Number(Threats.distance(session.actor, target)), NOTICE_RADIUS, String(reason),
        reason === 'clan_war' ? Boolean(invoke('GameServer/Clan/ClanWarRuntime').between(session.actor, target).mutual) : false
    ) ?? null;
    if (gate) return gate;
    if (Risk.defenseDecision(session, [target], { key: decisionKey(session, target, reason, now) }).action !== 'fight') return 'outmatched';
    const name = addon.botRevengeSanitizeName(String(target.fetchName?.() || ''));
    const lines = addon.botRevengeProvocationTemplates(String(reason)).map((tpl) => botText(tpl, name));
    return addon.botRevengeMeetOutcome(request(session, target, reason, lines, true, now, rng, roll), Boolean(session.pendingPvpProvocation));
}

const counted = (outcome) => { Situations.note(`enemy_met:${outcome}`); return outcome; };

function fromSpot(command, now = Date.now()) {
    const World = invoke('GameServer/World/World');
    const holder = World.registeredActorById?.(Number(command.actorId)), peer = World.registeredActorById?.(Number(command.peerId));
    const session = holder?.session || holder?.actor?.session;
    return (!session?.actor || !peer?.actor) ? counted('no_body') : counted(meet(session, peer.actor, command, now));
}

function playerSeen(bot, player, now = Date.now()) {
    const session = bot?.session;
    if (!session || !isBotSession(session) || !player || player === bot || isBotSession(player.session)) return null;
    const stay = Number(session.nearSpot?.seq || 0), playerId = Number(player.fetchId());
    const gate = addon.botRevengePlayerSeenGate(
        true, true, true, false, false,
        session.playersMet ? Number(session.playersMet.stay) : undefined, stay,
        Boolean(session.playersMet?.ids?.has(playerId)), Number(session.playersMet?.ids?.size || 0)
    );
    if (gate === 'skip') return null;
    if (gate === 'capped') { Situations.note('enemy_met:player_capped'); return null; }
    if (gate === 'reset_and_add') session.playersMet = { stay, ids: new Set() };
    session.playersMet.ids.add(playerId);
    const relation = relationTo(session, player, now);
    if (!relation?.ready || (!relation.personal && relation.war?.mutual !== true)) return null;
    const met = EnemyMet.player({ botId: bot.fetchId(), playerId, stay, social: assessment(session, player, now, relation) });
    if (!met) return null;
    Situations.note(`enemy_met:${met.reason}`);
    return counted(meet(session, player, { ...met, key: `enemy_met:player:${bot.fetchId()}:${playerId}:${stay}` }, now));
}

function onAttack(attacker, target, now = Date.now(), rng = Math.random) {
    const session = attacker?.session;
    if (session?.pvpRevenge?.reason === 'continued_encounter' || !isBotSession(session) || !eligible(session, target)) return;
    let objective = session.pvpRevenge;
    if ((!objective && session.pvpDefense) || (objective && !allows(session, target, now))) return;
    const party = Threats.members(session);
    if (objective?.reason === 'clan_war') {
        objective.startedAt ||= now;
        objective.expiresAt = now + ENCOUNTER_MS;
        for (const member of party) if (member !== session && warAlly(member, session, target)) member.pvpRevenge = { ...objective, initiator: session };
        return;
    }
    if (!objective) {
        if (party.length < 2) return;
        objective = { target, initiator: session, reason: 'party_attack', participation: Participation.prepare(session, target, now, rng) };
        session.pvpRevenge = objective;
    }
    if (!objective.startedAt) {
        objective.startedAt = now;
        if (!Participation.valid(objective.participation, objective.initiator, target, now)) objective.participation = { blocked: true };
    }
    objective.expiresAt = now + ENCOUNTER_MS;
    for (const member of party) {
        const supports = Boolean(Participation.supports(objective.participation, member));
        const ok = supports && isBotSession(member) && member !== session && !member.staticService && !member.arenaEphemeral
            && (member.pvpRevenge === objective || !objective.participation || Participation.available(member, now))
            && eligible(member, target);
        if (!ok || !addon.botRevengeOnAttackMemberEligible({
            isBot: true, sameAsAttacker: false, participationSupports: true, staticService: false, arenaEphemeral: false,
            sameObjective: member.pvpRevenge === objective, hasParticipation: Boolean(objective.participation),
            participationAvailable: true, eligible: true,
            distance: Number(Threats.distance(member.actor, attacker)), partyRadius: Threats.PARTY_RADIUS,
            hasPvpDefense: Boolean(member.pvpDefense), hasPendingProvocation: Boolean(member.pendingPvpProvocation),
            canUseBasicAction: Boolean(invoke('GameServer/Effects/EffectRestrictions').canUseBasicAction(member.actor)),
            hasOtherRevenge: Boolean(member.pvpRevenge && member.pvpRevenge !== objective)
        })) continue;
        const joined = member.pvpRevenge !== objective;
        member.pvpRevenge = objective;
        member.nextPvpChatAt = Math.max(Number(member.nextPvpChatAt || 0), now + ENCOUNTER_MS);
        if (joined) invoke('GameServer/Bot/BotAI').promoteForPlayerInteraction(member, 'party_pvp_attack');
    }
}

module.exports = { decisionKey, request, flushPending, meet, fromSpot, playerSeen, onAttack, allows, eligible, ENCOUNTER_MS, NOTICE_RADIUS };
