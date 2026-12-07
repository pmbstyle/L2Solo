const { speech: botText } = require('./BotSpeechLanguage');
const Threats = invoke('GameServer/Bot/AI/BotPvpThreats');
const Risk = invoke('GameServer/Bot/AI/BotPvpRisk');
const Revenge = invoke('GameServer/Bot/AI/BotRevenge');
const Voice = invoke('GameServer/Bot/AI/BotChatVoice');
const InteractionMemory = invoke('GameServer/Social/InteractionMemoryRuntime');
const ResourceCompetition = require('../../Social/ResourceCompetitionPolicy');
const { hotStanding } = require('../../Social/PvpAggression');

const CLAIM_MS = 15000;
const COOLDOWN_MS = 120000;
const claims = new WeakMap();
const { randomUUID } = require('crypto');

function attackChance(session, opponent, now = Date.now()) {
    const sourceId = Number(session?.actor?.fetchId?.()), targetId = Number(opponent?.fetchId?.());
    if (!Number.isSafeInteger(sourceId) || sourceId <= 0 || !Number.isSafeInteger(targetId) || targetId <= 0) return 0;
    const relation = InteractionMemory.assess({ id: sourceId }, { id: targetId }, {}, now), target = hotStanding(opponent);
    return ResourceCompetition.escalationChance(Voice.profile(session), relation, { ownKarma: hotStanding(session.actor).karma,
        targetKarma: target.karma, targetFlagged: target.flagged, war: relation.war?.mutual === true });
}

// Called when an accepted swing/cast begins, with a damage fallback for
// summons and secondary skill targets. Selection and NPC proximity grant no claim.
function record(source, mob, now = Date.now(), rng = Math.random) {
    if (mob?.fetchKind?.() !== 'Monster' || mob.fetchIsRaidBoss?.() || mob.minionBossObjectId ||
        mob.state?.fetchDead?.() || mob.fetchHp?.() <= 0) return false;
    const attacker = Threats.character(source);
    if (!attacker?.session || !Threats.alive(attacker)) return false;
    let claim = claims.get(mob);
    if (!claim || now - claim.at > CLAIM_MS || !Threats.alive(claim.owner) ||
        claim.owner.session?.actor !== claim.owner) {
        claims.set(mob, { owner: attacker, at: now, considered: false });
        return false;
    }
    if (claim.owner === attacker) { claim.at = now; return false; }
    const session = claim.owner.session;
    if (!claim.memoryEvent && !claim.memoryConsidered && String(session.accountId || '').startsWith('bot_') &&
        !session.staticService && !session.arenaEphemeral &&
        ['hunting', 'following'].includes(session.plan) &&
        Number(session.currentTargetId) === Number(mob.fetchId()) &&
        !Risk.sameParty(session, attacker.session) &&
        Threats.distance(claim.owner, attacker) <= Revenge.NOTICE_RADIUS &&
        !invoke('GameServer/World/ArenaCombatRules').isArenaParticipant(attacker) &&
        !invoke('GameServer/World/ArenaCombatRules').isArenaParticipant(claim.owner)) {
        claim.memoryEvent = { key: `mob:${randomUUID()}`, sourceId: Number(claim.owner.fetchId()),
            targetId: Number(attacker.fetchId()), type: 'mob_contested', at: now,
            lossExp: Math.max(0, Number(mob.fetchRewardExp?.() || mob.rewards?.exp || mob.model?.exp || 0)) };
        claim.memoryEvent = invoke('GameServer/Clan/ClanSocialEvidence').attach(claim.memoryEvent,
            claim.owner, attacker, claim.memoryEvent.key, 'aggression');
    }
    if (claim.memoryEvent && InteractionMemory.events.enqueue(claim.memoryEvent)) {
        claim.memoryConsidered = true;
        claim.memoryEvent = null;
    }
    if (claim.considered) return false;
    if (!String(session.accountId || '').startsWith('bot_') || session.staticService ||
        !['hunting', 'following'].includes(session.plan) || session.pvpDefense || session.pvpRevenge || session.pendingPvpProvocation ||
        Number(session.currentTargetId) !== Number(mob.fetchId()) ||
        !Revenge.eligible(session, attacker) || Threats.distance(claim.owner, attacker) > Revenge.NOTICE_RADIUS ||
        !invoke('GameServer/Effects/EffectRestrictions').canUseBasicAction(claim.owner)) return false;
    // One decision for this mob, not another roll on every swing or DoT tick.
    claim.considered = true;
    if (now < Number(session.nextMobCompetitionAt || 0)) return false;
    session.nextMobCompetitionAt = now + COOLDOWN_MS;
    const name = String(attacker.fetchName?.() || 'You').replace(/[\x00-\x1f]/g, '').slice(0, 24);
    const lines = Voice.trait(session, 'assertiveness') > 0.6
        ? [botText("{0}, I started on this mob. Back off.", name), botText("Find your own mob, {0}. I'm not sharing this one.", name)]
        : [botText("{0}, I was already fighting this mob. Please find another.", name), botText("I don't like you taking my mob, {0}.", name)];
    const attack = rng() < attackChance(session, attacker, now)
        && Risk.defenseDecision(session, [attacker], { key: Revenge.decisionKey(session, attacker, 'mob_competition', now) }).action === 'fight';
    const started = Revenge.request(session, attacker, 'mob_competition', lines, attack, now, rng);
    return started;
}

function owner(mob, now = Date.now()) {
    const claim = claims.get(mob);
    return claim && now - claim.at <= CLAIM_MS && Threats.alive(claim.owner)
        && claim.owner.session?.actor === claim.owner ? claim.owner : null;
}

module.exports = { record, owner, attackChance, reset(mob) { claims.delete(mob); }, CLAIM_MS, COOLDOWN_MS };
