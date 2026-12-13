const { DiagnosticMetricMap } = require('../Bot/Population/DiagnosticMetricMap');
const DiagnosticConfig = require('../Bot/Population/PopulationConfig');
const RealClock = require('../../RealClock');
const Database = invoke('Database');
const ClanRules = invoke('GameServer/Clan/ClanRules');
const ClanService = invoke('GameServer/Clan/ClanService');
const Config = invoke('GameServer/Clan/ClanSimulationConfig');
const Contracts = invoke('GameServer/Clan/ClanSimulationContracts');
const Policy = invoke('GameServer/Clan/ClanSimulationPolicy');
const BotPersona = invoke('GameServer/Bot/AI/BotPersona');
const SavedStats = require('../Bot/SavedStats');
const SavedSkills = require('../Bot/SavedSkills');
const ClanCrestService = invoke('GameServer/Clan/ClanCrestService');
const StageMetrics = invoke('GameServer/Clan/ClanStageMetrics');

const metrics = {
    founderCandidates: 0,
    founderEvaluations: 0,
    founderCreated: 0,
    founderBlocked: 0,
    existingClanJoins: 0,
    joinBlocked: 0,
    budgetStops: 0,
    budgetOverruns: 0,
    runs: 0,
    durationMs: 0,
    durationSamples: 0,
    durationMaxMs: 0,
    stages: new DiagnosticMetricMap(),
    reasonCounts: new DiagnosticMetricMap()
};

let founderScanOffset = 0;

function number(value, fallback = 0) {
    const parsed = Number(value);
    return Number.isFinite(parsed) ? parsed : fallback;
}

function parseJson(value, fallback = {}) {
    if (!value) return fallback;
    if (typeof value === 'object') return value;
    try {
        const parsed = JSON.parse(value);
        return parsed && typeof parsed === 'object' ? parsed : fallback;
    } catch (_) {
        return fallback;
    }
}

function recordReason(code) {
    if (!code) return;
    DiagnosticConfig.developerDiagnostics && metrics.reasonCounts.set(code, (metrics.reasonCounts.get(code) || 0) + 1);
}

function recordReasons(codes = []) {
    codes.forEach(recordReason);
}

// The bot's remembered relations to other characters (Social/InteractionMemory,
// decayed to now), as Policy.socialAffinity reads them; empty while not loaded.
function socialRelations(characterId, now = Date.now()) {
    const view = invoke('GameServer/Social/InteractionMemoryRuntime').views.get(characterId);
    if (!view?.ready) return {};
    return Object.fromEntries(Array.from(view.characterIds, (id) => [id, view.relation('character', id, now)]));
}

function normalizeCandidate(row = {}) {
    const stats = SavedStats.body(row.statsJson);
    const storedPersona = row.traitsJson
        ? {
            characterId: Number(row.characterId),
            primaryDrive: String(row.primaryDrive || ''),
            traits: parseJson(row.traitsJson, {})
        }
        : BotPersona.of(row.characterId);
    return {
        characterId: number(row.characterId),
        id: number(row.characterId),
        name: String(row.name || ''),
        username: String(row.username || ''),
        accountName: String(row.accountName || ''),
        level: number(row.level),
        classId: number(row.classId, -1),
        clanId: number(row.clanId),
        activity: String(row.activity || ''),
        phase: String(row.phase || ''),
        stats,
        partyHistory: stats.partyHistory || {},
        persona: storedPersona,
        socialRelations: socialRelations(number(row.characterId))
    };
}

function candidateFilterSql() {
    return `c.clanId = 0
        AND (
            c.username LIKE 'bot_pop_%'
            OR c.username LIKE 'bot_scale_%'
            OR life.accountName LIKE 'bot_pop_%'
            OR life.accountName LIKE 'bot_scale_%'
            OR json_extract(CASE WHEN json_valid(COALESCE(life.statsJson, '{}')) THEN life.statsJson ELSE '{}' END, '$.generatedCold') = 1
        )
        AND c.username NOT LIKE 'bot_craft_%'
        AND COALESCE(life.accountName, '') NOT LIKE 'bot_craft_%'
        AND COALESCE(json_extract(CASE WHEN json_valid(COALESCE(life.statsJson, '{}')) THEN life.statsJson ELSE '{}' END, '$.craftStationId'), '') = ''
        AND COALESCE(json_extract(CASE WHEN json_valid(COALESCE(life.statsJson, '{}')) THEN life.statsJson ELSE '{}' END, '$.craftShop'), '') = ''`;
}

