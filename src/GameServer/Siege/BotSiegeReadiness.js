'use strict';

const { CASTLES, GLUDIO, NPC_TEMPLATES, contains, distance, settings, SEAL } = require('./Rules');
const { profileFor } = require('./BotSiegeProfiles');
const { formPartyPlan, campGuard, siegeSkill, canAttackGateByHand, handBreachSeconds } = require('./BotAttackPlan');
const SkillRules = require('../Skills/C4SkillRules');
const ItemTemplateIndex = require('../Item/ItemTemplateIndex');
const Grade = invoke('GameServer/Bot/AI/GearGradeRule');
const Gear = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const Data = invoke('GameServer/DataCache');
const ColdCombat = invoke('GameServer/Bot/Population/ColdCombatProfile');

const DION = CASTLES.find(castle => castle.town === 'dion_town');
const C_GEAR = 0.55;
const B_RANK = Grade.rankOf('b');
// Units are fully equipped level-65 fighters in B. The C weight makes the
// successful 12 B + 15 C Gludio roster the starting point. Dion's 27 B and
// 40 B/C runs had much more room for recovery than its 27 B/C run.
const GLUDIO_STRENGTH = 12 + 15 * C_GEAR;
const DION_STRENGTH = 27;
const STRENGTH_EPSILON = 1e-9;
// Allow a near-ready clan to make up the difference while preparing.
const MIN_ENROLLMENT_STRENGTH = 0.9;
const GUARD_RANGE = 950;
// Helmets (slot 6) are optional from C-grade onward (PersonalGearProgression.isCGradeHelmet);
// score core body/gloves/boots slots, counting full-body armor (slot 15) as chest + legs.
const ARMOR_SLOTS = new Set([9, 10, 11, 12, 15]);
const FRIENDLY_TARGETS = new Set(['friendly', 'party', 'ally']);
const HEAL_TYPES = new Set([SkillRules.HEAL, SkillRules.HEAL_STATIC, SkillRules.HEAL_PERCENT,
    SkillRules.HEAL_CLEANSE, SkillRules.HEAL_HOT, SkillRules.HOT]);
const pressureByCastle = new WeakMap();

function memberStrength(member, skills = ColdCombat.skillsFor(member)) {
    const armor = new Map();
    let weaponRank = -1;
    let highestRank = 0;
    for (const held of Object.values(member.inventory || {})) {
        if (held?.amount <= 0 || !held?.equipped && !held?.equippedSlots?.length) continue;
        const item = ItemTemplateIndex.findLast(Data.items, held.selfId, memberStrength);
        if (!item) continue;
        const slots = Gear.equippedSlotsFor(held, item.etc?.slot);
        if (!slots.length) continue;
        const rank = Grade.rankOf(item.etc?.rank);
        highestRank = Math.max(highestRank, rank);
        for (const slot of slots) {
            if (slot === 7 || slot === 14) weaponRank = Math.max(weaponRank, rank);
            if (ARMOR_SLOTS.has(slot)) armor.set(slot, Math.max(armor.get(slot) ?? 0, rank));
        }
    }
    if (armor.has(15)) {
        armor.delete(10);
        armor.delete(11);
    }
    let armorWeight = 0;
    let armorRankSum = 0;
    for (const [slot, rank] of armor) {
        const weight = slot === 15 ? 2 : 1;
        armorWeight += weight;
        armorRankSum += rank * weight;
    }
    const level = Number(member.level) || 1;
    const armorRank = armorWeight ? armorRankSum / armorWeight : 0;
    const grade = Math.min(weaponRank, armorRank);
    const gear = Math.max(0, 1 + (grade - B_RANK) * (1 - C_GEAR)) * Math.min(1, armorWeight / 4);
    const expertise = skills.find(skill => Number(skill.selfId) === 239)?.level ?? Grade.rankOf(Grade.gradeForLevel(level));
    const gradePenalty = highestRank > expertise ? 0.22 : 1;
    // The level ramp puts the measured veteran B/C roster above Dion's margin.
    return Math.max(0, (level - 50) / 15) * gear * gradePenalty;
}

