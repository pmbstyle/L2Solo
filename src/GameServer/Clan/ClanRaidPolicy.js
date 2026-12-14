'use strict';

const loadNative = require('../../NativeAddon').createRequiredLoader([
    'clanRaidPolicyAvailableMember', 'clanRaidPolicyFilterAvailable', 'clanRaidPolicyRaidRole',
    'clanRaidPolicyCoreArmorSummary', 'clanRaidPolicyTankArmorRequirement', 'clanRaidPolicyEffectiveCombatLevel',
    'clanRaidPolicyNeedsCoreArmor', 'clanRaidPolicyCombatCapable', 'clanRaidPolicyFeasibility',
    'clanRaidPolicyComposition', 'clanRaidPolicyRankMembers', 'clanRaidPolicySelectRankedMembers',
    'clanRaidPolicySelectFillers', 'clanRaidPolicyShouldExpandHelpers', 'clanRaidPolicyRankHelperCandidates',
    'clanRaidPolicyFinalizeAssessment'
]);
const ClanPolicy = invoke('GameServer/Clan/ClanSimulationPolicy');
const Gear = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
const GradeRule = invoke('GameServer/Bot/AI/GearGradeRule');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const SpotRisk = invoke('GameServer/Bot/Population/SpotRiskPolicy');
const Priority = require('../Bot/Population/RaidRosterPriority');
const Expedition = require('./ClanRaidExpedition');
let GrandBossRules = null, CandidateCapabilities = null, RaidEstimate = null;

const MIN_MEMBERS = 7;
const MAX_MEMBERS = 9;
const MAX_LEVEL_ABOVE_BOSS = 8;
const MAX_LEVEL_BELOW_BOSS = 5;
const MIN_EFFECTIVE_LEVEL_ADVANTAGE = 2;
const EFFECTIVE_LEVEL_GEAR_COMPENSATION = 4;
const ARMOR_GRADE_TOLERANCE = Object.freeze({ tank: 1, healer: 0.75, buffer: 0.75, default: 0.5 });
const CORE_ARMOR_SLOTS = new Set([9, 10, 11, 12, 15]);

const rawNum = v => (v === undefined ? NaN : Number(v));
const number = (value, fallback = 0) => { const parsed = Number(value); return Number.isFinite(parsed) ? parsed : fallback; };
const memberId = member => number(member?.characterId ?? member?.id);
const toF64 = values => Float64Array.from(values, rawNum);
const toNumF64 = values => Float64Array.from(values || [], v => number(v));

function readinessFor(member, cache = null) {
    if (!cache) return Gear.combatReadiness(member);
    const key = memberId(member) || member;
    if (!cache.has(key)) cache.set(key, Gear.combatReadiness(member));
    return cache.get(key);
}

function coreArmorSummary(member, cache = null) {
    const inventory = member?.inventory;
    if (!inventory || typeof inventory !== 'object') return null;
    const id = memberId(member);
    const key = cache && id ? `core_armor:${id}` : null;
    if (key && cache.has(key)) return cache.get(key);
    const Data = invoke('GameServer/DataCache');
    const Items = require('../Item/ItemTemplateIndex');
    const gearRole = Gear.roleFor(member);
    const slots = [], ranks = [];
    for (const row of (Array.isArray(inventory) ? inventory : Object.values(inventory))) {
        if (number(row?.amount) < 1) continue;
        const item = Items.findLast(Data.items, row.selfId, coreArmorSummary);
        if (!item) continue;
        const rankName = String(item.etc?.rank || 'none').toLowerCase();
        const rank = GradeRule.rankOf(rankName);
        for (const slot of Gear.equippedSlotsFor(row, item.etc?.slot)) {
            if (!CORE_ARMOR_SLOTS.has(slot)) continue;
            const slotted = slot === Number(item.etc?.slot || 0) ? item : { ...item, etc: { ...(item.etc || {}), slot } };
            if (!Gear.suitable(slotted, member, gearRole, rankName)) continue;
            slots.push(slot);
            ranks.push(rank);
        }
    }
    const summary = loadNative().clanRaidPolicyCoreArmorSummary(slots, Float64Array.from(ranks));
    if (key) cache.set(key, summary);
    return summary;
}