async function candidateProjection(limit = 512, offset = 0) {
    const startedAt = DiagnosticConfig.developerDiagnostics ? Date.now() : 0;
    const safeLimit = Math.max(1, Math.min(2000, Math.floor(number(limit, 512))));
    const safeOffset = Math.max(0, Math.floor(number(offset)));
    try {
        const rows = await Database.execute([`
            SELECT c.id AS characterId, c.name, c.username, c.classId, c.level, c.clanId,
                   life.accountName, life.activity, life.phase, life.statsJson,
                   persona.traitsJson, persona.primaryDrive
            FROM characters c
            LEFT JOIN bot_life_state life ON life.characterId = c.id
            LEFT JOIN bot_personas persona ON persona.characterId = c.id
            WHERE ${candidateFilterSql()}
            ORDER BY c.level DESC, c.id ASC
            LIMIT ${safeLimit} OFFSET ${safeOffset}
        `, []], 'clan-simulation:founder-projection');
        return rows.map(normalizeCandidate).filter((candidate) => !Policy.isStaticService(candidate));
    } finally {
        DiagnosticConfig.developerDiagnostics && StageMetrics.record(metrics.stages, 'candidate_projection', Date.now() - startedAt);
    }
}

async function autonomousClanProjection() {
    const startedAt = DiagnosticConfig.developerDiagnostics ? Date.now() : 0;
    try {
        const rows = await Database.execute([`
            SELECT simulated.clanId, simulated.stateJson,
                   clans.name, clans.level, clans.leaderId,
                   members.id AS characterId, members.name AS memberName,
                   members.classId, members.level AS memberLevel, members.clanId AS memberClanId,
                   CASE WHEN json_valid(life.statsJson) THEN json_extract(life.statsJson, '$.coldCombat') END AS memberCombat
            FROM clan_simulation_clans simulated
            JOIN clans ON clans.id = simulated.clanId
            LEFT JOIN characters members ON members.clanId = simulated.clanId
            LEFT JOIN bot_life_state life ON life.characterId = members.id AND ? = 1
                AND json_extract(simulated.stateJson, '$.strategy.objective') = 'recruit'
                AND json_extract(simulated.stateJson, '$.strategy.status') = 'active'
            WHERE simulated.mode = 'autonomous'
            ORDER BY simulated.clanId ASC, members.id ASC
        `, [Config.strategicManagementEnabled !== false ? 1 : 0]], 'clan-simulation:clan-projection');
        const byId = new Map();
        rows.forEach((row) => {
            const clanId = number(row.clanId);
            if (!byId.has(clanId)) {
                byId.set(clanId, {
                    id: clanId,
                    name: String(row.name || ''),
                    level: number(row.level),
                    leaderId: number(row.leaderId),
                    state: parseJson(row.stateJson, {}),
                    members: []
                });
            }
            if (row.characterId) {
                byId.get(clanId).members.push({
                    characterId: number(row.characterId),
                    id: number(row.characterId),
                    name: String(row.memberName || ''),
                    classId: number(row.classId, -1),
                    level: number(row.memberLevel),
                    clanId: number(row.memberClanId),
                    // Strategic recruitment needs learned abilities, not the
                    // hypothetical class tree. Other clan projections stay lean.
                    ...(row.memberCombat ? { stats: { coldCombat: SavedSkills.unpackKit(parseJson(row.memberCombat)) } } : {})
                });
            }
        });
        return [...byId.values()];
    } finally {
        DiagnosticConfig.developerDiagnostics && StageMetrics.record(metrics.stages, 'clan_projection', Date.now() - startedAt);
    }
}

