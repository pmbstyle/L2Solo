const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanSocialJournalConstants', 'botAiPlanSocialJournalBeginRecord',
    'botAiPlanSocialJournalPushMemory', 'botAiPlanSocialJournalRecentMemory',
    'botAiPlanSocialJournalSearchPlan', 'botAiPlanSocialJournalSearchMemory',
    'botAiPlanSocialJournalNormalizeRow', 'botAiPlanSocialJournalResetMemory',
    'botAiPlanSocialJournalMemorySize'
])();
const FailureLog = require('../../../FailureLog');
const Database = invoke('Database');
const { EVENT_TYPES } = require('./BotCombatMemory');

const { defaultLimit: DEFAULT_LIMIT, defaultCoalesceWindowMs: DEFAULT_COALESCE_WINDOW_MS } = addon.botAiPlanSocialJournalConstants();
const COLS = 'id, playerId, botId, eventType, summary, weight, dedupeKey, count, createdAt, updatedAt, metaJson';
let schemaPromise = null;

function serializeMeta(value) {
    if (!value) return { metaJson: undefined, participantIds: [] };
    let source = value;
    if (typeof value !== 'object') { try { source = JSON.parse(String(value)); } catch { return { metaJson: undefined, participantIds: [] }; } }
    if (!source || typeof source !== 'object') return { metaJson: undefined, participantIds: [] };
    try { return { metaJson: JSON.stringify(source), participantIds: Array.isArray(source.participantIds) ? source.participantIds.map(Number).filter(Number.isFinite) : [] }; }
    catch { return { metaJson: undefined, participantIds: [] }; }
}

function toEvent(ev) {
    if (!ev) return null;
    let meta = null;
    try { meta = ev.metaJson ? JSON.parse(ev.metaJson) : null; } catch { meta = null; }
    return { id: ev.id, playerId: ev.playerId ?? null, botId: ev.botId, eventType: ev.eventType, summary: ev.summary, weight: ev.weight, dedupeKey: ev.dedupeKey ?? null, count: ev.count, createdAt: ev.createdAt, updatedAt: ev.updatedAt, meta };
}

function normalizeRow(row) {
    return row ? toEvent(addon.botAiPlanSocialJournalNormalizeRow({
        id: Number(row.id || 0), playerId: row.playerId != null ? Number(row.playerId) : undefined,
        botId: Number(row.botId || 0), eventType: String(row.eventType || ''), summary: String(row.summary || ''),
        weight: row.weight != null ? Number(row.weight) : undefined, dedupeKey: row.dedupeKey ? String(row.dedupeKey) : undefined,
        count: row.count != null ? Number(row.count) : undefined, createdAt: Number(row.createdAt || 0),
        updatedAt: Number(row.updatedAt || 0), metaJson: row.metaJson ? String(row.metaJson) : undefined
    })) : null;
}

function ensureSchema() {
    if (!Database.isReady()) return Promise.resolve(false);
    return (schemaPromise ||= Database.execute(['SELECT 1 FROM bot_activity_journal LIMIT 1', []], 'schema:bot-activity-journal').then(() => true).catch(() => false));
}

// Callers fire and forget, so it never rejects: a failure is counted (FailureLog) and the event lost.
const record = (input = {}) => recordEvent(input).catch((error) => { FailureLog.note('journal.record', error); return { ok: false, reason: 'journal_error' }; });

async function recordEvent(input = {}) {
    const { metaJson, participantIds } = serializeMeta(input.meta);
    const { prep, coalescedEvent } = addon.botAiPlanSocialJournalBeginRecord({
        botId: Number(input.botId || 0), playerId: input.playerId != null ? Number(input.playerId) : undefined,
        eventType: String(input.eventType || ''), summary: String(input.summary || ''),
        weight: input.weight != null ? Number(input.weight) : undefined, dedupeKey: input.dedupeKey ? String(input.dedupeKey) : undefined,
        coalesceWindowMs: input.coalesceWindowMs != null ? Number(input.coalesceWindowMs) : undefined,
        createdAt: input.createdAt != null ? Number(input.createdAt) : undefined, nowMs: Date.now(), metaJson, participantIds
    });
    if (!prep.ok) return { ok: false, reason: prep.reason };
    if (coalescedEvent) return { ok: true, inserted: false, coalesced: true, event: toEvent(coalescedEvent) };
    const dbMeta = prep.dbMetaJson ?? null, playerIdSql = prep.playerId ?? null, dedupeKeySql = prep.dedupeKey ?? null;
    if (Database.isReady() && await ensureSchema()) {
        try {
            if (dedupeKeySql && prep.coalesceWindowMs > 0) {
                const rows = await Database.execute([`SELECT ${COLS} FROM bot_activity_journal WHERE botId = ? AND playerId IS ? AND eventType = ? AND dedupeKey = ? AND updatedAt >= ? ORDER BY updatedAt DESC LIMIT 1`,
                    [prep.botId, playerIdSql, prep.eventType, dedupeKeySql, prep.createdAt - prep.coalesceWindowMs]], 'bot-activity:coalesce-find');
                const current = normalizeRow(rows[0]);
                if (current) {
                    await Database.execute(['UPDATE bot_activity_journal SET summary = ?, weight = ?, count = count + 1, updatedAt = ?, metaJson = ? WHERE id = ?',
                        [prep.summary, prep.weight, prep.createdAt, dbMeta, current.id]], 'bot-activity:coalesce-update');
                    current.summary = prep.summary; current.weight = Math.max(current.weight, prep.weight); current.count += 1; current.updatedAt = prep.createdAt;
                    if (prep.metaJson) { try { current.meta = JSON.parse(prep.metaJson); } catch { /* keep */ } }
                    return { ok: true, inserted: false, coalesced: true, event: current };
                }
            }
            const result = await Database.execute([`INSERT INTO bot_activity_journal (playerId, botId, eventType, summary, weight, dedupeKey, count, createdAt, updatedAt, metaJson) VALUES (?, ?, ?, ?, ?, ?, 1, ?, ?, ?)`,
                [playerIdSql, prep.botId, prep.eventType, prep.summary, prep.weight, dedupeKeySql, prep.createdAt, prep.createdAt, dbMeta]], 'bot-activity:insert');
            const rows = await Database.execute([`SELECT ${COLS} FROM bot_activity_journal WHERE id = ? LIMIT 1`, [Number(result.insertId || 0)]], 'bot-activity:insert-row');
            const event = normalizeRow(rows[0]) || { id: Number(result.insertId || 0), playerId: playerIdSql, botId: prep.botId, eventType: prep.eventType, summary: prep.summary, weight: prep.weight, dedupeKey: dedupeKeySql, count: 1, createdAt: prep.createdAt, updatedAt: prep.createdAt, meta: prep.metaJson ? JSON.parse(prep.metaJson) : null };
            return { ok: true, inserted: true, event };
        } catch (error) { FailureLog.note('journal.write', error); }
    }
    return { ok: true, inserted: true, event: toEvent(addon.botAiPlanSocialJournalPushMemory(prep)) };
}

