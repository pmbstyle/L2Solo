'use strict';

const { distance } = require('./Rules');
const { profileFor } = require('./BotSiegeProfiles');
const SkillRules = require('../Skills/C4SkillRules');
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

function formSupportedParties(members, leaderId, engineers) {
    if (!members.length) return [];
    const roles = invoke('GameServer/Bot/AI/BotRoles');
    const size = Math.ceil(members.length / 9);
    const groups = Array.from({ length: size }, () => []);
    const sorted = [...members].sort((a, b) => a.characterId - b.characterId);
    const leader = sorted.find(member => member.characterId === leaderId);
    if (!leader) return [];
    const remaining = sorted.filter(member => member !== leader);
    groups[0].push(leader);
    for (const member of remaining.filter(member => engineers.includes(member.characterId))) {
        groups[0].push(member);
        remaining.splice(remaining.indexOf(member), 1);
    }
    const recharges = new Set(sorted.filter(hasRecharge));
    const buffers = new Set(sorted.filter(hasPartyBuff));
    for (const match of [
        member => recharges.has(member),
        member => roles.isHealer(member),
        member => buffers.has(member),
        member => roles.isTank(member),
        member => roles.inferRole(member) === 'mage',
        member => roles.inferRole(member) === 'archer',
        () => true
    ]) {
        for (const member of remaining.filter(match)) {
            const ranged = roles.isRanged(member);
            const manaCoverage = group => Number(ranged && group.some(support => recharges.has(support)));
            const counterFire = group => Number(ranged && groups.length > 1 && group === groups[1]);
            const group = groups.filter(g => g.length < 9)
                .sort((a, b) => manaCoverage(b) - manaCoverage(a)
                    || (buffers.has(member) ? Number(a.some(s => buffers.has(s))) - Number(b.some(s => buffers.has(s))) : 0)
                    || counterFire(b) - counterFire(a)
                    || a.filter(match).length - b.filter(match).length || a.length - b.length)[0];
            group.push(member);
            remaining.splice(remaining.indexOf(member), 1);
        }
    }
    if (groups.some(group => !group.some(member => buffers.has(member))
        || group.some(member => roles.isRanged(member)) && !group.some(member => recharges.has(member)))) return [];
    return groups.map(group => group.map(member => member.characterId));
}

function formPartyPlan(members, leaderId, engineers = [], reinforcements = []) {
    let formed = formSupportedParties(members, leaderId, engineers);
    if (formed.length) return { parties: formed, overflow: [] };

    // Make as many supported parties as the clan can staff. Keep leaders,
    // engineers and learned support in the pool, and prefer experienced
    // fighters for these parties.
    const roles = invoke('GameServer/Bot/AI/BotRoles');
    const extra = new Set(reinforcements);
    const essential = new Set(members.filter(member => member.characterId === leaderId || engineers.includes(member.characterId)
        || hasPartyBuff(member) || hasRecharge(member) || roles.isTank(member) || roles.isHealer(member)));
    const fighters = members.filter(member => !essential.has(member))
        .sort((a, b) => Number(extra.has(a.characterId)) - Number(extra.has(b.characterId))
            || b.level - a.level || a.characterId - b.characterId);
    for (let capacity = Math.floor((members.length - 1) / 9) * 9; capacity >= essential.size && capacity > 0; capacity -= 9) {
        formed = formSupportedParties([...essential, ...fighters.slice(0, capacity - essential.size)], leaderId, engineers);
        if (formed.length) break;
    }
    if (!formed.length) return null;
    const assigned = new Set(formed.flat());
    const rechargers = new Set(members.filter(hasRecharge).map(member => member.characterId));
    const overflow = [];
    for (const member of members.filter(member => !assigned.has(member.characterId))) {
        const party = formed.find(group => group.length < 9
            && (!roles.isRanged(member) || group.some(id => rechargers.has(id))));
        if (party) party.push(member.characterId);
        else {
            if (!overflow.length || overflow.at(-1).length === 9) overflow.push([]);
            overflow.at(-1).push(member.characterId);
        }
    }
    return { parties: [...formed, ...overflow], overflow: overflow.flat() };
}

function campGuard(members, leaderId, engineers, reinforcements = []) {
    const roles = invoke('GameServer/Bot/AI/BotRoles');
    return members.filter(member => member.characterId !== leaderId && !engineers.includes(member.characterId)
        && !roles.isTank(member) && !roles.isHealer(member) && !roles.canBuff(member))
        .sort((a, b) => Number(reinforcements.includes(b.characterId)) - Number(reinforcements.includes(a.characterId))
            || Number(roles.isRanged(a)) - Number(roles.isRanged(b)))
        .slice(0, 2).map(member => member.characterId);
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
    if (potionsOnHand < reserve) result.push({ id: potion.selfId, count: reserve - potionsOnHand
        + (member.inventory?.[potion.selfId]?.amount || 0), purpose: 'siege_supply' });
    const arrow = arrows.currentId(member);
    if (arrow) result.push({ id: arrow, count: arrows.KEEP_FLOOR, purpose: 'siege_supply' });
    return result.filter(item => (member.inventory?.[item.id]?.amount || 0) < item.count);
}

function openedApproach(siege) {
    const routes = profileFor(siege.definition.id)?.approaches;
    // Both leaves of the main gate lead to the same courtyard entrance.
    return routes?.find(route => siege.doors.get(route.door)?.siegeOpen || siege.doors.get(route.door)?.isDead())
        || (siege.definition.doors?.some(door => door.group === 'outer' && (siege.doors.get(door.id)?.siegeOpen || siege.doors.get(door.id)?.isDead())) ? routes?.[0] : undefined);
}

function towerIntact(siege, tower) {
    return siege.state.battle.towers[tower.id] !== 0;
}

// Estimated damage per attacking melee fighter from the Gludio hand breach.
function handBreachSeconds(hp, meleeCount) {
    return meleeCount > 0 ? hp / (meleeCount * 65) : Infinity;
}

function selectApproach(siege, engineers, meleeCount) {
    const opened = openedApproach(siege);
    if (opened) return opened;
    const { approaches, camp } = profileFor(siege.definition.id);
    const geo = invoke('GameServer/Geodata/GeodataEngine');
    // Use the Gludio hand damage estimate for the members who can hit the gate.
    const siegeGate = { ...approaches[0], golem: true };
    return [...approaches, siegeGate]
        .filter(entry => siege.doors.has(entry.door) && (entry.golem ? engineers.length : meleeCount > 0))
        .map(entry => {
            const { locX, locY, locZ } = entry.outside;
            const defenders = [...siege.guards.values()].filter(({ spawnOrigin: from }) => distance(from, entry.outside) < 900
                && geo.hasLineOfSight(from.locX, from.locY, from.locZ, locX, locY, locZ));
            const hp = siege.doors.get(entry.door)?.fetchHp() || 0;
            const seconds = distance(camp, entry.outside) / 120 + defenders.length * 3
                + (entry.golem ? 300 + hp / 3000 : handBreachSeconds(hp, meleeCount));
            return { entry, seconds };
        }).sort((a, b) => a.seconds - b.seconds)[0]?.entry;
}

function overwhelmed(memberCount, outsideCount, flag) {
    return flag?.hp === 0 && outsideCount * 5 > memberCount * 4;
}

module.exports = { formPartyPlan, campGuard, siegeSkill, siegeMaterials, supplyList, openedApproach, towerIntact, selectApproach,
    overwhelmed, canAttackGateByHand, handBreachSeconds };
