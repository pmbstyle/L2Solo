const Safety = invoke('GameServer/Bot/AI/BotRaidSafety');
const Chat = invoke('GameServer/Bot/AI/BotPartyChat');
const Voice = invoke('GameServer/Bot/AI/BotChatVoice');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const Threats = invoke('GameServer/Bot/AI/BotPvpThreats');

const addon = require('../../../NativeAddon').createRequiredLoader(['botAiPvpRaidChatterStep'])();
const ratio = (actor, vital) => Number(actor[`fetch${vital}`]?.()) / Math.max(1, Number(actor[`fetchMax${vital}`]?.()));

function speakers(owner, boss) {
    return Safety.playerPartySessions(owner).filter((member) => member !== owner
        && Threats.alive(member.actor) && Threats.distance(member.actor, boss) <= 1800
        && !invoke('GameServer/RaidBoss/RaidCurse').isAboveRaidThreshold(member.actor, boss));
}

function tick(owner, now = Date.now()) {
    if (!owner?.actor || owner.partyCompanion || owner.actor.fetchIsOnline?.() !== true) {
        if (owner) owner.playerRaidChatter = undefined;
        return false;
    }
    const raid = owner.partyRaidEngagement;
    let state = owner.playerRaidChatter;
    if ((!raid && !state) || now < Number(owner.playerRaidChatterCheckAt || 0)) return false;
    owner.playerRaidChatterCheckAt = now + 1000;
    if (raid?.phase === 'retreat' || raid?.phase === 'opening') { owner.playerRaidChatter = undefined; return false; }

    let boss = state?.boss;
    if (raid && (!state || state.boss.fetchId() !== raid.bossId || state.startedAt !== raid.selectedAt)) {
        boss = Safety.raidBossByObjectId(raid.bossId);
        if (!boss) return false;
        state = owner.playerRaidChatter = {
            boss, startedAt: raid.selectedAt, sequence: 0, nextMessageAt: now + 8000, lowestSpokenHp: 100,
            lastObservedAt: raid.lastActiveAt ?? now, statusAt: {}, victoryLines: 0,
            memberIds: new Set(Safety.playerPartySessions(owner).map((m) => m.actor.fetchId()))
        };
    }
    if (!state) return false;

    const members = Threats.distance(owner.actor, boss) <= 2200 ? speakers(owner, boss) : [];
    const bossDead = boss.isDead?.() === true || boss.state?.fetchDead?.() === true;
    const attackers = bossDead ? (boss.model?.raidAttackers || boss.raidAttackers) : null;
    const participated = bossDead ? [...(attackers || [])].some((id) => state.memberIds.has(Number(id))) : false;
    if (members.length && !state.victoryAt && !bossDead && raid) {
        for (const m of Safety.playerPartySessions(owner)) state.memberIds.add(m.actor.fetchId());
    }
    const checkLiving = members.length > 0 && !state.victoryAt && !bossDead && !!raid && now >= state.nextMessageAt;
    const decision = addon.botAiPvpRaidChatterStep({
        ownerValid: true, hasRaid: !!raid, raidBossId: Number(raid?.bossId || 0), raidSelectedAt: Number(raid?.selectedAt || 0),
        raidLastActiveAt: raid?.lastActiveAt ?? undefined, raidMainTankId: Number(raid?.mainTankId || 0), raidPhase: raid?.phase || undefined,
        checkAt: 0, now, hasState: true, stateBossId: boss.fetchId(), stateStartedAt: state.startedAt, stateSequence: state.sequence,
        stateNextMessageAt: state.nextMessageAt, stateLowestSpokenHp: state.lowestSpokenHp, stateLastObservedAt: state.lastObservedAt,
        stateLastSpeakerId: state.lastSpeakerId ?? undefined, stateVictoryAt: state.victoryAt ?? undefined,
        stateVictorySpeakerId: state.victorySpeakerId ?? undefined, stateVictoryLines: state.victoryLines,
        stateManaOkAt: state.statusAt['mana-ok'] ?? undefined, stateManaLowAt: state.statusAt['mana-low'] ?? undefined,
        stateTankAt: state.statusAt.tank ?? undefined, bossExists: true, ownerBossDist: Threats.distance(owner.actor, boss),
        bossDead, bossHpRatio: ratio(boss, 'Hp'), bossDestId: Number(boss.fetchDestId?.() || 0), participated,
        ownerAlive: checkLiving ? Threats.alive(owner.actor) : false, ownerId: owner.actor.fetchId(),
        ownerRole: String(Roles.inferRole(owner.actor) || ''), ownerHpRatio: checkLiving ? ratio(owner.actor, 'Hp') : 1,
        ownerHasPvpThreats: checkLiving ? Threats.context(owner).threats.length > 0 : false,
        speakers: members.map((m) => ({
            id: m.actor.fetchId(), role: String(Roles.inferRole(m.actor) || ''),
            hpRatio: ratio(m.actor, 'Hp'), mpRatio: ratio(m.actor, 'Mp'),
            alive: checkLiving ? Threats.alive(m.actor) : true, hasPvpThreats: checkLiving ? Threats.context(m).threats.length > 0 : false
        })),
        randDraw: Math.random()
    });
    if (decision.clearState) { owner.playerRaidChatter = undefined; return false; }
    state.lastObservedAt = decision.stateLastObservedAt;
    if (decision.stateVictoryAt != null) state.victoryAt = decision.stateVictoryAt;
    state.nextMessageAt = decision.stateNextMessageAt;
    if (!decision.shouldSend) return false;
    const speaker = members[decision.speakerIdx];
    const text = Voice.line(`party.raid.${decision.topic}`, speaker, decision.hpArg != null ? { hp: decision.hpArg } : {});
    if (!Chat.announce(speaker, { text, priority: decision.priority, key: decision.announceKey, now })) return false;
    state.lastSpeakerId = speaker.actor.fetchId();
    state.sequence += 1;
    state.nextMessageAt = decision.nextMessageAfterSend;
    state.lowestSpokenHp = decision.stateLowestSpokenHp;
    if (decision.statusKey) state.statusAt[decision.statusKey] = now;
    if (decision.isVictory) {
        if (!state.victoryLines) state.victorySpeakerId = state.lastSpeakerId;
        state.victoryLines += 1;
    }
    return true;
}

module.exports = { tick };