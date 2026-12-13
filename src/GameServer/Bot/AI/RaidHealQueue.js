const Formulas = invoke('GameServer/Formulas');
const SkillRules = invoke('GameServer/Skills/C4SkillRules');
const Capabilities = invoke('GameServer/Bot/AI/BotSkillCapabilities');
const Intent = invoke('GameServer/Bot/AI/BotSkillIntent');
const PartyHeal = invoke('GameServer/Bot/AI/PartyHealPolicy');
const Threats = invoke('GameServer/Bot/AI/BotPvpThreats');

const REQUEST_WINDOW_MS = 250;
const pendingRequests = new WeakMap();
let requestId = 0;

function targets(members, raidTank) {
    return members.map(member => member.actor)
        .filter(Intent.alive)
        .map(actor => {
            const hpRatio = actor.fetchHp() / Math.max(1, actor.fetchMaxHp());
            return { actor, hpRatio, priority: PartyHeal.raidPriority(hpRatio, actor === raidTank) };
        })
        .filter(({ priority }) => Number.isFinite(priority))
        .sort((a, b) => a.priority - b.priority || a.hpRatio - b.hpRatio)
        .map(({ actor }) => actor);
}

function castMs(actor, skill) {
    const magic = skill.fetchSpell?.() ?? true;
    const speed = magic ? actor.fetchCollectiveCastSpd?.() : actor.fetchCollectiveAtkSpd?.();
    const spiritshot = !!(actor.spiritshotLoaded || actor.backpack?.fetchAutoSpiritshotKind?.(actor));
    return Math.max(1, Formulas.calcSkillHitTime(skill.fetchHitTime?.(), speed || 333, {
        magic, spiritshot, staticHitTime: skill.fetchSemantic?.()?.staticHitTime
    }));
}

function direct(skill) {
    return skill.fetchSkillType?.() !== SkillRules.HOT;
}

function cancelRequest(session, id = null) {
    if (id != null && pendingRequests.get(session)?.id !== id) return;
    pendingRequests.delete(session);
}

function pending(session, now) {
    const request = pendingRequests.get(session);
    if (!request) return null;
    if (request.expiresAt > now && session.actor === request.caster && !request.caster.attack?.activeCast) return request;
    cancelRequest(session);
    return null;
}

function reserveRequest(session, target, { castMs, members, raidTank, recipients, skill }, now) {
    // Hold the choice through asynchronous target lookup. Once accepted,
    // the native active cast becomes the reservation.
    const id = ++requestId;
    pendingRequests.set(session, { id, caster: session.actor, target, members, raidTank, recipients, skill,
        landsAt: now + castMs, expiresAt: now + REQUEST_WINDOW_MS });
    return id;
}

function beginRequest(session, id, now = Date.now()) {
    const request = pending(session, now);
    if (request?.id !== id) return false;
    cancelRequest(session);
    const { target, raidTank, members, skill } = request;
    if (!Intent.alive(target)) return false;
    const hpRatio = target.fetchHp() / Math.max(1, target.fetchMaxHp());
    if (!Number.isFinite(PartyHeal.raidPriority(hpRatio, target === raidTank))) return false;
    const rescue = target === raidTank && hpRatio <= PartyHeal.RAID_TANK_RESCUE_AT;
    return mayQueue(incoming(members, target, now), rescue, skill, now + castMs(session.actor, skill));
}

function incoming(members, target, now) {
    const casts = [];
    for (const member of members) {
        const caster = member.actor;
        if (!Intent.alive(caster)) continue;
        const request = pending(member, now);
        if (request?.recipients.includes(target)) {
            casts.push(request);
            continue;
        }
        const attack = caster.attack;
        const cast = attack?.activeCast;
        if (!caster.state?.fetchCasts?.() || !Number.isFinite(cast?.landsAt) || !Capabilities.isHealSkill(cast.skill)) continue;
        const reaches = cast.skill.fetchTargetKind() === 'friendly' ? cast.target === target
            : attack.resolveSkillTargets?.(member, caster, cast.target, cast.skill).includes(target);
        if (reaches) casts.push(cast);
    }
    return casts;
}

function mayQueue(casts, rescue, skill, landsAt) {
    return casts.length === 0 || (rescue && casts.length === 1 && direct(skill)
        && (!direct(casts[0].skill) || landsAt < casts[0].landsAt));
}

function wakeOnDamage(victim, source, hpBefore) {
    if (!victim || !source?.fetchKind) return;
    const RaidSafety = invoke('GameServer/Bot/AI/BotRaidSafety');
    if (!RaidSafety.isProtectedRaidEntity(source)) return;
    const tank = victim.actor;
    const maxHp = Math.max(1, tank.fetchMaxHp());
    const before = hpBefore / maxHp;
    const after = tank.fetchHp() / maxHp;
    const early = PartyHeal.RAID_TANK_HEAL_BELOW;
    const rescue = PartyHeal.RAID_TANK_RESCUE_AT;
    if (!(before >= early && after < early) && !(before > rescue && after <= rescue)) return;

    const owner = victim.followPlayerSession || victim;
    const raid = invoke('GameServer/Bot/AI/ClanCommandParty').commanderFor(owner).partyRaidEngagement;
    if (raid && raid.phase !== 'retreat' && Number(raid.mainTankId) === Number(tank.fetchId()) && RaidSafety.belongsToRaid(source, raid)) {
        wakeProviders(invoke('GameServer/Bot/AI/PartyAwareness').partySessions(owner), tank);
    } else if (victim.hotBackgroundPartyId && RaidSafety.canEngageBotClanRaid(victim, source)) {
        const Background = invoke('GameServer/Bot/AI/HotBackgroundParty');
        const party = invoke('GameServer/Bot/Population/BackgroundPartyState').find(victim.hotBackgroundPartyId);
        const main = invoke('GameServer/Bot/AI/PartyRaidCombat').mainRaidTank(Background.roster(victim), party);
        if (main === victim) wakeProviders(Background.partyRoster(victim), tank);
    }
}

function wakeProviders(members, tank) {
    const BotAI = invoke('GameServer/Bot/BotAI');
    for (const member of members) {
        if (member.aiActive && !member.actor.state?.fetchCasts?.() && Threats.distance(member.actor, tank) <= 1800
            && Capabilities.healSkills(member.actor).length) BotAI.wakeup(member, { urgent: true });
    }
}

module.exports = { targets, castMs, direct, pending, reserveRequest, beginRequest, cancelRequest, incoming, mayQueue, wakeOnDamage };
