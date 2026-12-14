// Bounded retention of the AI memory and audit tables (conversations, activity
// journal, tool outcomes, LLM turns). Called by PopulationService.runStateRetention
// on main, one policy step per run, round-robin.
const Database = invoke('Database');
const { COMBAT_EVENT_TYPES } = require('../AI/BotCombatMemory');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'PopStPsrRetentionPlanner',
    'popStPsrRetentionConstants'
])();

const CONSTANTS = addon.popStPsrRetentionConstants();
const planner = new addon.PopStPsrRetentionPlanner(COMBAT_EVENT_TYPES);
const optNum = v => (v === undefined ? NaN : Number(v));

function packOptions(input = {}) {
    const src = input || {};
    return {
        defaultNow: Date.now(),
        timestamp: optNum(src.timestamp),
        batchSize: optNum(src.batchSize),
        activityRetentionMs: optNum(src.activityRetentionMs),
        activityRowsPerPair: optNum(src.activityRowsPerPair),
        activityMaxRows: optNum(src.activityMaxRows),
        auditRetentionMs: optNum(src.auditRetentionMs),
        toolOutcomeMaxRows: optNum(src.toolOutcomeMaxRows),
        llmTurnMaxRows: optNum(src.llmTurnMaxRows),
        staleLlmTurnMs: optNum(src.staleLlmTurnMs),
        compactedConversationRetentionMs: optNum(src.compactedConversationRetentionMs),
        conversationMaxUncompactedRows: optNum(src.conversationMaxUncompactedRows)
    };
}

async function driveStep(step) {
    while (step.kind === 'query') {
        const stmt = step.read ? [step.sql, step.params, { read: true }] : [step.sql, step.params];
        const res = await Database.execute(stmt, step.tag);
        const row = Array.isArray(res) ? res[0] : undefined;
        step = planner.advance(step.token, {
            affectedRows: Number(res?.affectedRows || 0),
            seen: Number(row?.seen || 0),
            lowKey: Number(row?.lowKey || 0),
            highKey: Number(row?.highKey || 0),
            lastSub: row?.lastSub === null || row?.lastSub === undefined ? undefined : Number(row.lastSub),
            low: Number(row?.low || 0),
            high: Number(row?.high || 0),
            lowId: Number(row?.lowId || 0),
            hits: Number(row?.hits || 0)
        });
    }
    return { rowsRemoved: step.rowsRemoved, more: step.more };
}

async function runPolicy(name, input = {}) {
    return driveStep(planner.beginPolicy(String(name), packOptions(input)));
}

async function runNextBatch(input = {}) {
    const step = await driveStep(planner.beginNextBatch(packOptions(input)));
    return planner.finishNextBatch(step.rowsRemoved, step.more);
}

module.exports = {
    DAY_MS: CONSTANTS.dayMs,
    DEFAULTS: Object.freeze(CONSTANTS.defaults),
    WALK_ROWS: CONSTANTS.walkRows,
    GROUP_WINDOW_ROWS: CONSTANTS.groupWindowRows,
    policyNames: () => planner.policyNames(),
    runPolicy,
    runNextBatch,
    reset: () => planner.reset(),
    policyIndex: () => planner.policyIndex()
};