// Founder thresholds per primary drive (Policy.founderThresholds) over all stored
// personas, rebuilt only when the number of personas changes (new bots).
let founderThresholdTable = { count: -1, table: {} };
async function founderThresholds() {
    const [{ count }] = await Database.execute(['SELECT COUNT(*) AS count FROM bot_personas', []], 'clan-simulation:persona-count');
    if (Number(count) === founderThresholdTable.count) return founderThresholdTable.table;
    const rows = await Database.execute(['SELECT primaryDrive, traitsJson FROM bot_personas', []], 'clan-simulation:founder-thresholds');
    founderThresholdTable = {
        count: Number(count),
        table: Policy.founderThresholds(rows.map((row) => ({ primaryDrive: row.primaryDrive, traits: parseJson(row.traitsJson, {}) })),
            Config.founderTopShare)
    };
    return founderThresholdTable.table;
}

function quorumCountFor(founder, pool, target = Config.founderQuorum) {
    const founderId = number(founder?.characterId);
    const required = Math.max(1, Math.floor(number(target, Config.founderQuorum)));
    if (required <= 1) return 1;
    const seen = new Set();
    for (const entry of pool || []) {
        const id = number(entry?.characterId);
        if (!(id > 0) || id === founderId || seen.has(id)) continue;
        seen.add(id);
        if (1 + seen.size >= required) break;
    }
    return 1 + seen.size;
}

function recruitmentScore(founder, candidate, members) {
    const suitability = Policy.clanSuitability(candidate, { level: 0, members }, { threshold: 0 });
    const rolePriority = suitability.roleNeed ? 1 : 0;
    return rolePriority * 2 + suitability.score + number(candidate.level) / 10000;
}

function selectRecruitment(founder, candidates, required) {
    const selected = [];
    const members = [founder];
    const selectedIds = new Set([number(founder?.characterId)]);
    const pool = Array.isArray(candidates) ? candidates : [];
    while (selected.length < required) {
        let best = null;
        let bestScore = -Infinity;
        let bestId = Infinity;
        for (const candidate of pool) {
            const id = number(candidate?.characterId);
            if (!(id > 0) || selectedIds.has(id)) continue;
            const score = recruitmentScore(founder, candidate, members);
            if (!best || score > bestScore || (score === bestScore && id < bestId)) {
                best = candidate;
                bestScore = score;
                bestId = id;
            }
        }
        if (!best) break;
        selected.push(best);
        selectedIds.add(bestId);
        members.push(best);
    }
    return selected;
}

async function joinExisting(candidate, clan, suitability, demand = null) {
    const result = await Database.joinAutonomousClan({
        clanId: clan.id,
        characterId: candidate.characterId,
        memberLimit: ClanRules.memberLimit(clan.level),
        maxBotMemberShare: Config.maxBotMemberShare,
        expectedDemandGeneration: demand?.generation || null,
        candidateFingerprint: demand ? require('./ClanRosterDemand').memberFingerprint(candidate) : null
    });
    if (!result.ok) {
        DiagnosticConfig.developerDiagnostics && (metrics.joinBlocked += 1);
        recordReason(result.code);
        return result;
    }
    DiagnosticConfig.developerDiagnostics && (metrics.existingClanJoins += 1);
    ClanService.reload().then(() => {
        invoke('GameServer/Bot/AI/BotClanChat').onJoined(candidate, clan.id);
    }).catch((error) => utils.infoWarn('Clan', 'failed to reload after autonomous join: %s', error.message));
    return { ...result, suitability };
}

