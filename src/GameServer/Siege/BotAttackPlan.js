'use strict';

const NativeAddon = require('../../NativeAddon');
const { distance } = require('./Rules');
const { profileFor } = require('./BotSiegeProfiles');
const SkillRules = require('../Skills/C4SkillRules');

const requireSiegeAddon = NativeAddon.createRequiredLoader([
    'siegeFormPartyPlan',
    'siegeCampGuard',
    'siegeSelectApproach'
]);

const skillsFor = member => invoke('GameServer/Bot/Population/ColdCombatProfile').skillsFor(member);
const hasRecharge = member => skillsFor(member).some(skill => skill.selfId === 1013);

function hasPartyBuff(member) {
    return skillsFor(member).some(skill => {
        const semantic = SkillRules.resolveCached(skill);
        return semantic.effectType === 'buff' && ['friendly', 'party', 'ally'].includes(semantic.target) && !semantic.notUsedInC4;
    });
}

function canAttackGateByHand(member, partyRole) {
    const roles = invoke('GameServer/Bot/AI/BotRoles');
    return partyRole !== 'ranged' && !roles.isRanged(member) && !roles.usesCasterWeaponCombat(member);
}

function toPlanMember(member, roles) {
    return {
        characterId: Number(member.characterId),
        level: Number(member.level) || 1,
        isRanged: roles.isRanged(member),
        isTank: roles.isTank(member),
        isHealer: roles.isHealer(member),
        canBuff: roles.canBuff(member),
        hasRecharge: hasRecharge(member),
        hasPartyBuff: hasPartyBuff(member),
        roleKind: roles.inferRole(member) || 'other'
    };
}

function formPartyPlan(members, leaderId, engineers = [], reinforcements = []) {
    const roles = invoke('GameServer/Bot/AI/BotRoles');
    return requireSiegeAddon().siegeFormPartyPlan(
        members.map(m => toPlanMember(m, roles)),
        Number(leaderId),
        engineers.map(Number),
        reinforcements.map(Number)
    ) ?? null;
}

function campGuard(members, leaderId, engineers, reinforcements = []) {
    const roles = invoke('GameServer/Bot/AI/BotRoles');
    return requireSiegeAddon().siegeCampGuard(
        members.map(m => toPlanMember(m, roles)),
        Number(leaderId),
        engineers.map(Number),
        reinforcements.map(Number)
    );
}

function siegeSkill(member) {
    const matches = skillsFor(member);
    return matches.find(skill => skill.selfId === 13)?.selfId || matches.find(skill => skill.selfId === 299)?.selfId;
}

function siegeMaterials(member, leaderId, engineers) {
    const requirements = new Map();
    const add = (id, count) => {
        if (id > 0 && count > 0) requirements.set(id, (requirements.get(id) || 0) + count);
    };
    if (member.characterId === leaderId) add(2131, 300);
    if (engineers.includes(member.characterId)) {
        const skill = invoke('GameServer/DataCache').skills.find(row => row.selfId === siegeSkill(member));
        const level = skill?.levels[0];
        if (level && skill.summon) {
            const attempts = engineers.length === 1 ? 2 : 1;
            add(level.itemId, level.itemCount * attempts);
            add(skill.summon.itemIdOT, level.itemCountOT * skill.summon.itemConsumeSteps * attempts);
        }
    }
    return [...requirements].map(([id, count]) => ({ id, count, purpose: 'siege_supply' }));
}

function supplyList(member, leaderId, engineers) {
    const shots = invoke('GameServer/Inventory/ShotStock');
    const potions = invoke('GameServer/Bot/AI/HealingPotionStock');
    const arrows = invoke('GameServer/Inventory/ArrowStock');
    const shot = shots.planForState(member);
    const ranged = invoke('GameServer/Bot/AI/BotRoles').isRanged(member);
    const result = siegeMaterials(member, leaderId, engineers);
    result.push({ id: 736, count: 1, purpose: 'siege_supply' });
    if (shot.selfId) {
        const actionsPerMinute = ranged ? 25 : 40;
        const count = actionsPerMinute * 25 * shot.perAction - shots.beginnerAmount(member, shot);
        if (count > 0) result.push({ id: shot.selfId, count, purpose: 'raid_supply' });
    }
    const potion = potions.purchasePotionFor(member);
    const reserve = Math.max(15, potions.targetAmountFor(member));
    const potionsOnHand = Object.values(potions.stockAmounts(member, { targetAmount: reserve })).reduce((a, b) => a + b, 0);
    if (potionsOnHand < reserve) {
        result.push({
            id: potion.selfId,
            count: reserve - potionsOnHand + (member.inventory?.[potion.selfId]?.amount || 0),
            purpose: 'siege_supply'
        });
    }
    const arrow = arrows.currentId(member);
    if (arrow) result.push({ id: arrow, count: arrows.KEEP_FLOOR, purpose: 'siege_supply' });
    return result.filter(item => (member.inventory?.[item.id]?.amount || 0) < item.count);
}

function openedApproach(siege) {
    const routes = profileFor(siege.definition.id)?.approaches;
    return routes?.find(route => siege.doors.get(route.door)?.siegeOpen || siege.doors.get(route.door)?.isDead())
        || (siege.definition.doors?.some(door => door.group === 'outer' && (siege.doors.get(door.id)?.siegeOpen || siege.doors.get(door.id)?.isDead())) ? routes?.[0] : undefined);
}

function towerIntact(siege, tower) {
    return siege.state.battle.towers[tower.id] !== 0;
}

function handBreachSeconds(hp, meleeCount) {
    return meleeCount > 0 ? hp / (meleeCount * 65) : Infinity;
}

function selectApproach(siege, engineers, meleeCount) {
    const opened = openedApproach(siege);
    if (opened) return opened;
    const { approaches, camp } = profileFor(siege.definition.id);
    const geo = invoke('GameServer/Geodata/GeodataEngine');
    const siegeGate = { ...approaches[0], golem: true };
    const options = [...approaches, siegeGate].filter(entry => siege.doors.has(entry.door));
    const candidates = options.map((entry, index) => {
        const { locX, locY, locZ } = entry.outside;
        const defenders = [...siege.guards.values()].filter(({ spawnOrigin: from }) => distance(from, entry.outside) < 900
            && geo.hasLineOfSight(from.locX, from.locY, from.locZ, locX, locY, locZ)).length;
        return {
            index,
            isGolem: Boolean(entry.golem),
            outside: entry.outside,
            defenders,
            doorHp: siege.doors.get(entry.door)?.fetchHp() || 0
        };
    });
    const idx = requireSiegeAddon().siegeSelectApproach(candidates, engineers.length > 0, Math.max(0, Number(meleeCount) || 0), camp);
    return idx == null ? undefined : options[idx];
}

function overwhelmed(memberCount, outsideCount, flag) {
    return flag?.hp === 0 && outsideCount * 5 > memberCount * 4;
}

module.exports = {
    formPartyPlan, campGuard, siegeSkill, siegeMaterials, supplyList, openedApproach, towerIntact, selectApproach,
    overwhelmed, canAttackGateByHand, handBreachSeconds
};
