const Roles = invoke('GameServer/Bot/AI/BotRoles');
const Awareness = invoke('GameServer/Bot/AI/PartyAwareness');
const Effects = invoke('GameServer/Effects/EffectStore');
const Aggro = invoke('GameServer/Npc/NpcAggro');
const World = invoke('GameServer/World/World');
const RaidSafety = invoke('GameServer/Bot/AI/BotRaidSafety');

const loadAddon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanTravelLootHazardClearance',
    'botAiPlanTravelLootCheckGeometry'
]);

const pos = (a) => ({ locX: a.fetchLocX(), locY: a.fetchLocY(), locZ: a.fetchLocZ() });
const hp = (a) => Number(a.fetchHp?.() || 0) / Math.max(1, Number(a.fetchMaxHp?.() || 1));
const idleSupport = (a) => ['healer', 'buffer'].includes(Roles.inferRole(a)) && (Roles.usesCasterWeaponCombat(a) || !Roles.hasMeleeWeapon(a));

function hazardClearance(npc, actor, members, fallback) {
    const tank = npc.fetchStateAttack?.() && !RaidSafety.isProtectedRaidEntity(npc) && npc.fetchCombatAttackRange && npc.fetchCombatSkills
        ? members.find((m) => m?.actor !== actor && Number(m?.actor?.fetchId?.()) === Number(npc.fetchDestId?.()) && Roles.inferRole(m.actor) === 'tank')?.actor : null;
    const skillReaches = tank ? npc.fetchCombatSkills().filter((s) => s.fetchTargetKind?.() === 'enemy').map((s) => {
        const cr = Number(npc.fetchSkillCastRange?.(s, actor) ?? s.fetchDistance?.());
        return Number.isFinite(cr) ? Math.max(0, cr) + Math.max(0, Number(s.fetchSemantic?.()?.radius) || 0) : NaN;
    }) : [];
    return loadAddon().botAiPlanTravelLootHazardClearance({
        stateAttack: !!npc.fetchStateAttack?.(), isRaid: !!RaidSafety.isProtectedRaidEntity(npc),
        hasTank: !!tank, tankAlive: !!tank && !tank.isDead?.() && tank.fetchIsOnline?.() !== false,
        tankX: Number(tank?.fetchLocX?.() || 0), tankY: Number(tank?.fetchLocY?.() || 0),
        npcX: Number(npc.fetchLocX()), npcY: Number(npc.fetchLocY()),
        tankRange: tank ? Number(npc.fetchCombatAttackRange(tank)) : undefined,
        attackRange: tank ? Number(npc.fetchCombatAttackRange(actor)) : undefined,
        skillReaches, fallback
    });
}

function allowed(session, leaderSession, item, members) {
    const actor = session?.actor, leader = leaderSession?.actor, addon = loadAddon();
    if (!actor || !leader || !item || !session.partyCompanion || session.plan !== 'following' || !idleSupport(actor) || session.pvpDefense) return false;
    if (!invoke('GameServer/Bot/AI/PartyCompanionService').collectingGroundLoot(session) && Date.now() - Number(session.partyCombatLootReadyAt || 0) > 1500) return false;
    if (actor.state?.fetchHits?.() || actor.state?.fetchCasts?.() || session.pendingSupportApproach || Number(session.pendingSupportCast?.expiresAt || 0) > Date.now()
        || Effects.impairments(actor).disabled || Effects.impairments(actor).rooted || hp(actor) < 0.7) return false;
    if (members.some((m) => m?.actor?.isDead?.() || hp(m.actor) < (Roles.inferRole(actor) === 'healer' ? 0.7 : 0.45))) return false;
    if (Roles.inferRole(actor) === 'healer' && invoke('GameServer/Bot/AI/BotSkillCapabilities').manaRechargeSkill(actor)
        && members.some((m) => Roles.inferRole(m.actor) === 'tank' && Number(m.actor.fetchMp?.() || 0) / Math.max(1, Number(m.actor.fetchMaxMp?.() || 1)) < 0.2)) return false;
    if (Awareness.recentIncomingNpc(session, 1500)) return false;
    const threat = Awareness.findThreatTargetingPartyProjected(leaderSession);
    if (threat && threat.type !== 'npc') return false;
    const f = pos(actor), t = pos(item), a = pos(leader);
    const geomBase = { fromX: f.locX, fromY: f.locY, fromZ: f.locZ, toX: t.locX, toY: t.locY, toZ: t.locZ, anchorX: a.locX, anchorY: a.locY, botStay: !!session.botStay };
    if (!addon.botAiPlanTravelLootCheckGeometry({ ...geomBase, npcs: [] })) return false;
    const npcs = (World.fetchNpcsInRadius(f.locX, f.locY, Math.hypot(f.locX - t.locX, f.locY - t.locY) + Aggro.MAX_AGGRO_RADIUS + 100) || [])
        .filter((n) => !n.isDead?.() && !n.state?.fetchDead?.() && n.fetchAttackable?.() && (n.fetchHostile?.() || n.fetchDestId?.() || n.fetchStateAttack?.()) && Math.abs(n.fetchLocZ() - f.locZ) <= Aggro.MAX_AGGRO_Z_DIFFERENCE)
        .map((n) => ({ x: n.fetchLocX(), y: n.fetchLocY(), clearance: hazardClearance(n, actor, members, Aggro.aggroRadius(n) + 100) }));
    return addon.botAiPlanTravelLootCheckGeometry({ ...geomBase, npcs });
}

module.exports = { allowed, idleSupport };
