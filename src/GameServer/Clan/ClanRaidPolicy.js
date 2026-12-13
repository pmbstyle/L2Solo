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
const ARMOR_GRADE_TOLERANCE = Object.freeze({
    // A raid tank may reasonably wear the complete heavy kit from the grade
    // immediately below the boss' natural grade.  Extra levels can cover
    // only a fraction of one more grade; they must never erase armor from the
    // admission decision entirely.
    tank: 1,
    healer: 0.75,
    buffer: 0.75,
    default: 0.5
});
const DAMAGE_ROLES = new Set(['dps', 'mage', 'dagger', 'archer']);
const BUSY_ACTIVITIES = new Set(['shopping', 'merchant', 'traveling', 'crafting', 'dead', 'respawning']);
// Helmets (slot 6) are optional from C-grade onward (PersonalGearProgression.isCGradeHelmet);
// evaluate core body/gloves/boots slots so a lagging helmet cannot disqualify a complete kit.
const CORE_ARMOR_SLOTS = new Set([9, 10, 11, 12, 15]);

function number(value, fallback = 0) {
    const parsed = Number(value);
    return Number.isFinite(parsed) ? parsed : fallback;
}

function memberId(member) {
    return number(member?.characterId ?? member?.id);
}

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
    const slotsById = new Map();
    const rows = Array.isArray(inventory) ? inventory : Object.values(inventory);
    for (const row of rows) {
        if (number(row?.amount) < 1) continue;
        const item = Items.findLast(Data.items, row.selfId, coreArmorSummary);
        if (!item) continue;
        const rankName = String(item.etc?.rank || 'none').toLowerCase();
        const rank = GradeRule.rankOf(rankName);
        for (const slot of Gear.equippedSlotsFor(row, item.etc?.slot)) {
            if (!CORE_ARMOR_SLOTS.has(slot)) continue;
            const slotted = slot === Number(item.etc?.slot || 0)
                ? item
                : { ...item, etc: { ...(item.etc || {}), slot } };
            if (!Gear.suitable(slotted, member, gearRole, rankName)) continue;
            slotsById.set(slot, Math.max(slotsById.get(slot) ?? 0, rank));
        }
    }
    if (slotsById.has(15)) {
        slotsById.delete(10);
        slotsById.delete(11);
    }
    let weight = 0;
    let total = 0;
    for (const [slot, rank] of slotsById) {
        const pieceWeight = slot === 15 ? 2 : 1;
        weight += pieceWeight;
        total += rank * pieceWeight;
    }
    const summary = { weight, rank: weight ? total / weight : 0 };
    if (key) cache.set(key, summary);
    return summary;
}

function availableMember(member, profile, retained = new Set()) {
    const id = memberId(member);
    const level = number(member?.level);
    const bossLevel = number(profile?.avgLevel);
    if (!id || member?.phase !== 'cold') return false;
    if (member?.partyId && !retained.has(id)) {
        const objective = member?.stats?.clanPartyObjective;
        const reclaimableEquipmentParty = objective?.reason === 'clan_equipment'
            && objective?.sourceKind !== 'raid'
            && objective?.raidBoss !== true
            && objective?.controlledBy !== 'player';
        // Clan equipment planning already has an atomic party-reform step.
        // Let it consider its own ordinary farming roster; otherwise those
        // groups permanently hide the exact tank/healer/buffer needed to
        // discover a worthwhile raid source. Never borrow foreign, player
        // controlled, or already active raid groups here.
        if (!reclaimableEquipmentParty) return false;
    }
    if (bossLevel && (level < bossLevel - MAX_LEVEL_BELOW_BOSS
        || level > (GrandBossRules ||= require('../RaidBoss/GrandBossRules')).maxLevel(profile, bossLevel + MAX_LEVEL_ABOVE_BOSS))) return false;
    if ((member?.stats?.clanHuntBackoffs || []).some((entry) => (
        String(entry?.spotId || '') === String(profile?.id || '')
        && SpotRisk.markActive(entry, member)
    ))) return false;
    return true;
}