function availableArgs(member, profile, retained = new Set()) {
    const id = memberId(member);
    const bossLevel = number(profile?.avgLevel);
    const objective = member?.stats?.clanPartyObjective;
    const reclaimableEquipmentParty = objective?.reason === 'clan_equipment'
        && objective?.sourceKind !== 'raid' && objective?.raidBoss !== true && objective?.controlledBy !== 'player';
    const maxBossLevel = bossLevel && id && member?.phase === 'cold'
        && (!member?.partyId || retained.has(id) || reclaimableEquipmentParty)
        ? rawNum((GrandBossRules ||= require('../RaidBoss/GrandBossRules')).maxLevel(profile, bossLevel + MAX_LEVEL_ABOVE_BOSS))
        : 0;
    const hasActiveBackoff = (member?.stats?.clanHuntBackoffs || []).some((entry) => (
        String(entry?.spotId || '') === String(profile?.id || '') && SpotRisk.markActive(entry, member)
    ));
    return {
        id, phase: String(member?.phase ?? ''), hasPartyId: Boolean(member?.partyId),
        retained: retained.has(id), reclaimableEquipmentParty, level: number(member?.level),
        bossAvgLevel: bossLevel, maxBossLevel, hasActiveBackoff
    };
}

const availableMember = (member, profile, retained = new Set()) =>
    loadNative().clanRaidPolicyAvailableMember(availableArgs(member, profile, retained));

const raidRole = (member) =>
    loadNative().clanRaidPolicyRaidRole(Roles.isPartyMusicFighter(member), String(ClanPolicy.rosterRole(member) ?? ''));

const requiredGearRank = (profile = {}) => GradeRule.rankOf(Gear.gradeForLevel(number(profile?.avgLevel, 1)));

const tankArmorRequirement = (member, profile = {}) =>
    loadNative().clanRaidPolicyTankArmorRequirement(number(member?.level), number(profile?.avgLevel), requiredGearRank(profile));

const effectiveCombatLevel = (member, readiness, role = ClanPolicy.rosterRole(member)) =>
    loadNative().clanRaidPolicyEffectiveCombatLevel(
        rawNum(member?.level), rawNum(readiness?.effectiveLevel), rawNum(readiness?.armorCount),
        rawNum(readiness?.armorRank), String(role ?? ''), Roles.isPartyMusicFighter(member)
    );

function combatCapable(member, profile, readinessCache = null) {
    const role = String(ClanPolicy.rosterRole(member) ?? '');
    const isMusicFighter = Roles.isPartyMusicFighter(member);
    if (role === 'buffer' && !isMusicFighter) return true;
    const readiness = readinessFor(member, readinessCache);
    const isDamage = raidRole(member) === 'damage';
    const bossAvgLevel = number(profile?.avgLevel), reqRank = requiredGearRank(profile);
    const armorRank = number(readiness?.armorRank);
    const coreArmor = loadNative().clanRaidPolicyNeedsCoreArmor(
        role, isDamage, number(member?.level), bossAvgLevel, reqRank, armorRank
    ) ? coreArmorSummary(member, readinessCache) : null;
    return loadNative().clanRaidPolicyCombatCapable({
        role, isMusicFighter, isDamage, hasWeapon: Boolean(readiness?.hasWeapon),
        armorCount: rawNum(readiness?.armorCount), weaponRank: rawNum(readiness?.weaponRank), armorRank,
        effectiveLevel: rawNum(readiness?.effectiveLevel), memberLevel: rawNum(member?.level),
        bossAvgLevel, requiredRank: reqRank,
        coreArmorWeight: coreArmor ? rawNum(coreArmor.weight) : undefined,
        coreArmorRank: coreArmor ? rawNum(coreArmor.rank) : undefined
    });
}

