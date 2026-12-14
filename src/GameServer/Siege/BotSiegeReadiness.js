'use strict';

const NativeAddon = require('../../NativeAddon');
const { CASTLES, GLUDIO, NPC_TEMPLATES, settings, SEAL } = require('./Rules');
const { profileFor } = require('./BotSiegeProfiles');
const { siegeSkill, canAttackGateByHand } = require('./BotAttackPlan');
const SkillRules = require('../Skills/C4SkillRules');
const ItemTemplateIndex = require('../Item/ItemTemplateIndex');
const Grade = invoke('GameServer/Bot/AI/GearGradeRule');
const Gear = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const Data = invoke('GameServer/DataCache');
const ColdCombat = invoke('GameServer/Bot/Population/ColdCombatProfile');

const requireSiegeAddon = NativeAddon.createRequiredLoader([
    'siegeMemberStrength',
    'siegeRoutePressure',
    'siegePlanRoster'
]);

const DION = CASTLES.find(castle => castle.town === 'dion_town');
const C_GEAR = 0.55;
const B_RANK = Grade.rankOf('b');
const GLUDIO_STRENGTH = 12 + 15 * C_GEAR;
const DION_STRENGTH = 27;
const FRIENDLY_TARGETS = new Set(['friendly', 'party', 'ally']);
const HEAL_TYPES = new Set([SkillRules.HEAL, SkillRules.HEAL_STATIC, SkillRules.HEAL_PERCENT,
    SkillRules.HEAL_CLEANSE, SkillRules.HEAL_HOT, SkillRules.HOT]);
const pressureByCastle = new WeakMap();

function memberStrength(member, skills = ColdCombat.skillsFor(member)) {
    const items = [];
    for (const held of Object.values(member.inventory || {})) {
        if (held?.amount <= 0 || !held?.equipped && !held?.equippedSlots?.length) continue;
        const item = ItemTemplateIndex.findLast(Data.items, held.selfId, memberStrength);
        if (!item) continue;
        const slots = Gear.equippedSlotsFor(held, item.etc?.slot);
        if (!slots.length) continue;
        const rank = Grade.rankOf(item.etc?.rank);
        items.push(slots.map(slot => ({ slot, rank })));
    }
    const level = Number(member.level) || 1;
    const expertise = skills.find(skill => Number(skill.selfId) === 239)?.level ?? Grade.rankOf(Grade.gradeForLevel(level));
    return requireSiegeAddon().siegeMemberStrength(level, B_RANK, expertise, items);
}

function toZoneAreas(zone) {
    if (zone.areas) return zone.areas.flatMap(toZoneAreas);
    return [{ bounds: zone.bounds || zone, points: zone.points || undefined }];
}

function routePressure(castle, profile) {
    const cached = pressureByCastle.get(castle);
    if (cached) return cached;
    const front = profile.approaches[0];
    const steps = front.steps || profile.steps;
    const approachPoints = gate => [gate?.outside, gate?.strike, gate?.inside];
    const points = [...(front.via || []), front.bridgeEntry, front.golemDeploy,
        ...approachPoints(front), ...(front.firingPoints || []),
        ...steps.flatMap(step => [step.entry, step.zone?.point, step.tower?.point,
            ...approachPoints(step.gate), step.anchor, step.seal])].filter(Boolean);
    const posts = [...(front.defenses || []), ...steps.flatMap(step =>
        [step.zone, ...(step.gate?.defenses || [])].filter(Boolean))].map(toZoneAreas);
    const guards = castle.guards.map(([, id, locX, locY, locZ]) => ({
        point: { locX, locY, locZ },
        level: (NPC_TEMPLATES.get(id) || Data.npcRow(id))?.template.level ?? 56
    }));
    const pressure = requireSiegeAddon().siegeRoutePressure(points, posts, guards);
    pressureByCastle.set(castle, pressure);
    return pressure;
}

function requiredStrength(castle, profile = profileFor(castle.id)) {
    if (!profile) return Infinity;
    if (castle.id === GLUDIO.id) return GLUDIO_STRENGTH;
    if (castle.id === DION.id) return DION_STRENGTH;
    const reference = routePressure(DION, profileFor(DION.id));
    const pressure = routePressure(castle, profile);
    return DION_STRENGTH * Math.max(pressure.total / reference.total, pressure.peak / reference.peak);
}

function canHealOthers(skills) {
    return skills.some(skill => {
        const semantic = SkillRules.resolveCached(skill);
        return HEAL_TYPES.has(semantic.skillType) && FRIENDLY_TARGETS.has(semantic.target) && !semantic.notUsedInC4;
    });
}

function hasPartyBuff(skills) {
    return skills.some(skill => {
        const semantic = SkillRules.resolveCached(skill);
        return semantic.effectType === 'buff' && FRIENDLY_TARGETS.has(semantic.target) && !semantic.notUsedInC4;
    });
}

function planRoster(castle, members, leaderId, duration = settings({}, castle).duration) {
    const profile = profileFor(castle.id);
    if (!profile) return null;
    const required = requiredStrength(castle, profile);
    const readinessMembers = members.map(member => {
        const skills = ColdCombat.skillsFor(member);
        return {
            characterId: Number(member.characterId),
            level: Number(member.level) || 1,
            strength: memberStrength(member, skills),
            isRanged: Roles.isRanged(member),
            isTank: Roles.isTank(member),
            isHealer: Roles.isHealer(member),
            canBuff: Roles.canBuff(member),
            hasRecharge: skills.some(skill => skill.selfId === 1013),
            hasPartyBuff: hasPartyBuff(skills),
            hasAggression: skills.some(skill => skill.selfId === 28),
            canHealOthers: canHealOthers(skills),
            hasSiegeSkill: Boolean(siegeSkill(member)),
            canAttackGateByHand: canAttackGateByHand(member),
            roleKind: Roles.inferRole(member) || 'other'
        };
    });
    const approaches = profile.approaches.map(approach => {
        const steps = approach.steps || profile.steps;
        return {
            doorId: approach.door,
            isGolem: Boolean(approach.golem),
            stepDoors: steps.filter(s => s.gate).map(s => ({ doorId: s.gate.door, isGolem: Boolean(s.gate.golem) })),
            sealCount: steps.filter(s => s.seal).length
        };
    });
    const doorHps = castle.doors.map(door => ({ doorId: door.id, hp: door.hp }));
    const sealSeconds = Data.skills.find(skill => skill.selfId === SEAL).time.hitTime / 1000;
    return requireSiegeAddon().siegePlanRoster({
        members: readinessMembers,
        leaderId: Number(leaderId),
        required,
        minEngineers: profile.minEngineers || 0,
        approaches,
        doorHps,
        sealSeconds,
        durationMs: Number(duration)
    }) ?? null;
}

module.exports = { planRoster, memberStrength, requiredStrength };
