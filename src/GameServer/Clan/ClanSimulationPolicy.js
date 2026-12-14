const loadNative = require('../../NativeAddon').createRequiredLoader([
    'clanSimRoleCounts', 'clanSimRosterNeeds', 'clanSimLeaderScore', 'clanSimFounderThresholds',
    'clanSimFounderEligibility', 'clanSimSocialAffinity', 'clanSimSuitability', 'clanSimMaxBotMembers', 'clanSimCanReserve'
]);
const ClassProgression = invoke('GameServer/ClassProgression');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const BotServiceIdentity = invoke('GameServer/Bot/AI/BotServiceIdentity');
const ClanRules = invoke('GameServer/Clan/ClanRules');
const Contracts = invoke('GameServer/Clan/ClanSimulationContracts');

const BASE_CLASS_IDS = new Set(Object.keys(ClassProgression.firstProfMap).map(Number));
const FIRST_PROFESSION_CLASS_IDS = new Set([
    ...Object.values(ClassProgression.firstProfMap).flat(),
    ...Object.values(ClassProgression.secondProfMap).flat(),
    ...Object.values(ClassProgression.thirdClasses).map((e) => Number(e.parentClassId)),
    ...Object.keys(ClassProgression.thirdClasses).map(Number)
]);
const ROSTER_ROLES = Object.freeze(['tank', 'healer', 'buffer', 'dps', 'mage', 'crafter', 'spoiler']);
const DEFAULT_ROLE_WEIGHTS = Object.freeze({
    tank: 1.00, healer: 1.00, buffer: 0.95, dps: 0.75, mage: 0.80, crafter: 0.70, spoiler: 0.70
});

const num = (v, fallback = 0) => { const p = Number(v); return Number.isFinite(p) ? p : fallback; };
const traitsFor = (c = {}) => c.persona?.traits || c.traits || {};
const pairsToObject = (rows) => Object.fromEntries(rows.map(({ key, count }) => [key, count]));

function partyHistoryRuns(candidate = {}) {
    return Object.values(candidate.partyHistory || candidate.stats?.partyHistory || {})
        .reduce((sum, entry) => sum + Math.max(0, num(entry?.runs)), 0);
}
function hasFirstProfession(candidate = {}) {
    const classId = num(candidate.classId ?? candidate.stats?.classId, -1);
    return classId >= 0 && !BASE_CLASS_IDS.has(classId) && FIRST_PROFESSION_CLASS_IDS.has(classId);
}
const isStaticService = (candidate = {}) => BotServiceIdentity.isStaticService(candidate);
const rosterRole = (candidate = {}) => BotRoles.isSpoiler(candidate) ? 'spoiler' : BotRoles.inferRole(candidate);
const roleCounts = (members = []) => pairsToObject(loadNative().clanSimRoleCounts(members.map(rosterRole)));
const rosterNeeds = (members = [], desired = ROSTER_ROLES) =>
    pairsToObject(loadNative().clanSimRosterNeeds(members.map(rosterRole), desired.map(String)));
const desiredMemberCount = (level) => ClanRules.memberLimit(Math.max(0, Math.floor(num(level))));
const leaderScore = (candidate = {}) => {
    const t = traitsFor(candidate);
    return loadNative().clanSimLeaderScore(Number(t.assertiveness), Number(t.sociability));
};

function founderThresholds(personas = [], share = Contracts.config.founderTopShare) {
    return Object.fromEntries(loadNative().clanSimFounderThresholds(
        personas.map((p) => String(p?.primaryDrive || '')),
        Float64Array.from(personas, (p) => Number(traitsFor(p).assertiveness)),
        Float64Array.from(personas, (p) => Number(traitsFor(p).sociability)),
        Number(share)
    ).map(({ drive, minimum }) => [drive, minimum]));
}

