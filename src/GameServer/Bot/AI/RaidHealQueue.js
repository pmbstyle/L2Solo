const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiCombatRaidHealTargetOrder', 'botAiCombatRaidHealMayQueue', 'botAiCombatRaidHealWakeCrossed', 'botAiCombatRaidHealBeginCheck'
])();
const Formulas = invoke('GameServer/Formulas'), SkillRules = invoke('GameServer/Skills/C4SkillRules');
const Capabilities = invoke('GameServer/Bot/AI/BotSkillCapabilities'), Intent = invoke('GameServer/Bot/AI/BotSkillIntent');
const Threats = invoke('GameServer/Bot/AI/BotPvpThreats');

const REQUEST_WINDOW_MS = 250, pendingRequests = new WeakMap();
let requestId = 0;

function targets(members, raidTank) {
    const alive = members.map((m) => m.actor).filter(Intent.alive);
    return addon.botAiCombatRaidHealTargetOrder(Float64Array.from(alive, (a) => a.fetchHp() / Math.max(1, a.fetchMaxHp())), alive.map((a) => a === raidTank)).map((i) => alive[i]);
}

function castMs(actor, skill) {
    const magic = skill.fetchSpell?.() ?? true, speed = magic ? actor.fetchCollectiveCastSpd?.() : actor.fetchCollectiveAtkSpd?.();
    const spiritshot = !!(actor.spiritshotLoaded || actor.backpack?.fetchAutoSpiritshotKind?.(actor));
    return Math.max(1, Formulas.calcSkillHitTime(skill.fetchHitTime?.(), speed || 333, { magic, spiritshot, staticHitTime: skill.fetchSemantic?.()?.staticHitTime }));
}

const direct = (skill) => skill.fetchSkillType?.() !== SkillRules.HOT;
const cancelRequest = (session, id = null) => { if (id == null || pendingRequests.get(session)?.id === id) pendingRequests.delete(session); };

function pending(session, now) {
    const req = pendingRequests.get(session);
    if (!req) return null;
    if (req.expiresAt > now && session.actor === req.caster && !req.caster.attack?.activeCast) return req;
    return (cancelRequest(session), null);
}

function reserveRequest(session, target, { castMs: ms, members, raidTank, recipients, skill }, now) {
    const id = ++requestId;
    pendingRequests.set(session, { id, caster: session.actor, target, members, raidTank, recipients, skill, landsAt: now + ms, expiresAt: now + REQUEST_WINDOW_MS });
    return id;
}

function beginRequest(session, id, now = Date.now()) {
    const req = pending(session, now);
    if (req?.id !== id) return false;
    cancelRequest(session);
    const { target, raidTank, members, skill } = req, alive = Intent.alive(target);
    const check = addon.botAiCombatRaidHealBeginCheck(alive, alive ? Number(target.fetchHp()) : 0, alive ? Number(target.fetchMaxHp()) : 1, target === raidTank);
    return check.allowed && mayQueue(incoming(members, target, now), check.rescue, skill, now + castMs(session.actor, skill));
}

function incoming(members, target, now) {
    const casts = [];
    for (const member of members) {
        const caster = member.actor;
        if (!Intent.alive(caster)) continue;
        const req = pending(member, now);
        if (req?.recipients.includes(target)) { casts.push(req); continue; }
        const attack = caster.attack, cast = attack?.activeCast;
        if (!caster.state?.fetchCasts?.() || !Number.isFinite(cast?.landsAt) || !Capabilities.isHealSkill(cast.skill)) continue;
        const reaches = cast.skill.fetchTargetKind() === 'friendly' ? cast.target === target : attack.resolveSkillTargets?.(member, caster, cast.target, cast.skill).includes(target);
        if (reaches) casts.push(cast);
    }
    return casts;
}

const mayQueue = (casts, rescue, skill, landsAt) => addon.botAiCombatRaidHealMayQueue(
    casts.length, casts[0] ? direct(casts[0].skill) : false, casts[0] ? Number(casts[0].landsAt) : 0, Boolean(rescue), direct(skill), Number(landsAt));

function wakeOnDamage(victim, source, hpBefore) {
    const RaidSafety = victim && source?.fetchKind ? invoke('GameServer/Bot/AI/BotRaidSafety') : null;
    if (!RaidSafety?.isProtectedRaidEntity(source)) return;
    const tank = victim.actor;
    if (!addon.botAiCombatRaidHealWakeCrossed(Number(hpBefore), Number(tank.fetchHp()), Number(tank.fetchMaxHp()))) return;
    const owner = victim.followPlayerSession || victim, raid = invoke('GameServer/Bot/AI/ClanCommandParty').commanderFor(owner).partyRaidEngagement;
    if (raid && raid.phase !== 'retreat' && Number(raid.mainTankId) === Number(tank.fetchId()) && RaidSafety.belongsToRaid(source, raid)) {
        wakeProviders(invoke('GameServer/Bot/AI/PartyAwareness').partySessions(owner), tank);
    } else if (victim.hotBackgroundPartyId && RaidSafety.canEngageBotClanRaid(victim, source)) {
        const Bg = invoke('GameServer/Bot/AI/HotBackgroundParty'), party = invoke('GameServer/Bot/Population/BackgroundPartyState').find(victim.hotBackgroundPartyId);
        if (invoke('GameServer/Bot/AI/PartyRaidCombat').mainRaidTank(Bg.roster(victim), party) === victim) wakeProviders(Bg.partyRoster(victim), tank);
    }
}

function wakeProviders(members, tank) {
    const BotAI = invoke('GameServer/Bot/BotAI');
    for (const m of members) if (m.aiActive && !m.actor.state?.fetchCasts?.() && Threats.distance(m.actor, tank) <= 1800 && Capabilities.healSkills(m.actor).length) BotAI.wakeup(m, { urgent: true });
}

module.exports = { targets, castMs, direct, pending, reserveRequest, beginRequest, cancelRequest, incoming, mayQueue, wakeOnDamage };
