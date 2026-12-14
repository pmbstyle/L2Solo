const { fnv1a32 } = require('../Fnv1a');
const Diagnostics = require('../Economy/EconomyDiagnostics');
const Database = invoke('Database');
const Config = invoke('GameServer/Bot/Population/PopulationConfig');
const BotLifeState = invoke('GameServer/Bot/Population/BotLifeState');
const PartyRisk = require('./PartySpotRiskPolicy');
const TableChannel = require('./ColdTableChannel').shared;
const RaidEncounterScope = invoke('GameServer/RaidBoss/RaidEncounterScope');
const Trace = require('../DecisionTrace');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'PopStPsrPartyIndex',
    'popStPsrNormalizeMembership',
    'popStPsrPreparePartyCommit',
    'popStPsrPartyTraceEvents'
])();

const TABLE = 'bot_background_parties';
const cache = new Map();
const byStatus = new Map([['active', new Set()], ['hot', new Set()]]);
const publicationListeners = new Set();
const nativeIndex = new addon.PopStPsrPartyIndex();

function raidBossKey(party) {
    const objective = party?.stats?.objective;
    if (objective?.sourceKind !== 'raid') return 0;
    const bossKey = Number(objective.raidBossTemplateId || objective.npcId);
    return bossKey > 0 ? bossKey : 0;
}

function activeOf(ids, reader) {
    Diagnostics.count('party_index', 'hit', reader);
    Diagnostics.count('party_index', 'scan_avoided', reader, byStatus.get('active').size);
    return ids.map(id => cache.get(id));
}

// The 'parties' table (ColdTableChannel, key: party id): an active party's
// snapshot plus the raid owner of its full roster and the re-plan due mark
// (PopulationService.partyRequirementRefreshDue), both read when the row is
// published. A party that is no longer active leaves the table. The worker
// reads its party and leadership from it (ColdSimulationKernel.partyRow).
let requirementDue = () => false;
function tableRow(party) {
    const roster = party.stats?.objective?.fullRoster;
    return { ...party, raidOwner: roster && Database.isReady() ? Database.clanRaidOwner(roster) : null,
        requirementRefresh: requirementDue(String(party.partyId)) === true };
}

function skippedWrite(reason, partyId) {
    const summary = nativeIndex.recordSkippedWrite(String(reason), Date.now());
    if (summary !== null && summary !== undefined) {
        utils.infoWarn('BotParty', 'party row writes that wrote nothing since start: %s (last: %s)', summary, partyId);
    }
    return null;
}

function publish(partyId) {
    const party = cache.get(String(partyId));
    TableChannel.changed('parties', party?.status === 'active' ? tableRow(party)
        : { key: String(partyId), removed: true });
}

TableChannel.register('parties', {
    key: row => row.partyId,
    allRows: () => Array.from(byStatus.get('active'), id => tableRow(cache.get(id)))
});

function acceptedParty(snapshot) {
    const current = cache.get(snapshot.partyId);
    const stamp = fnv1a32(JSON.stringify(snapshot));
    const objective = snapshot.stats?.objective;
    const outcome = nativeIndex.accept(
        String(snapshot.partyId), String(snapshot.status), Number(snapshot.leaderId) || 0,
        Number(objective?.clanId) || 0, String(objective?.clanGoalKey || ''),
        raidBossKey(snapshot), stamp, Boolean(current)
    );
    if (outcome.unchanged) return current;
    cache.set(snapshot.partyId, snapshot);
    for (const ids of byStatus.values()) ids.delete(snapshot.partyId);
    byStatus.get(snapshot.status)?.add(snapshot.partyId);
    if (outcome.raidBossChanged) RaidEncounterScope.changed(outcome.bossKey);
    for (const listener of publicationListeners) {
        try { listener(snapshot, current || null); }
        catch (error) { utils.infoWarn('BotParty', 'publication listener failed: %s', error?.message || error); }
    }
    // After the listeners: the row reads the due mark they set.
    publish(snapshot.partyId);
    if (!outcome.liveStatus) {
        cache.delete(snapshot.partyId);
        invoke('GameServer/Bot/Economy/EconomyContext').forgetGroup(snapshot.partyId);
    }
    return snapshot;
}