function raidRole(member) {
    if (Roles.isPartyMusicFighter(member)) return 'damage';
    const role = ClanPolicy.rosterRole(member);
    if (DAMAGE_ROLES.has(role)) return 'damage';
    if (role === 'spoiler' || role === 'crafter') return 'damage';
    return role;
}

function requiredGearRank(profile = {}) {
    return GradeRule.rankOf(Gear.gradeForLevel(number(profile.avgLevel, 1)));
}

function tankArmorRequirement(member, profile = {}) {
    const requiredRank = requiredGearRank(profile);
    const levelAdvantage = Math.max(0, number(member?.level) - number(profile?.avgLevel));
    const veteranArmorCredit = Math.min(0.75, Math.max(0,
        (levelAdvantage - MIN_EFFECTIVE_LEVEL_ADVANTAGE) / 8
    ));
    return Math.max(0, requiredRank - ARMOR_GRADE_TOLERANCE.tank - veteranArmorCredit);
}

function effectiveCombatLevel(member, readiness, role = ClanPolicy.rosterRole(member)) {
    if (role === 'buffer' && !Roles.isPartyMusicFighter(member)) return number(member?.level);
    const effective = number(readiness?.effectiveLevel, member?.level);
    if (role !== 'tank') return effective;
    // Rebuild the tank score from the stable survival inputs.  Subtracting a
    // weapon contribution from the opaque effectiveLevel would make this
    // depend on how old snapshots happened to calculate that aggregate.
    const armorKit = Math.min(0.45, number(readiness?.armorCount) * 0.1);
    return Math.max(1,
        number(member?.level, effective)
        + number(readiness?.armorRank) * 0.65
        + armorKit
        + 0.45
    );
}

function combatCapable(member, profile, readinessCache = null) {
    const role = ClanPolicy.rosterRole(member);
    // A caster buffer earns its raid slot through buffs and emergency heals.
    // Its armor is not an admission gate: if the boss turns on it, the pull is
    // already in serious trouble regardless of one extra equipment grade.
    if (role === 'buffer' && !Roles.isPartyMusicFighter(member)) return true;
    const readiness = readinessFor(member, readinessCache);
    // A DD contributes its real weapon damage. Its item's grade never vetoes
    // the slot; the shared forecast judges net DPS, defenses and shot supply.
    if (raidRole(member) === 'damage') return readiness.hasWeapon && readiness.armorCount >= 2;
    const requiredRank = requiredGearRank(profile);
    const support = ['healer', 'buffer'].includes(role);
    const armorTolerance = ARMOR_GRADE_TOLERANCE[role] ?? ARMOR_GRADE_TOLERANCE.default;
    const armorRequired = role === 'tank'
        ? tankArmorRequirement(member, profile)
        : Math.max(0, requiredRank - armorTolerance);
    let armorRank = number(readiness.armorRank);
    if (armorRank < armorRequired) {
        const coreArmor = coreArmorSummary(member, readinessCache);
        if (coreArmor && coreArmor.weight >= (role === 'tank' ? 3 : 2)) {
            armorRank = Math.max(armorRank, coreArmor.rank);
        }
    }
    const armorReady = armorRank >= armorRequired;
    const gradeReady = armorReady && (role === 'tank'
        || number(readiness.weaponRank) >= Math.max(0, requiredRank - (support ? 1 : 0)));
    // The first observed bot raid kill was made by a veteran party whose raw
    // item grades were below the boss grade, but whose effective levels were
    // safely above it. Preserve that proven route while the +8 curse ceiling
    // in `availableMember` still prevents trivial over-level farming.
    const veteranCompensation = number(readiness.effectiveLevel, member?.level)
        >= number(profile?.avgLevel) + EFFECTIVE_LEVEL_GEAR_COMPENSATION;
    return readiness.hasWeapon
        && readiness.armorCount >= (role === 'tank' ? 3 : 2)
        && (role === 'tank' ? gradeReady : (gradeReady || veteranCompensation));
}