async function recent(input = {}) {
    const botId = Number(input.botId || 0), playerId = input.playerId != null ? Number(input.playerId) : undefined, limit = input.limit != null ? Number(input.limit) : undefined;
    if (Number.isInteger(botId) && botId > 0 && Database.isReady() && await ensureSchema()) {
        try {
            const pId = Number.isInteger(playerId) && playerId > 0 ? playerId : null;
            const rows = await Database.execute([`SELECT ${COLS} FROM bot_activity_journal WHERE botId = ? AND (playerId IS ? OR playerId IS NULL) ORDER BY updatedAt DESC, id DESC LIMIT ?`, [botId, pId, Math.max(1, Math.min(50, Number(limit || DEFAULT_LIMIT)))]], 'bot-activity:recent');
            return rows.map(normalizeRow).filter(Boolean).reverse();
        } catch { /* memory fallback */ }
    }
    return addon.botAiPlanSocialJournalRecentMemory(botId, playerId, limit).map(toEvent);
}

async function search(input = {}) {
    const searchIn = {
        botId: Number(input.botId || 0), playerId: input.playerId != null ? Number(input.playerId) : undefined,
        query: input.query != null ? String(input.query) : undefined, limit: input.limit != null ? Number(input.limit) : undefined,
        combatKind: input.combatKind ? String(input.combatKind) : undefined, includeCombat: input.includeCombat !== false,
        since: input.since != null ? Number(input.since) : undefined, before: input.before != null ? Number(input.before) : undefined,
        withParticipant: input.withParticipant != null ? Number(input.withParticipant) : undefined, matchParticipantNames: Boolean(input.matchParticipantNames)
    };
    const plan = addon.botAiPlanSocialJournalSearchPlan(searchIn);
    if (Database.isReady() && await ensureSchema()) {
        try {
            const typeFilter = plan.types.length ? `AND eventType ${plan.includeCombat ? 'IN' : 'NOT IN'} (${plan.types.map(() => '?').join(', ')})` : '';
            const participantIds = "json_each(CASE WHEN json_valid(metaJson) THEN metaJson ELSE '{}' END, '$.participantIds')";
            const participantFilter = plan.participant ? `AND EXISTS (SELECT 1 FROM ${participantIds} WHERE value = ?)` : '';
            const nameMatches = plan.hasNameMatches ? `, CASE WHEN eventType = ? THEN (SELECT json_group_array(id) FROM (SELECT c.id FROM ${participantIds} AS participant JOIN characters c ON c.id = participant.value WHERE c.name LIKE ? ESCAPE '\\' ORDER BY c.name = ? COLLATE NOCASE DESC, c.id)) END AS matchedParticipantIds` : '';
            const rows = await Database.execute([`SELECT * FROM (SELECT ${COLS} ${nameMatches} FROM bot_activity_journal WHERE botId = ? AND (playerId IS ? OR playerId IS NULL) AND eventType NOT GLOB 'llm_*' AND eventType NOT GLOB 'ambient_mood*' AND updatedAt >= ? AND updatedAt < ? ${typeFilter} ${participantFilter}) WHERE (summary LIKE ? ESCAPE '\\' ${nameMatches ? 'OR json_array_length(matchedParticipantIds) > 0' : ''}) ORDER BY updatedAt DESC, id DESC LIMIT ?`,
                [...(nameMatches ? [EVENT_TYPES.pvp[0], plan.escapedLike, plan.needle] : []), plan.botId, plan.playerId ?? null, plan.since, plan.before, ...plan.types, ...(plan.participant ? [plan.participant] : []), plan.escapedLike, plan.count]], 'bot-activity:search');
            return rows.filter(Boolean).map((r) => ({ ...normalizeRow(r), ...(r.matchedParticipantIds ? { matchedParticipantIds: JSON.parse(r.matchedParticipantIds) } : {}) })).reverse();
        } catch { /* memory fallback */ }
    }
    return addon.botAiPlanSocialJournalSearchMemory(searchIn).map(toEvent);
}

module.exports = {
    DEFAULT_LIMIT, DEFAULT_COALESCE_WINDOW_MS, ensureSchema, record, recent, search,
    resetMemory() { addon.botAiPlanSocialJournalResetMemory(); schemaPromise = null; },
    memorySize() { return addon.botAiPlanSocialJournalMemorySize(); }
};