function feasibility(members = [], profile = {}, readinessCache = null) {
    const entries = members.map((member) => {
        const role = String(ClanPolicy.rosterRole(member) ?? '');
        const readiness = readinessFor(member, readinessCache);
        return {
            role, isMusicFighter: Roles.isPartyMusicFighter(member),
            memberLevel: rawNum(member?.level), readinessEffectiveLevel: rawNum(readiness?.effectiveLevel),
            armorCount: rawNum(readiness?.armorCount), armorRank: rawNum(readiness?.armorRank)
        };
    });
    return loadNative().clanRaidPolicyFeasibility(entries, requiredGearRank(profile));
}

function composition(members = [], options = {}) {
    const requireCapabilities = Boolean(options.requireCapabilities);
    const cap = (member, kind) => !requireCapabilities
        || (CandidateCapabilities ||= require('./ClanCandidateCapabilities')).contextualCapability(member, kind, { beneficiaries: members });
    const entries = members.map((member) => {
        const rRole = raidRole(member), isHealingBuffer = Roles.isHealingBuffer(member);
        return {
            raidRole: rRole, isMusicFighter: Roles.isPartyMusicFighter(member), isHealingBuffer,
            capableHealer: rRole === 'healer' ? Boolean(cap(member, 'healer')) : false,
            capableMainBuffer: rRole === 'buffer' ? Boolean(cap(member, 'mainBuffer')) : false,
            capableHealingBuffer: rRole === 'buffer' && isHealingBuffer ? Boolean(cap(member, 'healingBuffer')) : false
        };
    });
    return { ...loadNative().clanRaidPolicyComposition(entries, rawNum(options.desiredMembers)), roles: ClanPolicy.roleCounts(members) };
}

function selectRaidMembers(members = [], readinessCache = null, beneficiary = null, options = {}) {
    readinessCache ||= new Map();
    const preferredIds = toNumF64(options.preferredMemberIds);
    const strength = (member) => {
        if (raidRole(member) === 'damage') {
            const key = `raid_priority:${memberId(member)}`;
            if (!readinessCache.has(key)) readinessCache.set(key, Priority.facts(member, 'damage').score);
            return rawNum(readinessCache.get(key));
        }
        const eff = rawNum(readinessFor(member, readinessCache)?.effectiveLevel);
        return Number.isFinite(eff) ? eff : rawNum(member?.level);
    };
    const ranked = members.length <= 1 ? [...members] : loadNative().clanRaidPolicyRankMembers(
        members.map(m => ({ id: memberId(m), activity: String(m?.activity ?? ''), hasTravel: Boolean(m?.stats?.travel), strength: strength(m), level: rawNum(m?.level) })),
        preferredIds
    ).map(i => members[i]);
    const requireCapabilities = Boolean(options.requireCapabilities);
    const capable = (member, kind) => !requireCapabilities
        || (CandidateCapabilities ||= require('./ClanCandidateCapabilities')).contextualCapability(member, kind, { beneficiaries: ranked });
    const selectInputs = ranked.map((member) => {
        const rRole = raidRole(member), rc = Roles.roleClassId(member), isHealingBuffer = Roles.isHealingBuffer(member);
        return {
            id: memberId(member), raidRole: rRole,
            roleClassId: rc === null || rc === undefined ? undefined : Number(rc),
            isMusicFighter: Roles.isPartyMusicFighter(member), isHealingBuffer,
            capableMainBuffer: rRole === 'buffer' ? Boolean(capable(member, 'mainBuffer')) : false,
            capableHealer: rRole === 'healer' ? Boolean(capable(member, 'healer')) : false,
            capableHealingBuffer: rRole === 'buffer' && isHealingBuffer ? Boolean(capable(member, 'healingBuffer')) : false
        };
    });
    return loadNative().clanRaidPolicySelectRankedMembers(selectInputs, preferredIds, memberId(beneficiary), requireCapabilities).map(i => ranked[i]);
}