function feasibility(members = [], profile = {}, readinessCache = null) {
    const readiness = members.map((member) => ({
        member,
        role: ClanPolicy.rosterRole(member),
        readiness: readinessFor(member, readinessCache)
    }));
    const averageEffectiveLevel = readiness.length
        ? readiness.reduce((sum, entry) => sum + effectiveCombatLevel(
            entry.member,
            entry.readiness,
            entry.role
        ), 0) / readiness.length
        : 0;
    const tankEffectiveLevel = Math.max(0, ...readiness
        .filter((entry) => entry.role === 'tank')
        .map((entry) => effectiveCombatLevel(entry.member, entry.readiness, entry.role)));
    // Effective levels remain useful diagnostics. Native damage and survival
    // below own readiness, rather than an average distorted by DD item grade.
    const ready = members.length >= MIN_MEMBERS;
    return {
        ready,
        averageEffectiveLevel,
        tankEffectiveLevel,
        requiredGearRank: requiredGearRank(profile),
        reason: ready ? 'raid_power_ready' : 'raid_gear_insufficient'
    };
}

function composition(members = [], options = {}) {
    const desiredMembers = Math.max(MIN_MEMBERS, Math.min(MAX_MEMBERS, number(options.desiredMembers, MIN_MEMBERS)));
    const capability = (member, kind) => !options.requireCapabilities
        || (CandidateCapabilities ||= require('./ClanCandidateCapabilities')).contextualCapability(member, kind, { beneficiaries: members });
    const roles = ClanPolicy.roleCounts(members);
    const classified = members.map(raidRole);
    const tanks = classified.filter((role) => role === 'tank').length;
    const healers = members.filter(member => raidRole(member) === 'healer' && capability(member, 'healer')).length;
    const buffers = members.filter((member) => raidRole(member) === 'buffer' && capability(member, 'mainBuffer')).length;
    const healingBuffers = members.filter((member) => (
        raidRole(member) === 'buffer' && Roles.isHealingBuffer(member) && capability(member, 'healingBuffer')
    )).length;
    const musicFighters = members.filter(Roles.isPartyMusicFighter).length;
    const damageRoles = classified.filter((role) => role === 'damage').length;
    const healingReady = healers >= 1 || healingBuffers >= 2;
    const requirements = { members: desiredMembers, coreMembers: MIN_MEMBERS, tanks: 1, mainBuffers: 1,
        damage: 2, healing: { healers: 1, healingBuffers: 2 } };
    const deficits = { members: Math.max(0, desiredMembers - members.length), tanks: Math.max(0, 1 - tanks),
        mainBuffers: Math.max(0, 1 - buffers), damage: Math.max(0, 2 - damageRoles),
        healing: healingReady ? { healers: 0, healingBuffers: 0 }
            : { healers: Math.max(0, 1 - healers), healingBuffers: Math.max(0, 2 - healingBuffers) } };
    const ready = members.length >= desiredMembers
        && tanks >= 1
        && buffers >= 1
        && healingReady
        && damageRoles >= 2;
    return {
        ready,
        roles,
        tanks,
        healers,
        buffers,
        healingBuffers,
        musicFighters,
        damageRoles,
        requirements,
        deficits,
        reason: members.length < desiredMembers ? 'raid_roster_small'
            : !tanks ? 'raid_tank_missing'
                : !buffers ? 'raid_buffer_missing'
                    : !healingReady ? 'raid_healing_missing'
                        : damageRoles < 2 ? 'raid_damage_missing' : 'raid_ready'
    };
}