const packTrace = s => ({
    partyId: String(s.partyId), status: String(s.status), revision: Number(s.revision),
    leaderId: Number(s.leaderId), memberIds: (s.memberIds || []).map(Number),
    spotId: s.spotId == null ? undefined : String(s.spotId),
    objectiveReason: s.stats?.objective?.reason ? String(s.stats.objective.reason) : undefined,
    partyBreakReason: s.stats?.partyBreakReason ? String(s.stats.partyBreakReason) : undefined,
    raidEncounterStatus: s.stats?.raidEncounter?.status ? String(s.stats.raidEncounter.status) : undefined,
    raidBossNpcId: Number(s.stats?.objective?.raidBossTemplateId || s.stats?.objective?.npcId) || 0
});

function traceChange(current, next) {
    for (const ev of addon.popStPsrPartyTraceEvents(current ? packTrace(current) : undefined, packTrace(next))) {
        Trace.record(ev);
    }
}

let initialized = false;
let initStarted = false;
let initPromise = null;

function now() { return Date.now(); }
function safeJson(value) { return JSON.stringify(value || {}); }
function parseJson(raw, fallback) {
    if (!raw) return fallback;
    try { return JSON.parse(raw); } catch { return fallback; }
}

function normalize(row) {
    const membership = addon.popStPsrNormalizeMembership(
        Number(row.leaderId || 0),
        Array.from(parseJson(row.memberIdsJson, []) || [], Number)
    );
    return {
        partyId: row.partyId || '',
        leaderId: membership.leaderId,
        memberIds: membership.memberIds,
        spotId: row.spotId || null,
        startedAt: Number(row.startedAt || 0),
        nextResolveAt: row.nextResolveAt ? Number(row.nextResolveAt) : null,
        cohesion: Number(row.cohesion || 0),
        risk: Number(row.risk || 0),
        status: row.status || 'active',
        roleCoverage: parseJson(row.roleCoverageJson, {}),
        stats: PartyRisk.marksInSteps(parseJson(row.statsJson, {}), row.partyId || '', Date.now()),
        updatedAt: Number(row.updatedAt || 0),
        revision: Number(row.revision || 0)
    };
}

// The bots' downtime (BotLifeState.bootPause) moves the active parties'
// due times too: the party row is the leader's scheduling authority. Before
// loadActive, so the cache reads the moved row (its updatedAt moves by the same
// delta, so the party commit fence still matches the row).
function shiftDueTimesByDowntime() {
    return BotLifeState.bootPause().then(({ startedAt, downtimeMs }) => {
        if (!(downtimeMs > 0)) return 0;
        return Database.execute([
            `UPDATE ${TABLE} SET nextResolveAt = nextResolveAt + ?, updatedAt = updatedAt + ?, revision = revision + 1
            WHERE status = 'active' AND nextResolveAt > 0 AND updatedAt > 0 AND updatedAt < ?`,
            [downtimeMs, downtimeMs, startedAt]
        ]).then((result) => {
            const shifted = Number(result?.affectedRows || 0);
            utils.infoWarn('BotParty', 'cold hydrate: shifted %d party due times by %d ms', shifted, downtimeMs);
            return shifted;
        });
    });
}