function founderEligibility(candidate = {}, options = {}) {
    const config = options.config || Contracts.config;
    const quorumCount = num(options.quorumCount ?? candidate.quorumCount ?? (Array.isArray(options.quorumCandidates) ? options.quorumCandidates.length : undefined), 0);
    const minimum = options.founderThresholds?.[String(candidate.persona?.primaryDrive || '')];
    const t = traitsFor(candidate), runs = partyHistoryRuns(candidate);
    const res = loadNative().clanSimFounderEligibility(
        isStaticService(candidate), num(candidate.level ?? candidate.stats?.level), num(candidate.clanId ?? candidate.stats?.clanId),
        hasFirstProfession(candidate), Number(t.assertiveness), Number(t.sociability),
        minimum === undefined || minimum === null ? undefined : Number(minimum),
        runs, quorumCount, Number(config.founderMinLevel), num(config.founderMinPartyHistory), num(config.founderQuorum, 5)
    );
    return { ...res, role: rosterRole(candidate), partyHistoryRuns: runs, quorumCount };
}

function socialAffinity(candidate = {}, memberIds = []) {
    const explicit = candidate.socialAffinity !== undefined && Number.isFinite(Number(candidate.socialAffinity))
        ? Number(candidate.socialAffinity) : undefined;
    const rels = candidate.socialRelations || candidate.relations || {};
    const values = explicit !== undefined ? [] : memberIds.map((id) => rels[id] || rels[String(id)]).filter(Boolean);
    const flat = new Float64Array(values.length * 3);
    for (let i = 0; i < values.length; i++) {
        flat[i * 3] = Number(values[i].affinity);
        flat[i * 3 + 1] = Number(values[i].trust);
        flat[i * 3 + 2] = Number(values[i].familiarity);
    }
    return loadNative().clanSimSocialAffinity(explicit, flat);
}

function clanSuitability(candidate = {}, clan = {}, options = {}) {
    if (isStaticService(candidate)) {
        return { ok: false, score: 0, role: rosterRole(candidate), reasonCodes: [Contracts.REASON_CODES.JOIN_STATIC_SERVICE_CONFLICT] };
    }
    const members = Array.isArray(clan.members) ? clan.members : [];
    const role = rosterRole(candidate);
    const needs = options.rosterNeeds || rosterNeeds(members, options.desiredRoles);
    const res = loadNative().clanSimSuitability(
        Number(clan.level), members.length, Boolean(needs[role]),
        options.roleNeed === undefined ? undefined : Boolean(options.roleNeed),
        options.targetMemberCount === undefined ? undefined : Number(options.targetMemberCount),
        options.growthNeed === undefined ? undefined : Boolean(options.growthNeed),
        partyHistoryRuns(candidate), socialAffinity(candidate, members.map((m) => num(m.id ?? m.characterId)).filter(Boolean)),
        Number(traitsFor(candidate).commitment), Number((options.roleWeights || DEFAULT_ROLE_WEIGHTS)[role] || 0.5),
        options.contextualAllowed !== false, num(options.threshold ?? Contracts.config.existingClanSuitabilityThreshold)
    );
    return { ...res, role, rosterNeeds: needs };
}

function selectExistingClan(candidate, clans = [], options = {}) {
    return clans
        .filter((clan) => Array.isArray(clan.members) && clan.members.length < ClanRules.memberLimit(num(clan.level)))
        .map((clan) => ({ clan, suitability: module.exports.clanSuitability(candidate, clan, { ...options, ...(options.contextForClan?.(candidate, clan) || {}) }) }))
        .filter((entry) => entry.suitability.ok)
        .sort((left, right) => right.suitability.score - left.suitability.score || num(left.clan.id) - num(right.clan.id))[0] || null;
}

const maxBotMembers = (population, share) => loadNative().clanSimMaxBotMembers(Number(population), Number(share));
function canReserve({ population, currentMembers, requested = 1, share }) {
    const r = loadNative().clanSimCanReserve(Number(population), Number(currentMembers), Number(requested), Number(share));
    return { ...r, reason: r.reason ?? null };
}

module.exports = {
    founderThresholds, BASE_CLASS_IDS, FIRST_PROFESSION_CLASS_IDS, ROSTER_ROLES, DEFAULT_ROLE_WEIGHTS,
    hasFirstProfession, isStaticService, rosterRole, roleCounts, rosterNeeds, desiredMemberCount,
    partyHistoryRuns, leaderScore, founderEligibility, clanSuitability, selectExistingClan, maxBotMembers, canReserve
};