function selectRaidMembers(members = [], readinessCache = null, beneficiary = null, options = {}) {
    readinessCache ||= new Map();
    const preferred = new Set((options.preferredMemberIds || []).map(number));
    const preference = (left, right) => Number(preferred.has(memberId(right))) - Number(preferred.has(memberId(left)));
    const damageScore = member => {
        const key = `raid_priority:${memberId(member)}`;
        if (!readinessCache?.has(key)) {
            const score = Priority.facts(member, 'damage').score;
            readinessCache?.set(key, score);
            return score;
        }
        return readinessCache.get(key);
    };
    const strength = member => raidRole(member) === 'damage' ? damageScore(member)
        : number(readinessFor(member, readinessCache).effectiveLevel, member.level);
    const ranked = [...members].sort((left, right) => (
        preference(left, right)
        || Number(BUSY_ACTIVITIES.has(left.activity) || !!left.stats?.travel)
            - Number(BUSY_ACTIVITIES.has(right.activity) || !!right.stats?.travel)
        || strength(right) - strength(left)
        || number(right.level) - number(left.level)
        || memberId(left) - memberId(right)
    ));
    const selected = [];
    const selectedIds = new Set();
    const add = (member) => {
        const id = memberId(member);
        if (!member || !id || selectedIds.has(id) || selected.length >= MAX_MEMBERS) return false;
        selected.push(member);
        selectedIds.add(id);
        return true;
    };
    add(ranked.find((member) => raidRole(member) === 'tank'));
    // Warcryer buffs the party; Overlord covers its clan. Both reduce the
    // long single-target preparation, but neither is a mandatory raid slot.
    const bufferPriority = member => Roles.roleClassId(member) === 52 ? 0
        : Roles.roleClassId(member) === 51 ? 1 : 2;
    const capable = (member, kind) => !options.requireCapabilities
        || (CandidateCapabilities ||= require('./ClanCandidateCapabilities')).contextualCapability(member, kind, { beneficiaries: ranked });
    const supportPriority = (left, right) => preference(left, right) || bufferPriority(left) - bufferPriority(right);
    const buffers = ranked.filter(member => raidRole(member) === 'buffer' && capable(member, 'mainBuffer'))
        .sort(supportPriority);
    const healer = ranked.find((member) => raidRole(member) === 'healer' && capable(member, 'healer'));
    if (healer) add(healer);
    else {
        const healingBuffers = options.requireCapabilities
            ? ranked.filter(member => raidRole(member) === 'buffer' && Roles.isHealingBuffer(member) && capable(member, 'healingBuffer'))
                .sort(supportPriority)
            : buffers.filter(Roles.isHealingBuffer);
        healingBuffers.slice(0, 2).forEach(add);
    }
    add(buffers[0]);
    // Songs and dances are useful, but occupy ordinary damage slots rather
    // than the mandatory buffer/healer structure.
    const music = ranked.filter(member => Roles.isPartyMusicFighter(member));
    const preferredMusic = preferred.size ? music.filter(member => preferred.has(memberId(member))) : music;
    add(preferredMusic[0]);
    add(preferredMusic.find(member => Roles.roleClassId(member) !== Roles.roleClassId(preferredMusic[0])));
    ranked.filter((member) => raidRole(member) === 'damage')
        .slice(0, 2)
        .forEach(add);
    const beneficiaryId = memberId(beneficiary);
    if (beneficiaryId && ranked.length > MAX_MEMBERS) {
        add(ranked.find((member) => memberId(member) === beneficiaryId));
    }
    if (preferred.size) {
        ranked.filter(member => preferred.has(memberId(member))).forEach(add);
        add(music[0]);
        add(music.find(member => Roles.roleClassId(member) !== Roles.roleClassId(music[0])));
    }
    // Once support is covered, spare slots contribute damage before adding
    // another caster buffer. An extra support can still fill an empty slot.
    ranked.filter(member => raidRole(member) === 'damage').forEach(add);
    ranked.forEach(add);
    return selected;
}