const BackgroundPartyState = {
    subscribeChanges(listener) {
        if (typeof listener !== 'function') throw new TypeError('invalid_party_publication_listener');
        publicationListeners.add(listener);
        return () => publicationListeners.delete(listener);
    },
    init() {
        if (initialized) return Promise.resolve(true);
        if (initStarted) return initPromise;
        initStarted = true;

        initPromise = Database.execute(['SELECT 1', []], 'schema:bot-parties')
            .then(() => Database.execute([`UPDATE ${TABLE} SET status = 'active', nextResolveAt = ?, updatedAt = ?, revision = revision + 1 WHERE status = 'hot'`, [now() + 30000, now()]], 'bot-party:startup-recovery'))
            .then(() => BotLifeState.wholeClocks(TABLE, ['startedAt', 'nextResolveAt', 'updatedAt']))
            .then(() => shiftDueTimesByDowntime())
            .then(() => this.loadActive()).then(() => {
                initialized = true;
                utils.infoSuccess('BotParty', 'background party table ready');
                return true;
            }).catch((err) => {
                utils.infoWarn('BotParty', 'background party table unavailable: %s', err.message);
                return false;
            });

        return initPromise;
    },

    loadActive() {
        return Database.execute([
            `SELECT * FROM ${TABLE} WHERE status = 'active'`,
            []
        ]).then((rows) => {
            const next = rows.map(normalize);
            const keys = Array.from(cache.keys());
            const changedOrder = keys.length !== next.length || next.some((party, index) => party.partyId !== keys[index]);
            if (changedOrder) {
                const kept = new Set(next.map(party => String(party.partyId)));
                for (const id of byStatus.get('active')) if (!kept.has(id)) TableChannel.changed('parties', { key: id, removed: true });
                cache.clear();
                for (const ids of byStatus.values()) ids.clear();
                nativeIndex.clear();
            }
            next.forEach(acceptedParty);
            return Array.from(cache.values());
        });
    },

    purgeHistory(limit = Config.partyHistoryCleanupBatchSize, timestamp = now()) {
        if (!initialized) return Promise.resolve(0);
        const retentionMs = Math.max(0, Number(Config.partyHistoryRetentionMs) || 0);
        if (!retentionMs) return Promise.resolve(0);
        const safeLimit = Math.max(1, Math.min(5000, Number(limit) || 1000));
        const cutoff = Math.max(0, Number(timestamp) - retentionMs);
        return Database.execute([
            `DELETE FROM ${TABLE}
             WHERE partyId IN (
                SELECT parties.partyId FROM ${TABLE} parties
                WHERE status NOT IN ('active', 'const_paused')
                  AND parties.updatedAt <= ?
                  AND NOT EXISTS (
                      SELECT 1 FROM bot_life_state life
                      WHERE life.partyId = parties.partyId
                  )
                ORDER BY parties.updatedAt ASC
                LIMIT ${safeLimit}
             )`,
            [cutoff]
        ]).then((result) => {
            const deleted = Number(result?.affectedRows || 0);
            if (deleted > 0) utils.infoWarn('BotParty', 'purged %d dissolved background party history row(s)', deleted);
            return deleted;
        }).catch((err) => {
            utils.infoWarn('BotParty', 'failed to purge dissolved background party history: %s', err.message);
            return 0;
        });
    },

    createOrUpdate(party, options = {}) {
        const prepared = this.prepareCommit(party);
        if (!prepared) return Promise.resolve(skippedWrite('roster_size', party?.partyId));
        const ready = initialized ? Promise.resolve(true) : this.init();

        return ready.then((isReady) => {
            if (!isReady) return skippedWrite('db_not_ready', prepared.snapshot.partyId);
            return Database.saveBackgroundParty(prepared.row, options).then((result) => {
                // Only the whole-party lifecycle can change a hot roster.
                // A cold maintenance job may have prepared this save before activation.
                if (!result.affectedRows) return skippedWrite(result.reason || 'not_written', prepared.snapshot.partyId);
                (result.lifeRows || []).forEach(row => BotLifeState.acceptNewerLifecycleRow(row));
                return this.acceptRow(result.row);
            });
        }).catch((err) => {
            utils.infoWarn('BotParty', 'failed to save background party %s: %s', prepared.snapshot.partyId, err.message);
            return skippedWrite('db_error', prepared.snapshot.partyId);
        });
    },

    async commitGoals(party, members, joint) {
        const next = { ...party, stats: { ...party.stats, ...joint },
            updatedAt: Math.max(Date.now(), Number(party.updatedAt || 0) + 1) };
        if (!Database.isReady()) return this.createOrUpdate(next);
        const result = await Database.commitBackgroundPartyGoals({
            partyId: party.partyId, expectedPartyRevision: Number(party.revision || 0),
            leaderId: Number(party.leaderId), memberIds: party.memberIds,
            sources: require('./PartyGoalCalculation').sources(members),
            statsJson: safeJson(next.stats), updatedAt: next.updatedAt });
        return result.ok ? this.acceptRow(result.partyRow) : null;
    },

    prepareCommit(party) {
        if (!party?.partyId) return null;
        const current = cache.get(String(party.partyId))?.stats;
        const prep = addon.popStPsrPreparePartyCommit({
            partyId: String(party.partyId),
            status: party.status ? String(party.status) : 'active',
            leaderId: Number(party.leaderId || 0),
            memberIds: Array.from(party.memberIds || [], Number),
            partyMinSize: Number(Config.partyMinSize),
            startedAt: Number(party.startedAt || 0),
            nextResolveAt: Number(party.nextResolveAt || 0),
            cohesion: party.cohesion == null ? undefined : Number(party.cohesion),
            risk: party.risk == null ? undefined : Number(party.risk),
            nowMs: now(),
            currentGoalVer: Number(current?.clanGoalInvalidationVersion || 0),
            nextGoalVer: Number(party.stats?.clanGoalInvalidationVersion || 0)
        });
        if (!prep) return null;
        const baseStats = prep.mergeCurrentGoal && current
            ? { ...party.stats, objective: current.objective, acquisitionGoal: current.acquisitionGoal,
                clanGoalInvalidationVersion: current.clanGoalInvalidationVersion }
            : (party.stats || {});
        const row = {
            partyId: party.partyId, leaderId: prep.leaderId, memberIdsJson: safeJson(prep.memberIds),
            spotId: party.spotId || null, startedAt: prep.startedAt, nextResolveAt: prep.nextResolveAt ?? null,
            cohesion: prep.rowCohesion, risk: prep.rowRisk, status: prep.status,
            roleCoverageJson: safeJson(party.roleCoverage || {}), statsJson: safeJson(baseStats), updatedAt: prep.updatedAt
        };
        return {
            row,
            snapshot: {
                partyId: party.partyId || '', leaderId: prep.leaderId, memberIds: prep.memberIds,
                spotId: row.spotId, startedAt: prep.startedAt, nextResolveAt: prep.nextResolveAt ?? null,
                cohesion: prep.snapshotCohesion, risk: prep.snapshotRisk, status: prep.status,
                roleCoverage: parseJson(row.roleCoverageJson, {}),
                stats: PartyRisk.marksInSteps(parseJson(row.statsJson, {}), row.partyId || '', Date.now()),
                updatedAt: prep.updatedAt, revision: 0
            }
        };
    },

    acceptRow(row) {
        const snapshot = normalize(row);
        if (Trace.on()) traceChange(cache.get(snapshot.partyId), snapshot);
        return acceptedParty(snapshot);
    },

    useRequirementDue(reader) { requirementDue = typeof reader === 'function' ? reader : () => false; },
    publish,
    find(partyId) { return cache.get(String(partyId || '')) || null; },

    recordHotFight(partyId, sample = {}) {
        const key = String(partyId || '');
        const party = cache.get(key);
        if (!party || party.status !== 'hot') return null;
        if (raidBossKey(party) || party.stats?.objective?.raidBoss === true
            || party.stats?.objective?.opportunisticRaid === true || party.stats?.raidEncounter
            || party.stats?.warOperation) return null;
        const updated = PartyRisk.recordHotFight(party, sample);
        if (updated === party) return party;
        cache.set(key, updated);
        nativeIndex.updateStamp(key, fnv1a32(JSON.stringify(updated)));
        return updated;
    },

    active() { return Array.from(byStatus.get('active'), id => cache.get(id)); },
    admitted() { return [...byStatus.get('active'), ...byStatus.get('hot')].map(id => cache.get(id)); },
    activeByLeaders(leaderIds, reader = 'unknown') {
        return activeOf(nativeIndex.activeByLeaders(Float64Array.from(leaderIds || [], v => Number(v) || 0)), reader);
    },
    activeByObjectiveClan(clanId, reader = 'unknown') {
        return activeOf(nativeIndex.activeByObjectiveClan(Number(clanId) || 0), reader);
    },
    activeByGoalKey(goalKey, reader = 'unknown') {
        return activeOf(nativeIndex.activeByGoalKey(String(goalKey || '')), reader);
    },
    raidCompetitors(bossKey, status, exceptPartyId, reader = 'unknown') {
        Diagnostics.count('party_index', 'hit', reader);
        Diagnostics.count('party_index', 'scan_avoided', reader,
            byStatus.get('active').size + (status === 'hot' ? byStatus.get('hot').size : 0));
        const key = typeof bossKey === 'number' ? bossKey : NaN;
        const exceptId = typeof exceptPartyId === 'string' ? exceptPartyId : undefined;
        return nativeIndex.raidCompetitors(key, typeof status === 'string' ? status : '', exceptId).map(id => cache.get(id));
    },
    raidBossKey,
    raidBossKeys() { return nativeIndex.raidBossKeys().values(); },
    activeByIds(partyIds, reader = 'unknown') {
        return activeOf(nativeIndex.activeByIds(Array.from(partyIds || [], String)), reader);
    },

    setStatus(partyId, status, reason) {
        const party = this.find(partyId);
        if (!party) return Promise.resolve(null);
        return this.createOrUpdate({ ...party, status, stats: { ...party.stats, partyBreakReason: reason } });
    },

    size() { return cache.size; },
    counts() {
        const active = byStatus.get('active').size;
        return { active, inactive: cache.size - active, total: cache.size };
    }
};

module.exports = BackgroundPartyState;
