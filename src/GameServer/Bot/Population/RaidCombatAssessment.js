'use strict';

// Shared native raid forecast. Roster ownership and role composition belong to
// the caller; damage, regen, defenses, healing and physical shot supply do not.
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const Combat = invoke('GameServer/Bot/Population/ColdCombatProfile');
const Gear = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
const Shots = invoke('GameServer/Inventory/ShotStock');
const F = invoke('GameServer/Formulas');
const HitRules = invoke('GameServer/Combat/HitRules');
const Rules = invoke('GameServer/Skills/C4SkillRules');
const GrandBossRules = require('../../RaidBoss/GrandBossRules');
const Minions = [...require('../../../../data/Npcs/Minions/c4_raid_bosses.json'),
    ...GrandBossRules.data.minions.filter(row => !row.passive)];
const Supply = require('./RaidSupplyPolicy');
const Healing = require('./RaidHealingEstimate');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botRaidAssessStagingLocation', 'botRaidAssessAttack', 'botRaidAssessTankArmor',
    'botRaidAssessEquipmentFailures', 'botRaidAssessDamageEstimateEval',
    'botRaidAssessHorizonFits', 'botRaidAssessPreSupply', 'botRaidAssessShotPlans', 'botRaidAssessFinalize'
])();

const id = s => Number(s?.characterId ?? s?.id);
const guards = new Map();
for (const row of Minions) {
    const key = Number(row.bossId);
    if (!guards.has(key)) guards.set(key, []);
    guards.get(key).push(row);
}

function stagingLocation(members) {
    return addon.botRaidAssessStagingLocation(members.map(member => {
        const loc = member?.loc || member?.location || member;
        const hasXy = loc?.locX != null && loc?.locY != null && loc.locX !== '' && loc.locY !== '';
        const hasZ = loc?.locZ != null && loc.locZ !== '';
        return { hasXy, locX: hasXy ? Number(loc.locX) : 0, locY: hasXy ? Number(loc.locY) : 0, hasZ, locZ: hasZ ? Number(loc.locZ) : 0 };
    }));
}

function prepared(members, timestamp) {
    const staging = stagingLocation(members);
    let states = structuredClone(members).map(s => {
        const p = Combat.profileFor(s);
        return { ...s, loc: { ...staging }, vitals: { hp: p.maxHp, maxHp: p.maxHp, mp: p.maxMp, maxMp: p.maxMp } };
    });
    const resolver = invoke('GameServer/Bot/Population/BackgroundResolver');
    let at = timestamp;
    for (let pass = 0; pass < 6; pass++) {
        const preparation = resolver.prepareRaidParty(states, at);
        states = preparation.memberResults.map(({ state, result }) => ({ ...state, ...result.patch }));
        if (preparation.ready) {
            const readyAt = preparation.nextResolveAt;
            return {
                states: states.map(s => {
                    const p = Combat.fightProfile(s, readyAt);
                    return { ...s, vitals: { hp: p.maxHp, maxHp: p.maxHp, mp: p.maxMp, maxMp: p.maxMp } };
                }),
                at: readyAt,
                ready: true
            };
        }
        const next = preparation.nextResolveAt;
        states = states.map(s => ({ ...s, ...resolver.resolveRest({ ...s, activity: 'resting' }, next - at, next, { party: true }).patch }));
        at = next;
    }
    return { states, at, ready: false };
}

const preparedProfiles = new WeakMap();
function fightersFor(preparation, roleFor) {
    let held = preparedProfiles.get(preparation);
    if (!held || held.roleFor !== roleFor) {
        held = { roleFor, fighters: preparation.states.map(state => ({ state, role: roleFor(state),
            profile: Combat.fightProfile(state, preparation.at) })) };
        preparedProfiles.set(preparation, held);
    }
    return held.fighters;
}