function assessment(clan = {}, profile = {}, previousGoal = null, options = {}) {
    const desiredMembers = Math.max(MIN_MEMBERS, Math.min(MAX_MEMBERS, number(options.desiredMembers, MIN_MEMBERS)));
    const compositionOptions = { desiredMembers, requireCapabilities: options.requireCapabilities === true || desiredMembers > MIN_MEMBERS };
    const readinessCache = options.readinessCache || new Map();
    const retained = new Set((previousGoal?.assignedMemberIds || []).map(number).filter(Boolean));
    const available = (clan.members || []).filter((member) => (
        availableMember(member, profile, retained) && (!clan.id || !(Number(member.clanId ?? member.stats?.clanId) > 0)
            || Number(member.clanId ?? member.stats?.clanId) === Number(clan.id))
    ));
    const candidates = available.filter((member) => (
        raidRole(member) !== 'filler' && combatCapable(member, profile, readinessCache)
    ));
    const core = options.coreMemberIds
        ? candidates.filter(member => options.coreMemberIds.includes(memberId(member)))
        : selectRaidMembers(candidates, readinessCache, options.beneficiary, { ...compositionOptions,
            preferredMemberIds: options.preferredMemberIds });
    const coreComposition = composition(core, { ...compositionOptions, desiredMembers: MIN_MEMBERS });
    if (!coreComposition.ready) {
        const possibleComposition = composition(available.filter((member) => raidRole(member) !== 'filler'), { ...compositionOptions, desiredMembers: MIN_MEMBERS });
        const reason = possibleComposition.ready ? 'raid_gear_insufficient' : coreComposition.reason;
        const demandComposition = composition(core, compositionOptions);
        return { ...demandComposition, ready: false, reason, eligible: core, core, candidates, available,
            deficits: { ...demandComposition.deficits, coreMembers: Math.max(0, MIN_MEMBERS - core.length),
                gear: possibleComposition.ready ? 1 : 0, power: 0 },
            minMembers: desiredMembers, maxMembers: MAX_MEMBERS };
    }
    const eligible = [...core];
    const selectedIds = new Set(eligible.map(memberId));
    // Once a viable seven- or eight-member core exists, empty slots are more
    // valuable than perfect equipment. Dwarves and other undergeared members
    // may fill them, but can never manufacture the core by themselves.
    if (eligible.length < MAX_MEMBERS) {
        const preferred = new Set((options.preferredMemberIds || []).map(number));
        [...available]
            .filter((member) => !selectedIds.has(memberId(member)))
            .sort((left, right) => Number(preferred.has(memberId(right))) - Number(preferred.has(memberId(left)))
                || number(right.level) - number(left.level) || memberId(left) - memberId(right))
            .forEach((member) => {
                if (eligible.length >= MAX_MEMBERS) return;
                eligible.push(member);
                selectedIds.add(memberId(member));
            });
    }
    const raidComposition = composition(eligible, compositionOptions);
    const power = feasibility(core, profile, readinessCache);
    const structuralReady = raidComposition.ready && power.ready;
    // Preparation is cached per immutable roster for this planning job. The
    // same native forecast as random raids checks duration and supply.
    let forecast = structuralReady ? (RaidEstimate ||= require('./ClanRaidEstimate')).estimate(eligible, profile, readinessCache,
        { ...options, clanId: clan.id }) : null;
    let coreMemberIds = options.coreMemberIds;
    if (structuralReady && eligible.length === 9 && (coreMemberIds || options.allowHelpers !== false && clan.id > 0
        && desiredMembers === 9 && ['raid_damage_below_regeneration', 'raid_fight_too_long', 'raid_healing_mana'].includes(forecast.assessment.reason))) {
        const mainIds = eligible.map(memberId);
        const rank = member => {
            const key = `raid_priority:${memberId(member)}`;
            if (!readinessCache.has(key)) readinessCache.set(key, Priority.facts(member, 'damage').score);
            return readinessCache.get(key);
        };
        const preferredOrder = new Map((options.preferredMemberIds || []).map((id, index) => [id, index]));
        const helperCandidates = available.filter(member => !mainIds.includes(memberId(member))
            && Number(member.clanId ?? member.stats?.clanId) === Number(clan.id)
            && (!coreMemberIds || preferredOrder.has(memberId(member))));
        // A committed roster retains its authored group boundaries even if
        // equipment or damage priorities change before admission.
        const helpers = helperCandidates.sort((a, b) => coreMemberIds
            ? preferredOrder.get(memberId(a)) - preferredOrder.get(memberId(b))
            : Number(raidRole(b) === 'damage') - Number(raidRole(a) === 'damage')
                || rank(b) - rank(a) || memberId(a) - memberId(b))
            .slice(0, Expedition.MAX_MEMBERS - MAX_MEMBERS);
        // Helpers have no role/gear quota. Where a spare learned buffer is
        // available, let each helper party trade one damage slot for its buffs.
        if (!coreMemberIds) for (let offset = 0; offset < helpers.length; offset += MAX_MEMBERS) {
            const group = helpers.slice(offset, offset + MAX_MEMBERS);
            const capable = member => raidRole(member) === 'buffer'
                && (CandidateCapabilities ||= require('./ClanCandidateCapabilities')).contextualCapability(member, 'mainBuffer', { beneficiaries: group });
            if (group.length < 2 || group.some(capable)) continue;
            const buffer = helperCandidates.find(member => capable(member)
                && (helpers.indexOf(member) < 0 || helpers.indexOf(member) >= offset + group.length));
            if (buffer) {
                const previous = helpers.indexOf(buffer), slot = offset + group.length - 1;
                if (previous >= 0) helpers[previous] = helpers[slot];
                helpers[slot] = buffer;
            }
        }
        if (helpers.length) {
            const expandedEligible = [...eligible, ...helpers];
            const expandedForecast = (RaidEstimate ||= require('./ClanRaidEstimate')).estimate(expandedEligible, profile, readinessCache,
                { ...options, clanId: clan.id, coreMemberIds: mainIds,
                    allowHelpers: options.coreMemberIds ? false : options.allowHelpers });
            const dropped = expandedForecast.droppedHelperIds?.length ? new Set(expandedForecast.droppedHelperIds) : null;
            const survivingHelpers = dropped
                ? helpers.filter(member => !dropped.has(memberId(member)))
                : helpers;
            if (survivingHelpers.length) {
                coreMemberIds = mainIds;
                eligible.push(...survivingHelpers);
                forecast = expandedForecast;
            } else {
                coreMemberIds = undefined;
            }
        }
    }
    const ready = structuralReady && forecast.assessment.ready;
    const raidEstimate = forecast?.estimate || null;
    return {
        ...raidComposition,
        ...power,
        ready,
        reason: !raidComposition.ready ? 'raid_gear_insufficient' : forecast?.assessment.reason || power.reason,
        eligible,
        core,
        ...(coreMemberIds ? { coreMemberIds, unchargedHelperIds: eligible.filter(member => !coreMemberIds.includes(memberId(member))
            && !forecast?.assessment.shotPlans?.some(plan => plan.id === memberId(member))).map(memberId) } : {}),
        raidEstimate,
        raidAssessment: forecast?.assessment || null,
        candidates,
        available,
        deficits: { ...raidComposition.deficits, coreMembers: Math.max(0, MIN_MEMBERS - core.length),
            gear: 0, power: !power.ready || forecast?.assessment.reasons?.some(reason =>
                ['raid_damage_below_regeneration', 'raid_fight_too_long'].includes(reason)) ? 1 : 0 },
        minMembers: desiredMembers,
        maxMembers: coreMemberIds ? Expedition.MAX_MEMBERS : MAX_MEMBERS
    };
}

function roster(clan, profile, beneficiary, previousGoal = null) {
    const ready = assessment(clan, profile, previousGoal, { beneficiary });
    if (!ready.ready) return [];
    return ready.eligible.map(memberId).filter(Boolean);
}

module.exports = {
    MIN_MEMBERS,
    MAX_MEMBERS,
    MAX_LEVEL_ABOVE_BOSS,
    MAX_LEVEL_BELOW_BOSS,
    MIN_EFFECTIVE_LEVEL_ADVANTAGE,
    EFFECTIVE_LEVEL_GEAR_COMPENSATION,
    ARMOR_GRADE_TOLERANCE,
    availableMember,
    raidRole,
    requiredGearRank,
    tankArmorRequirement,
    effectiveCombatLevel,
    combatCapable,
    feasibility,
    composition,
    selectRaidMembers,
    assessment,
    roster
};