function routePressure(castle, profile) {
    const cached = pressureByCastle.get(castle);
    if (cached) return cached;
    // Use the front assault route from the trials. These are siege posts and
    // the guards close enough to threaten a stage, including wall positions.
    // Static coordinates keep registration independent of live gate states.
    const front = profile.approaches[0];
    const steps = front.steps || profile.steps;
    const approachPoints = gate => [gate?.outside, gate?.strike, gate?.inside];
    const points = [...(front.via || []), front.bridgeEntry, front.golemDeploy,
        ...approachPoints(front), ...(front.firingPoints || []),
        ...steps.flatMap(step => [step.entry, step.zone?.point, step.tower?.point,
            ...approachPoints(step.gate), step.anchor, step.seal])].filter(Boolean);
    const posts = [...(front.defenses || []), ...steps.flatMap(step =>
        [step.zone, ...(step.gate?.defenses || [])].filter(Boolean))];
    const loads = points.map(() => 0);
    let total = 0;
    for (const [, id, locX, locY, locZ] of castle.guards) {
        const loc = { locX, locY, locZ };
        const nearby = points.map(point => distance(point, loc) <= GUARD_RANGE);
        if (!nearby.some(Boolean) && !posts.some(post => contains(loc, post))) continue;
        const level = (NPC_TEMPLATES.get(id) || Data.npcRow(id))?.template.level ?? 56;
        const weight = Math.max(0.5, 1 + (level - 56) / 14);
        total += weight;
        nearby.forEach((exposed, index) => { if (exposed) loads[index] += weight; });
    }
    const pressure = { total, peak: Math.max(0, ...loads) };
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

function canBreachByHand(castle, profile, fighters, reserve, duration) {
    const melee = fighters.filter(({ member, strength }) => strength >= C_GEAR && canAttackGateByHand(member));
    const outside = melee.filter(({ member }) => !reserve.includes(member.characterId)).length;
    const hp = new Map(castle.doors.map(door => [door.id, door.hp]));
    const sealSeconds = Data.skills.find(skill => skill.selfId === SEAL).time.hitTime / 1000;
    return profile.approaches.some(approach => {
        if (approach.golem) return false;
        let seconds = handBreachSeconds(hp.get(approach.door), outside);
        for (const step of approach.steps || profile.steps) {
            if (step.gate?.golem) return false;
            if (step.gate) seconds += handBreachSeconds(hp.get(step.gate.door), melee.length);
            if (step.seal) seconds += sealSeconds;
        }
        return seconds * 1000 < duration;
    });
}

function planRoster(castle, members, leaderId, duration = settings({}, castle).duration) {
    const profile = profileFor(castle.id);
    if (!profile) return null;
    const fighters = members.map(member => {
        const skills = ColdCombat.skillsFor(member);
        return { member, strength: memberStrength(member, skills), skills };
    }).sort((a, b) => b.strength - a.strength || a.member.characterId - b.member.characterId);
    const required = requiredStrength(castle, profile);
    const strength = fighters.reduce((sum, entry) => sum + entry.strength, 0);
    if (strength + STRENGTH_EPSILON < required * MIN_ENROLLMENT_STRENGTH) return null;
    if (!fighters.some(({ member, strength, skills }) =>
        strength >= C_GEAR && Roles.isTank(member) && skills.some(skill => skill.selfId === 28))
        || !fighters.some(({ skills, strength }) => strength >= C_GEAR && canHealOthers(skills))) return null;
    const engineers = fighters.filter(({ member }) => siegeSkill(member)).slice(0, 2)
        .map(({ member }) => member.characterId);
    if (engineers.length < (profile.minEngineers || 0)) return null;
    const extras = fighters.filter(({ strength, member }) =>
        strength < C_GEAR && member.characterId !== leaderId && !engineers.includes(member.characterId));
    const extraIds = extras.map(({ member }) => member.characterId);
    const formation = formPartyPlan(members, leaderId, engineers, extraIds);
    if (!formation) return null;
    const { parties, overflow } = formation;
    const reserve = campGuard(members, leaderId, engineers, extraIds);
    if (!engineers.length && !canBreachByHand(castle, profile, fighters, reserve, duration)) return null;
    // Surplus recruits and fighters outside the supported parties can bring
    // whatever combat supplies they have. The supplied group must still
    // meet the threshold and be able to breach the gate.
    let surplus = Math.max(0, strength - required) + STRENGTH_EPSILON;
    const reinforcements = [];
    const optional = new Set([...extraIds, ...overflow]);
    let supplied = fighters;
    for (const entry of fighters.slice().reverse()) {
        const id = entry.member.characterId;
        if (!optional.has(id)) continue;
        if (entry.strength > surplus) break;
        if (!engineers.length && entry.strength >= C_GEAR && canAttackGateByHand(entry.member)) {
            const remaining = supplied.filter(fighter => fighter !== entry);
            if (!canBreachByHand(castle, profile, remaining, reserve, duration)) continue;
            supplied = remaining;
        }
        reinforcements.unshift(id);
        surplus -= entry.strength;
    }
    return { parties, engineers, reserve, reinforcements };
}

module.exports = { planRoster, memberStrength, requiredStrength };