async function recruitForDemand(clan, demand) {
    const Life = invoke('GameServer/Bot/Population/BotLifeState');
    const candidates = await Life.statesByIds(demand.newMemberIds, { unassigned: true });
    const rows = candidates.length ? await Database.execute([`SELECT characterId,traitsJson,primaryDrive,archetype FROM bot_personas
        WHERE characterId IN (${candidates.map(() => '?').join(',')})`, candidates.map(member => member.characterId)]) : [];
    const personas = new Map(rows.map(row => [Number(row.characterId), { traits: parseJson(row.traitsJson), primaryDrive: row.primaryDrive, archetype: row.archetype }]));
    const refused = [];
    for (const candidate of candidates) {
        candidate.persona = personas.get(candidate.characterId) || BotPersona.of(candidate.characterId);
        candidate.partyHistory = candidate.stats?.partyHistory || {};
        candidate.socialRelations = socialRelations(candidate.characterId);
        const context = require('./ClanRosterDemand').intakeContext(candidate, clan);
        const suitability = Policy.clanSuitability(candidate, clan, { threshold: Config.existingClanSuitabilityThreshold, ...context });
        if (!suitability.ok) { refused.push(candidate.characterId); continue; }
        const result = await joinExisting(candidate, clan, suitability, demand);
        if (result.ok) return { accepted: candidate.characterId, refused, result };
        refused.push(candidate.characterId);
    }
    return { accepted: null, refused };
}

async function resolveCandidate(candidate, options = {}) {
    const startedAt = DiagnosticConfig.developerDiagnostics ? Date.now() : 0;
    try {
        const clans = options.clans || await autonomousClanProjection();
        const existing = Policy.selectExistingClan(candidate, clans, {
            threshold: Config.existingClanSuitabilityThreshold,
            contextForClan: require('./ClanRosterDemand').intakeContext
        });
        if (existing) {
            recordReason(Contracts.REASON_CODES.FOUNDER_EXISTING_CLAN);
            const demand = require('./ClanRosterDemand').activeDemand(existing.clan);
            if (demand?.newMemberIds.includes(candidate.characterId)) {
                const [current] = await invoke('GameServer/Bot/Population/BotLifeState').statesByIds([candidate.characterId],
                    { unassigned: true });
                if (!current) return { ok: false, code: 'recruitment_candidate_changed' };
                return joinExisting({ ...candidate, ...current }, existing.clan, existing.suitability, demand);
            }
            return joinExisting(candidate, existing.clan, existing.suitability);
        }

        const pool = options.pool || await candidateProjection();
        const eligibility = Policy.founderEligibility(candidate, {
            quorumCount: quorumCountFor(candidate, pool, Config.founderQuorum),
            founderThresholds: options.founderThresholds || await founderThresholds()
        });
        DiagnosticConfig.developerDiagnostics && (metrics.founderEvaluations += 1);
        recordReasons(eligibility.reasons);
        if (!eligibility.ok) {
            DiagnosticConfig.developerDiagnostics && (metrics.founderBlocked += 1);
            return { ok: false, code: eligibility.reasons[0] || Contracts.REASON_CODES.FOUNDER_NO_QUORUM, eligibility, recruits: [] };
        }

        const recruits = selectRecruitment(candidate, pool, Config.founderQuorum - 1);

        const result = await Database.createAutonomousClan({
            name: options.name,
            leaderId: candidate.characterId,
            memberIds: [candidate.characterId, ...recruits.map((entry) => entry.characterId)],
            founderQuorum: Config.founderQuorum,
            maxBotClans: Config.maxBotClans,
            maxBotMemberShare: Config.maxBotMemberShare,
            stateJson: {
                leaderId: candidate.characterId,
                memberIds: [candidate.characterId, ...recruits.map((entry) => entry.characterId)],
                level: 0,
                goal: null
            }
        });
        if (!result.ok) {
            DiagnosticConfig.developerDiagnostics && (metrics.founderBlocked += 1);
            recordReason(result.code);
            return { ...result, eligibility, recruits };
        }
        DiagnosticConfig.developerDiagnostics && (metrics.founderCreated += 1);
        try {
            const crest = await ClanCrestService.ensureAutonomousCrest(result.clanId);
            if (!crest.ok) utils.infoWarn('ClanCrest', 'could not assign crest to clan %d: %s', result.clanId, crest.code);
        } catch (error) {
            utils.infoWarn('ClanCrest', 'crest assignment failed for clan %d: %s', result.clanId, error.message);
        }
        await ClanService.reload();
        return { ...result, eligibility, recruits };
    } finally {
        DiagnosticConfig.developerDiagnostics && StageMetrics.record(metrics.stages, 'resolve_candidate', Date.now() - startedAt);
    }
}