function attack(p, target, charged, at = Date.now()) {
    const cycle = Combat.normalAttackMs(p, at);
    const sources = Combat.statSnapshot(p, at);
    // The fight's modifier of a normal hit (HitRules.targetModifier: a knife meets no dagger weakness).
    const modifier = HitRules.targetModifier({ weaponKind: p.equipment?.weaponKind, race: target.race, undead: target.undead === true },
        stat => Combat.npcVulnerability(target, stat), stat => Combat.statMultiplier(p, stat, at, sources));
    return addon.botRaidAssessAttack({
        cycle: Number(cycle), pAccur: Number(p.accur), targetEvasion: Number(target.evasion),
        modifier: Number(modifier), pCritical: Number(p.critical),
        critDamageMul: Number(Combat.statMultiplier(p, 'pCritDamageMul', at, sources)),
        critDamageAdd: Number(Combat.statAdd(p, 'pCritDamageAdd', at, sources)),
        pAtk: Number(p.pAtk), targetPDef: Number(target.pDef), charged: charged !== false
    });
}

function collectTankArmorSlots(state) {
    const items = require('../../Item/ItemTemplateIndex');
    const data = invoke('GameServer/DataCache');
    const slots = [];
    for (const row of Object.values(state.inventory || {})) {
        if (!(row.amount > 0) || !(row.equipped || row.equippedCount > 0)) continue;
        const item = items.find(data.items, row.selfId);
        const kind = item?.template?.kind;
        for (const slot of Gear.equippedSlotsFor(row, item?.etc?.slot)) {
            if (Number.isInteger(slot)) slots.push({ slot, isShield: kind === 'Armor.Shield', isChain: kind === 'Armor.Chain' });
        }
    }
    return slots;
}

// Check native worn slots and compatible heavy body pieces. Grade is not a
// defense stat: the combat profile below owns P.Def, enchants and passives.
function tankArmor(state) {
    return addon.botRaidAssessTankArmor(collectTankArmorSlots(state));
}

// The offense calculation shared by target screening and full admission.
// It consumes prepared native profiles; no new buffs, gear or shot stock are invented.
function guardProfiles(npc) {
    const data = invoke('GameServer/DataCache'), items = require('../../Item/ItemTemplateIndex');
    return (guards.get(Number(npc.selfId)) || []).map(r => ({
        profile: Combat.npcCombatStats(items.find(data.npcs, r.minionId)), count: Number(r.max || r.min || 0),
        respawnSeconds: Number(r.respawnMs || 300000) / 1000 }));
}

function damageEstimate(damage, npc, { offenseFor = null, maxFightSeconds = 720, at = Date.now() } = {}) {
    const boss = Combat.npcCombatStats(npc);
    if (!boss) return null;
    const regen = Number(npc.vitals?.revHp || 0) / 3;
    const adds = guardProfiles(npc);
    const isGrand = GrandBossRules.isGrandBoss(npc);
    const evaluate = horizon => {
        const hit = (fighter, target) => offenseFor ? offenseFor(fighter, target, horizon)
            : attack(fighter.profile, target, fighter.charged !== false, at);
        const attacks = damage.map(f => ({ fighter: f, ...hit(f, boss) }));
        if (offenseFor) for (const action of attacks) {
            action.reserveRate = action.usesShots !== false ? action.reserveRate ?? action.rate : 0;
            for (const guard of adds) if (guard.profile) {
                const guardAction = hit(action.fighter, guard.profile);
                if (guardAction.usesShots !== false) action.reserveRate = Math.max(action.reserveRate, guardAction.reserveRate ?? guardAction.rate);
            }
            action.usesShots = action.reserveRate > 0;
        }
        const totalBossDps = attacks.reduce((sum, a) => sum + a.dps * (a.fighter.contribution ?? 1), 0);
        const needAdds = totalBossDps * 0.85 > regen;
        const guardInputs = adds.map(a => ({
            maxHp: Number(a.profile?.maxHp || 0), count: Number(a.count), respawnSeconds: Number(a.respawnSeconds),
            hasProfile: Boolean(a.profile),
            totalWeightedDps: needAdds && a.profile ? damage.reduce((value, f) => value + hit(f, a.profile).dps * (f.contribution ?? 1), 0) : 0
        }));
        const ev = addon.botRaidAssessDamageEstimateEval(Number(boss.maxHp), regen, isGrand, totalBossDps, guardInputs);
        return { attacks, grossDps: ev.grossDps, regen: ev.regen, adds, addSeconds: ev.addSeconds, seconds: ev.seconds, complete: ev.complete };
    };
    if (!offenseFor) return evaluate(maxFightSeconds);
    let low = 0, high = Math.max(.001, maxFightSeconds), result;
    for (let part = 64; part >= 1; part /= 2) {
        const horizon = high / part;
        result = evaluate(horizon);
        if (addon.botRaidAssessHorizonFits(result.grossDps, regen, result.seconds, horizon)) { high = horizon; break; }
        low = horizon;
    }
    if (!addon.botRaidAssessHorizonFits(result.grossDps, regen, result.seconds, high)) return result;
    for (let pass = 0; pass < 6; pass++) {
        const mid = (low + high) / 2, candidate = evaluate(mid);
        if (addon.botRaidAssessHorizonFits(candidate.grossDps, regen, candidate.seconds, mid)) { high = mid; result = candidate; }
        else low = mid;
    }
    return { ...result, seconds: high };
}

