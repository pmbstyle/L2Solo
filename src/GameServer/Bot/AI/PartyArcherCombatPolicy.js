const PartyCombatState = invoke('GameServer/Bot/AI/PartyCombatState');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const EffectStore = invoke('GameServer/Effects/EffectStore');

const loadAddon = require('../../../NativeAddon').createRequiredLoader(['botAiPlanTravelArcherConserveSkillsEval']);
const PARTY_RADIUS = 1500;
const VULNERABLE_ROLES = new Set(['archer', 'mage', 'healer', 'buffer']);
const distance = (a, b) => Math.hypot(Number(a?.fetchLocX?.() || 0) - Number(b?.fetchLocX?.() || 0), Number(a?.fetchLocY?.() || 0) - Number(b?.fetchLocY?.() || 0));

function conserveSkills(session, bot, target, { pvp = false, role = BotRoles.combatRoleFor(bot) } = {}) {
    const leader = session?.partyCompanion && session.followPlayerSession ? session.followPlayerSession : (session?.hotBackgroundPartyId ? session : null);
    if (pvp || role !== 'archer' || !leader) return false;
    const members = [...new Set([bot, ...PartyCombatState.partySessions(leader).map((m) => m.actor)])].filter((a) => a && !a.isDead?.() && !a.state?.fetchDead?.() && distance(bot, a) <= PARTY_RADIUS);
    const anyLowHp = members.some((a) => Number(a.fetchMaxHp?.()) > 0 && Number(a.fetchHp?.()) / Number(a.fetchMaxHp()) < 0.5);
    if (anyLowHp) return false;
    const memberById = new Map(members.map((a) => [Number(a.fetchId?.() || 0), a]).filter(([id]) => id > 0));
    const world = invoke('GameServer/World/World'), threats = [];
    for (const member of members) {
        for (const npc of [target, ...(world.fetchNpcsInRadius?.(member.fetchLocX?.() || 0, member.fetchLocY?.() || 0, PARTY_RADIUS) || [])]) {
            if (!npc?.fetchAttackable?.() || npc.isDead?.() || npc.state?.fetchDead?.() || EffectStore.impairments(npc).disabled) continue;
            const victim = memberById.get(Number(npc.fetchDestId?.() || 0));
            if (victim) threats.push({ npcId: Number(npc.fetchId()), victimVulnerable: VULNERABLE_ROLES.has(BotRoles.combatRoleFor(victim)), distToVictim: distance(npc, victim) });
        }
    }
    return loadAddon().botAiPlanTravelArcherConserveSkillsEval(false, 'archer', true, false, threats);
}

function reviewAutoAttack(session, bot, target, options = {}) {
    if (!session?.partyCompanion || !session.followPlayerSession || BotRoles.combatRoleFor(bot) !== 'archer' || !bot.state?.fetchHits?.() || bot.state?.fetchCasts?.() || !bot.automation?.abortAll) return false;
    const restrictions = invoke('GameServer/Effects/EffectRestrictions');
    if (!restrictions.canUseBasicAction(bot) || !restrictions.canCast(bot)) return false;
    const now = Date.now();
    if (now - Number(session.partyArcherSkillReviewAt || 0) < 1000) return false;
    session.partyArcherSkillReviewAt = now;
    if (conserveSkills(session, bot, target, options)) return false;
    const raidSafety = invoke('GameServer/Bot/AI/BotRaidSafety');
    const policy = { ...invoke('GameServer/Bot/AI/HotBotPolicyOverlay').combatPolicy(session), pvp: options.pvp === true, avoidAreaDamage: options.avoidAreaDamage === true || (raidSafety.isProtectedRaidEntity(target) && raidSafety.hasControlledRaidMinion(target)) };
    const decision = invoke('GameServer/Bot/AI/BotCombatUtility').select(bot, target, 'archer', policy);
    if (!decision || distance(bot, target) > decision.range) return false;
    invoke('GameServer/Bot/AI/BotPvpTactics').stop(session, bot);
    return true;
}

module.exports = { conserveSkills, reviewAutoAttack };
