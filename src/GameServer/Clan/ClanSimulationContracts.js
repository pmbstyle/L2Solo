'use strict';

const loadNative = require('../../NativeAddon').createRequiredLoader([
    'clanSimContractsConstants', 'clanSimContractsIsReasonCode',
    'clanSimContractsNormalizeGoal', 'clanSimContractsNormalizeState'
]);
const ClanSimulationConfig = require('./ClanSimulationConfig');

const constants = loadNative().clanSimContractsConstants();
const STATE_VERSION = constants.stateVersion;
const AUTOMATION_MODES = Object.freeze(constants.automationModes);
const GOAL_STATUSES = Object.freeze(constants.goalStatuses);
const GOAL_TYPES = Object.freeze(constants.goalTypes);
const EXECUTION_PLANS = Object.freeze(constants.executionPlans);
const REASON_CODES = Object.freeze(Object.fromEntries(
    constants.reasonCodes.map(({ key, value }) => [key, value])
));
const KNOWN_REASON_CODES = new Set(Object.values(REASON_CODES));

const cloneObj = (v) => (v && typeof v === 'object' && !Array.isArray(v) ? { ...v } : {});
const str = (v) => (typeof v === 'string' ? v : '');
const num = (v) => Number(v);

function packGoal(goal) {
    if (!goal || typeof goal !== 'object') return undefined;
    const p = goal.plan;
    return {
        goalType: str(goal.type),
        required: num(goal.required),
        progress: num(goal.progress),
        plan: p && typeof p === 'object' ? {
            kind: str(p.kind),
            sourceId: num(p.sourceId),
            beneficiaryId: num(p.beneficiaryId),
            selectedAt: num(p.selectedAt)
        } : undefined,
        assignedMemberIds: Array.isArray(goal.assignedMemberIds) ? goal.assignedMemberIds.map(num) : [],
        partyId: str(goal.partyId),
        catastrophicFailures: num(goal.catastrophicFailures),
        status: str(goal.status),
        reasonCodes: Array.isArray(goal.reasonCodes) ? goal.reasonCodes.map(str) : [],
        createdAt: num(goal.createdAt),
        progressAt: num(goal.progressAt || goal.createdAt),
        updatedAt: num(goal.updatedAt)
    };
}

function mapGoal(out, raw) {
    if (!out) return null;
    return {
        type: out.goalType,
        target: cloneObj(raw?.target),
        required: out.required,
        progress: out.progress,
        plan: out.plan ? {
            kind: out.plan.kind,
            sourceId: out.plan.sourceId ?? null,
            beneficiaryId: out.plan.beneficiaryId ?? null,
            selectedAt: out.plan.selectedAt ?? null
        } : null,
        assignedMemberIds: out.assignedMemberIds,
        partyId: out.partyId ?? null,
        catastrophicFailures: out.catastrophicFailures,
        status: out.status,
        reasonCodes: out.reasonCodes,
        createdAt: out.createdAt,
        progressAt: out.progressAt,
        progressSnapshot: cloneObj(raw?.progressSnapshot),
        updatedAt: out.updatedAt
    };
}

function normalizeGoal(goal, timestamp = Date.now()) {
    const packed = packGoal(goal);
    if (!packed) return null;
    return mapGoal(loadNative().clanSimContractsNormalizeGoal(packed, num(timestamp)), goal);
}

function normalizeState(state = {}, timestamp = Date.now()) {
    const s = state || {};
    const out = loadNative().clanSimContractsNormalizeState({
        mode: str(s.mode),
        clanId: num(s.clanId),
        leaderId: num(s.leaderId),
        level: num(s.level),
        memberIds: Array.isArray(s.memberIds) ? s.memberIds.map(num) : [],
        goal: packGoal(s.goal),
        contributionLedgerVersion: num(s.contributionLedgerVersion),
        warehouseRevision: num(s.warehouseRevision),
        updatedAt: num(s.updatedAt)
    }, num(timestamp));
    if (!out) return null;
    return {
        version: out.version,
        mode: out.mode,
        clanId: out.clanId,
        leaderId: out.leaderId ?? null,
        level: out.level,
        memberIds: out.memberIds,
        goal: mapGoal(out.goal, s.goal),
        contributionLedgerVersion: out.contributionLedgerVersion,
        warehouseRevision: out.warehouseRevision,
        updatedAt: out.updatedAt
    };
}

const isReasonCode = (code) => (typeof code === 'string' ? loadNative().clanSimContractsIsReasonCode(code) : false);

module.exports = {
    STATE_VERSION,
    AUTOMATION_MODES,
    GOAL_STATUSES,
    GOAL_TYPES,
    EXECUTION_PLANS,
    REASON_CODES,
    KNOWN_REASON_CODES,
    normalizeGoal,
    normalizeState,
    isReasonCode,
    config: ClanSimulationConfig
};