function equipmentFailures(members, roleFor = Roles.inferRole, readinessCache = null) {
    return addon.botRaidAssessEquipmentFailures(members.map(s => {
        const key = id(s);
        let g = readinessCache?.get(key);
        if (!g) { g = Gear.combatReadiness(s); readinessCache?.set(key, g); }
        const isTank = roleFor(s) === 'tank';
        return { hasWeapon: Boolean(g.hasWeapon), armorCount: Number(g.armorCount || 0), isTank,
            tankArmorSlots: isTank ? collectTankArmorSlots(s) : [] };
    }));
}

function assessment(members, spot, { timestamp = Date.now(), maxFightSeconds = 720, reserve = 1.3,
    preparation = null, fundSupplies = false, roleFor = Roles.inferRole, compositionReady = true,
    levelAllowed = () => true, readinessCache = null, offenseEstimate = null, coreMemberIds = null } = {}) {
    const failEarly = (reason, unchecked) => ({ ready: false, reason, reasons: [reason], unchecked });
    if (!compositionReady) return failEarly('raid_composition', ['equipment', 'combat']);
    const level = Number(spot.avgLevel);
    if (members.some(s => !levelAllowed(s, level))) return failEarly('raid_level', ['equipment', 'combat']);
    const data = invoke('GameServer/DataCache'), item = require('../../Item/ItemTemplateIndex');
    const core = member => !coreMemberIds || coreMemberIds.includes(id(member));
    const equipReasons = equipmentFailures(members.filter(core), roleFor, readinessCache);
    if (equipReasons.length) return { ready: false, reason: equipReasons[0], reasons: equipReasons, unchecked: ['combat'] };
    const prep = preparation || prepared(members, timestamp);
    if (!prep.ready) return failEarly('raid_preparation_mana', ['combat']);
    const npc = item.find(data.npcs, spot.raidBossTemplateId);
    const boss = Combat.npcCombatStats(npc);
    if (!boss) return failEarly('raid_template_missing', ['combat']);
    const fighters = fightersFor(prep, roleFor), coreFighters = fighters.filter(f => core(f.state));
    const estimate = offenseEstimate || damageEstimate(fighters.filter(f => f.role !== 'healer'), npc, { at: prep.at });
    const { attacks, grossDps, regen, adds, addSeconds, seconds } = estimate;
    if (!Number.isFinite(grossDps) || !Number.isFinite(regen) || fighters.some(f =>
        ![f.profile.pDef, f.profile.maxHp].every(v => Number.isFinite(v) && v > 0))) return failEarly('raid_profile_invalid', ['combat']);
    const tank = coreFighters.find(f => f.role === 'tank');
    const tankDefender = Combat.defenderView(tank.profile, prep.at), tankSources = Combat.statSnapshot(tank.profile, prep.at);
    const incoming = target => {
        const bow = target.weaponKind === 'Weapon.Bow';
        const modifier = HitRules.targetModifier({ weaponKind: String(target.weaponKind || '') },
            stat => Combat.statMultiplier(tank.profile, stat, prep.at, tankSources), () => 1);
        const damage = HitRules.expectedMelee(Combat.attackerView(target), tankDefender, {
            bow, modifier, hitChance: Combat.expectedHitChance(target.accur, tank.profile.evasion) });
        return damage * 1000 / Math.max(250, F.normalAttackMs(target.atkSpd, { bow }));
    };
    const bossIncoming = incoming(boss);
    const addIncoming = adds.reduce((sum, a) => sum + (a.profile ? incoming(a.profile) * a.count : 0), 0);
    const offense = invoke('GameServer/Npc/NpcSkills').combatSkillsFor({ fetchSelfId: () => npc.selfId,
        fetchLevel: () => level, fetchMaxHp: () => boss.maxHp, fetchHp: () => boss.maxHp })
        .filter(s => [Rules.DAMAGE, Rules.DAMAGE_EFFECT, Rules.DRAIN].includes(s.fetchSkillType()) && s.fetchPower() > 0);
    const pre = addon.botRaidAssessPreSupply({
        grossDps: Number(grossDps), regen: Number(regen), seconds: Number(seconds), addSeconds: Number(addSeconds),
        maxFightSeconds: Number(maxFightSeconds), bossPAtk: Number(boss.pAtk), bossMAtk: Number(boss.mAtk),
        bossIncoming, addIncoming,
        fighters: coreFighters.map(f => ({ pDef: Number(f.profile.pDef), mDef: Number(f.profile.mDef),
            maxHp: Number(f.profile.maxHp), isCore: true, isTank: f === tank })),
        skills: offense.map(sk => ({ isSpell: Boolean(sk.fetchSpell()), power: Number(sk.fetchPower()),
            reuseMs: Number(sk.fetchReuseTime()), hitTimeMs: Number(sk.fetchHitTime()),
            isArea: ['aura', 'area', 'front_area'].includes(sk.fetchSemantic().sourceTarget) }))
    });
    const defense = { tankId: id(tank.state), pDef: tank.profile.pDef, maxHp: tank.profile.maxHp,
        requiredHp: pre.tankRequiredHp, bossDps: bossIncoming, guardDps: addIncoming };
    if (pre.earlyReturn) {
        return { ready: pre.reasons.length === 0, reason: pre.reasons[0] || 'raid_ready', reasons: pre.reasons,
            unchecked: pre.unchecked, grossDps: pre.grossDps, regen: pre.regen,
            ...(pre.includeSeconds ? { seconds: pre.seconds } : {}), defense };
    }
    const shotRes = addon.botRaidAssessShotPlans(pre.seconds, Number(reserve), Boolean(fundSupplies),
        attacks.filter(a => a.fighter.charged !== false && a.usesShots !== false).map(a => {
            const f = a.fighter, plan = Shots.planForState(f.state);
            return { id: id(f.state), selfId: plan.selfId ?? undefined,
                stock: Number(f.state.inventory?.[plan.selfId]?.amount || 0) + Shots.beginnerAmount(f.state, plan),
                perAction: Number(plan.perAction), reserveRate: Number(a.reserveRate ?? a.rate) };
        }));
    const shotPlans = shotRes.shotPlans.map(s => ({ ...s, selfId: s.selfId ?? null }));
    const reasons = shotRes.shotReserveFailed ? [...pre.reasons, 'raid_shot_reserve'] : pre.reasons;
    const healing = Healing.capacity(coreFighters.filter(f => f.role === 'healer'),
        { ...tank.state, vitals: { ...tank.state.vitals, maxHp: tank.profile.maxHp } }, seconds, prep.at);
    const supplies = fundSupplies ? Supply.supplies(members, shotPlans, timestamp) : null;
    const fin = addon.botRaidAssessFinalize(reasons, Number(healing), pre.healingRequired,
        supplies ? supplies.map(s => ({ available: Number(s.available), missing: Number(s.missing),
            cash: Number(s.cash), reserveCostOrCost: Number(s.reserveCost ?? s.cost) })) : undefined);
    return { ready: fin.ready, reason: fin.reason, reasons: fin.reasons, unchecked: pre.unchecked,
        seconds: pre.seconds, grossDps: pre.grossDps, regen: pre.regen, shotPlans,
        healing, healingRequired: pre.healingRequired, defense, ...(supplies ? { supplies } : {}),
        ...(fin.ready ? { kits: members.map(s => [id(s), Combat.kitEvents(s).join(':')]) } : {}) };
}

module.exports = { prepared, fightersFor, tankArmor, equipmentFailures, attack, guardProfiles, damageEstimate, assessment };
