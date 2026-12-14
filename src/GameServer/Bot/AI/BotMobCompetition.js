const { speech: botText } = require('./BotSpeechLanguage');
const Threats = invoke('GameServer/Bot/AI/BotPvpThreats');
const Risk = invoke('GameServer/Bot/AI/BotPvpRisk');
const Revenge = invoke('GameServer/Bot/AI/BotRevenge');
const Voice = invoke('GameServer/Bot/AI/BotChatVoice');
const InteractionMemory = invoke('GameServer/Social/InteractionMemoryRuntime');
const ResourceCompetition = require('../../Social/ResourceCompetitionPolicy');
const { hotStanding } = require('../../Social/PvpAggression');
const { randomUUID } = require('crypto');

const loadAddon = require('../../../NativeAddon').createRequiredLoader(['botAiPlanTravelMobCompEvalStep']);
const CLAIM_MS = 15000, COOLDOWN_MS = 120000, claims = new WeakMap();

function attackChance(session, opponent, now = Date.now()) {
    const sourceId = Number(session?.actor?.fetchId?.()), targetId = Number(opponent?.fetchId?.());
    if (!Number.isSafeInteger(sourceId) || sourceId <= 0 || !Number.isSafeInteger(targetId) || targetId <= 0) return 0;
    const relation = InteractionMemory.assess({ id: sourceId }, { id: targetId }, {}, now), target = hotStanding(opponent);
    return ResourceCompetition.escalationChance(Voice.profile(session), relation, { ownKarma: hotStanding(session.actor).karma, targetKarma: target.karma, targetFlagged: target.flagged, war: relation.war?.mutual === true });
}

function record(source, mob, now = Date.now(), rng = Math.random) {
    const mobValid = mob?.fetchKind?.() === 'Monster' && !mob.fetchIsRaidBoss?.() && !mob.minionBossObjectId && !mob.state?.fetchDead?.() && mob.fetchHp?.() > 0;
    const attacker = mobValid ? Threats.character(source) : null;
    const attackerValid = !!attacker?.session && Threats.alive(attacker);
    const claim = mobValid && attackerValid ? claims.get(mob) : null;
    const s = claim?.owner?.session;
    const claimValid = !!claim && now - claim.at <= CLAIM_MS && Threats.alive(claim.owner) && s?.actor === claim.owner;
    const sameOwner = claimValid && claim.owner === attacker;
    const contested = claimValid && !sameOwner;
    const arena = contested ? invoke('GameServer/World/ArenaCombatRules') : null;
    const inRange = contested && Threats.distance(claim.owner, attacker) <= Revenge.NOTICE_RADIUS;
    const ownerBotOk = contested && String(s.accountId || '').startsWith('bot_') && !s.staticService && !s.arenaEphemeral && ['hunting', 'following'].includes(s.plan) && Number(s.currentTargetId) === Number(mob.fetchId());
    const ev = loadAddon().botAiPlanTravelMobCompEvalStep({
        mobValid, attackerValid, hasClaim: !!claim, claimValid, sameOwner,
        ownerBotEligible: ownerBotOk && !Risk.sameParty(s, attacker.session) && inRange && !arena.isArenaParticipant(attacker) && !arena.isArenaParticipant(claim.owner),
        memoryDone: !!claim?.memoryEvent || !!claim?.memoryConsidered, considered: !!claim?.considered,
        revengeEligible: contested && !s.pvpDefense && !s.pvpRevenge && !s.pendingPvpProvocation && Revenge.eligible(s, attacker) && inRange && !!invoke('GameServer/Effects/EffectRestrictions').canUseBasicAction(claim.owner),
        cooldownReady: contested && now >= Number(s.nextMobCompetitionAt || 0), assertiveness: contested ? Number(Voice.trait(s, 'assertiveness') || 0) : 0, rivalName: contested ? String(attacker.fetchName?.() || '') : ''
    });
    if (ev.status === 'ignore') return false;
    if (ev.status === 'new_claim') { claims.set(mob, { owner: attacker, at: now, considered: false }); return false; }
    if (ev.status === 'refresh') { claim.at = now; return false; }
    if (ev.needMemoryEvent) {
        const key = `mob:${randomUUID()}`;
        claim.memoryEvent = invoke('GameServer/Clan/ClanSocialEvidence').attach({ key, sourceId: Number(claim.owner.fetchId()), targetId: Number(attacker.fetchId()), type: 'mob_contested', at: now, lossExp: Math.max(0, Number(mob.fetchRewardExp?.() || mob.rewards?.exp || mob.model?.exp || 0)) }, claim.owner, attacker, key, 'aggression');
    }
    if (claim.memoryEvent && InteractionMemory.events.enqueue(claim.memoryEvent)) { claim.memoryConsidered = true; claim.memoryEvent = null; }
    if (!ev.considerRevenge) { if (ev.status === 'cooldown') claim.considered = true; return false; }
    claim.considered = true; s.nextMobCompetitionAt = now + COOLDOWN_MS;
    const lines = ev.assertive
        ? [botText("{0}, I started on this mob. Back off.", ev.cleanName), botText("Find your own mob, {0}. I'm not sharing this one.", ev.cleanName)]
        : [botText("{0}, I was already fighting this mob. Please find another.", ev.cleanName), botText("I don't like you taking my mob, {0}.", ev.cleanName)];
    const attack = rng() < attackChance(s, attacker, now) && Risk.defenseDecision(s, [attacker], { key: Revenge.decisionKey(s, attacker, 'mob_competition', now) }).action === 'fight';
    return Revenge.request(s, attacker, 'mob_competition', lines, attack, now, rng);
}

const owner = (mob, now = Date.now()) => { const c = claims.get(mob); return c && now - c.at <= CLAIM_MS && Threats.alive(c.owner) && c.owner.session?.actor === c.owner ? c.owner : null; };
module.exports = { record, owner, attackChance, reset(mob) { claims.delete(mob); }, CLAIM_MS, COOLDOWN_MS };