const ClanSimulationService = {
    recruitForDemand,
    config: Config,
    policy: Policy,

    candidateProjection,
    autonomousClanProjection,
    founderCandidates(limit = 512) {
        return Promise.all([candidateProjection(limit), founderThresholds()]).then(([candidates, thresholds]) => {
            const clansPromise = autonomousClanProjection();
            return clansPromise.then((clans) => candidates.map((candidate) => {
                const existing = Policy.selectExistingClan(candidate, clans, {
                    threshold: Config.existingClanSuitabilityThreshold
                });
                const eligibility = Policy.founderEligibility(candidate, {
                    quorumCount: quorumCountFor(candidate, candidates, Config.founderQuorum),
                    founderThresholds: thresholds
                });
                const recruits = eligibility.ok ? selectRecruitment(candidate, candidates, Config.founderQuorum - 1) : [];
                return { candidate, existingClan: existing, recruits, eligibility };
            }));
        }).then((evaluations) => {
            DiagnosticConfig.developerDiagnostics && (metrics.founderCandidates = evaluations.filter((entry) => entry.eligibility.ok).length);
            return evaluations;
        });
    },

    resolveCandidate,

    async resolveBatch(limit = Config.resolveBatchSize, options = {}) {
        if (!Config.enabled) return { attempted: 0, created: 0, joined: 0, blocked: 0, budgetStopped: false };
        const startedAt = RealClock.now();
        const budgetMs = Math.max(1, number(options.budgetMs, Config.founderResolveBudgetMs));
        // The budget bounds the pass's own work (the candidate loop below). The reads before it wait in the
        // database queue behind other statements; that wait keeps nothing else from running, so it is not
        // counted: on a busy world it alone exceeded the budget and no candidate was ever evaluated.
        let deadlineAt = startedAt + budgetMs;
        const safeLimit = Math.max(1, Math.min(2000, Math.floor(number(limit, Config.resolveBatchSize))));
        let scanOffset = founderScanOffset;
        const summary = { attempted: 0, created: 0, joined: 0, blocked: 0, budgetStopped: false };
        DiagnosticConfig.developerDiagnostics && (metrics.runs += 1);
        const stopForBudget = () => {
            if (!summary.budgetStopped) DiagnosticConfig.developerDiagnostics && (metrics.budgetStops += 1);
            summary.budgetStopped = true;
        };
        try {
            let candidates = await candidateProjection(safeLimit, scanOffset);
            if (!candidates.length && scanOffset > 0) {
                founderScanOffset = 0;
                scanOffset = 0;
                candidates = await candidateProjection(safeLimit, 0);
            }
            // The clans and the thresholds are read once per batch, so a blocked candidate costs the loop no
            // database wait (like founderCandidates below).
            const clans = candidates.length ? await autonomousClanProjection() : [];
            if (!clans.length && scanOffset > 0 && candidates.length && candidates[0].level < Config.founderMinLevel) {
                founderScanOffset = 0;
                scanOffset = 0;
                candidates = await candidateProjection(safeLimit, 0);
            }
            const thresholds = candidates.length ? await founderThresholds() : {};
            deadlineAt = RealClock.now() + budgetMs;
            if (!candidates.length) return summary;
            const pool = candidates;
            const scanStartedAt = DiagnosticConfig.developerDiagnostics ? RealClock.now() : 0;
            const reservedIds = new Set();
            let processed = 0;
            let wrappedEarly = false;
            for (const candidate of candidates) {
                if (!clans.length && candidate.level < Config.founderMinLevel) {
                    wrappedEarly = true;
                    break;
                }
                if (RealClock.now() >= deadlineAt) {
                    stopForBudget();
                    break;
                }
                processed += 1;
                if (reservedIds.has(candidate.characterId)) continue;
                const availablePool = reservedIds.size
                    ? pool.filter((entry) => !reservedIds.has(entry.characterId))
                    : pool;
                const result = await resolveCandidate(candidate, { clans, pool: availablePool, founderThresholds: thresholds });
                summary.attempted += 1;
                if (result.ok && result.clanId && result.characterId) {
                    summary.joined += 1;
                    reservedIds.add(candidate.characterId);
                    const target = clans.find((clan) => Number(clan.id) === Number(result.clanId));
                    if (target) target.members.push({ id: candidate.characterId, characterId: candidate.characterId,
                        classId: candidate.classId, level: candidate.level, stats: candidate.stats });
                } else if (result.ok && result.clanId) {
                    summary.created += 1;
                    (result.memberIds || [candidate.characterId, ...(result.recruits || []).map((entry) => entry.characterId)])
                        .forEach((id) => reservedIds.add(Number(id)));
                    const membersById = new Map([candidate, ...(result.recruits || [])]
                        .map((entry) => [Number(entry.characterId), entry]));
                    clans.push({
                        id: result.clanId,
                        name: '',
                        level: 0,
                        leaderId: candidate.characterId,
                        members: (result.memberIds || []).map((id) => {
                            const member = membersById.get(Number(id));
                            return { id, characterId: id, classId: member.classId, level: member.level };
                        })
                    });
                } else summary.blocked += 1;
            }
            if (wrappedEarly) {
                founderScanOffset = 0;
            } else {
                // Joined and founding candidates leave the clanId=0 list; counting
                // them would skip as many unseen candidates on the next page.
                founderScanOffset += candidates.slice(0, processed)
                    .filter((candidate) => !reservedIds.has(candidate.characterId)).length;
                if (processed >= candidates.length && candidates.length < safeLimit) founderScanOffset = 0;
            }
            DiagnosticConfig.developerDiagnostics && StageMetrics.record(metrics.stages, 'scan_loop', RealClock.now() - scanStartedAt);
            return summary;
        } finally {
            const durationMs = DiagnosticConfig.developerDiagnostics ? Math.max(0, RealClock.now() - startedAt) : 0;
            DiagnosticConfig.developerDiagnostics && (metrics.durationMs += durationMs);
            DiagnosticConfig.developerDiagnostics && (metrics.durationSamples += 1);
            DiagnosticConfig.developerDiagnostics && (metrics.durationMaxMs = Math.max(metrics.durationMaxMs, durationMs));
            if (RealClock.now() > deadlineAt) DiagnosticConfig.developerDiagnostics && (metrics.budgetOverruns += 1);
            DiagnosticConfig.developerDiagnostics && StageMetrics.record(metrics.stages, 'total', durationMs);
        }
    },

    metrics() {
        if (!DiagnosticConfig.developerDiagnostics) return { enabled: false };
        return {
            founderCandidates: metrics.founderCandidates,
            founderEvaluations: metrics.founderEvaluations,
            founderCreated: metrics.founderCreated,
            founderBlocked: metrics.founderBlocked,
            existingClanJoins: metrics.existingClanJoins,
            joinBlocked: metrics.joinBlocked,
            budgetStops: metrics.budgetStops,
            budgetOverruns: metrics.budgetOverruns,
            runs: metrics.runs,
            durationAvgMs: metrics.durationSamples ? Math.round(metrics.durationMs / metrics.durationSamples) : 0,
            durationMaxMs: metrics.durationMaxMs,
            stages: StageMetrics.snapshot(metrics.stages),
            reasonCounts: Object.fromEntries(metrics.reasonCounts.entries())
        };
    },

    resetMetrics() {
        founderScanOffset = 0;
        Object.keys(metrics).forEach((key) => {
            if (metrics[key] instanceof Map) metrics[key].clear();
            else metrics[key] = 0;
        });
    }
};

module.exports = ClanSimulationService;