function assessment(clan = {}, profile = {}, previousGoal = null, options = {}) {
    const desiredMembers = Math.max(MIN_MEMBERS, Math.min(MAX_MEMBERS, number(options.desiredMembers, MIN_MEMBERS)));
    const compositionOptions = { desiredMembers, requireCapabilities: options.requireCapabilities === true || desiredMembers > MIN_MEMBERS };
    const readinessCache = options.readinessCache || new Map();
    const retained = new Set((previousGoal?.assignedMemberIds || []).map(v => number(v)).filter(Boolean));
    const membersList = clan.members || [], clanId = number(clan.id);
    const available = loadNative().clanRaidPolicyFilterAvailable(
        membersList.map(m => ({ ...availableArgs(m, profile, retained), memberClanId: rawNum(m?.clanId ?? m?.stats?.clanId) })),
        clanId
    ).map(i => membersList[i]);
    const candidates = available.filter(m => raidRole(m) !== 'filler' && combatCapable(m, profile, readinessCache));
    const core = options.coreMemberIds
        ? candidates.filter(m => options.coreMemberIds.includes(memberId(m)))
        : selectRaidMembers(candidates, readinessCache, options.beneficiary, { ...compositionOptions, preferredMemberIds: options.preferredMemberIds });
    const coreComposition = composition(core, { ...compositionOptions, desiredMembers: MIN_MEMBERS });
    if (!coreComposition.ready) {
        const possibleComposition = composition(available.filter(m => raidRole(m) !== 'filler'), { ...compositionOptions, desiredMembers: MIN_MEMBERS });
        const demandComposition = composition(core, compositionOptions);
        return {
            ...demandComposition, ready: false,
            reason: possibleComposition.ready ? 'raid_gear_insufficient' : coreComposition.reason,
            eligible: core, core, candidates, available,
            deficits: { ...demandComposition.deficits, coreMembers: Math.max(0, MIN_MEMBERS - core.length), gear: possibleComposition.ready ? 1 : 0, power: 0 },
            minMembers: desiredMembers, maxMembers: MAX_MEMBERS
        };
    }
    const eligible = [...core];
    if (eligible.length < MAX_MEMBERS) {
        const extra = loadNative().clanRaidPolicySelectFillers(
            available.map(m => ({ id: memberId(m), level: rawNum(m?.level) })),
            toF64(eligible.map(memberId)), toNumF64(options.preferredMemberIds), eligible.length
        );
        for (const idx of extra) eligible.push(available[idx]);
    }
    const raidComposition = composition(eligible, compositionOptions);
    const power = feasibility(core, profile, readinessCache);
    const structuralReady = raidComposition.ready && power.ready;
    let forecast = structuralReady ? (RaidEstimate ||= require('./ClanRaidEstimate')).estimate(eligible, profile, readinessCache, { ...options, clanId: clan.id }) : null;
    let coreMemberIds = options.coreMemberIds;
    if (loadNative().clanRaidPolicyShouldExpandHelpers(
        structuralReady, eligible.length, Boolean(coreMemberIds), options.allowHelpers !== false,
        clanId, desiredMembers, forecast?.assessment?.reason ? String(forecast.assessment.reason) : undefined
    )) {
        const mainIds = eligible.map(memberId), mainSet = new Set(mainIds);
        const damageRank = (member) => {
            if (coreMemberIds || mainSet.has(memberId(member)) || Number(member?.clanId ?? member?.stats?.clanId) !== clanId) return 0;
            const key = `raid_priority:${memberId(member)}`;
            if (!readinessCache.has(key)) readinessCache.set(key, Priority.facts(member, 'damage').score);
            return rawNum(readinessCache.get(key));
        };
        const helperCandidates = loadNative().clanRaidPolicyRankHelperCandidates(
            available.map(m => ({ id: memberId(m), clanId: rawNum(m?.clanId ?? m?.stats?.clanId), raidRole: raidRole(m), damageScore: damageRank(m) })),
            toF64(mainIds), clanId, Boolean(coreMemberIds), toNumF64(options.preferredMemberIds)
        ).map(i => available[i]);
        const helpers = helperCandidates.slice(0, Expedition.MAX_MEMBERS - MAX_MEMBERS);
        if (!coreMemberIds) for (let offset = 0; offset < helpers.length; offset += MAX_MEMBERS) {
            const group = helpers.slice(offset, offset + MAX_MEMBERS);
            const capable = member => raidRole(member) === 'buffer'
                && (CandidateCapabilities ||= require('./ClanCandidateCapabilities')).contextualCapability(member, 'mainBuffer', { beneficiaries: group });
            if (group.length < 2 || group.some(capable)) continue;
            const buffer = helperCandidates.find(member => capable(member) && (helpers.indexOf(member) < 0 || helpers.indexOf(member) >= offset + group.length));
            if (buffer) {
                const previous = helpers.indexOf(buffer), slot = offset + group.length - 1;
                if (previous >= 0) helpers[previous] = helpers[slot];
                helpers[slot] = buffer;
            }
        }
        if (helpers.length) {
            const expandedForecast = (RaidEstimate ||= require('./ClanRaidEstimate')).estimate(
                [...eligible, ...helpers], profile, readinessCache,
                { ...options, clanId: clan.id, coreMemberIds: mainIds, allowHelpers: options.coreMemberIds ? false : options.allowHelpers }
            );
            const dropped = expandedForecast.droppedHelperIds?.length ? new Set(expandedForecast.droppedHelperIds) : null;
            const surviving = dropped ? helpers.filter(m => !dropped.has(memberId(m))) : helpers;
            if (surviving.length) { coreMemberIds = mainIds; eligible.push(...surviving); forecast = expandedForecast; }
            else coreMemberIds = undefined;
        }
    }
    const fin = loadNative().clanRaidPolicyFinalizeAssessment({
        eligibleIds: toF64(eligible.map(memberId)), coreLen: core.length, desiredMembers,
        coreMemberIds: coreMemberIds ? toF64(coreMemberIds) : undefined,
        raidCompositionReady: raidComposition.ready, powerReady: power.ready, powerReason: power.reason,
        forecastReady: forecast ? Boolean(forecast.assessment?.ready) : undefined,
        forecastReason: forecast?.assessment?.reason ? String(forecast.assessment.reason) : undefined,
        forecastReasons: Array.isArray(forecast?.assessment?.reasons) ? forecast.assessment.reasons.map(String) : [],
        shotPlanIds: toF64((forecast?.assessment?.shotPlans || []).map(p => p.id))
    });
    return {
        ...raidComposition, ...power, ready: fin.ready, reason: fin.reason, eligible, core,
        ...(coreMemberIds ? { coreMemberIds, unchargedHelperIds: fin.unchargedHelperIds } : {}),
        raidEstimate: forecast?.estimate || null, raidAssessment: forecast?.assessment || null,
        candidates, available,
        deficits: { ...raidComposition.deficits, coreMembers: fin.deficitCoreMembers, gear: fin.deficitGear, power: fin.deficitPower },
        minMembers: fin.minMembers, maxMembers: fin.maxMembers
    };
}

function roster(clan, profile, beneficiary, previousGoal = null) {
    const ready = assessment(clan, profile, previousGoal, { beneficiary });
    return ready.ready ? ready.eligible.map(memberId).filter(Boolean) : [];
}

module.exports = {
    MIN_MEMBERS, MAX_MEMBERS, MAX_LEVEL_ABOVE_BOSS, MAX_LEVEL_BELOW_BOSS,
    MIN_EFFECTIVE_LEVEL_ADVANTAGE, EFFECTIVE_LEVEL_GEAR_COMPENSATION, ARMOR_GRADE_TOLERANCE,
    availableMember, raidRole, requiredGearRank, tankArmorRequirement, effectiveCombatLevel,
    combatCapable, feasibility, composition, selectRaidMembers, assessment, roster
};
