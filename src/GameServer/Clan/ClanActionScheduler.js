'use strict';

const loadNative = require('../../NativeAddon').createRequiredLoader([
    'clanSchedulerKey', 'clanSchedulerSelect', 'clanSchedulerRecordClaim',
    'clanSchedulerRefundClaim', 'clanSchedulerContinueAction'
]);

const key = loadNative().clanSchedulerKey();
const list = (value) => (Array.isArray(value) ? value : []);

function packSaved(saved = {}) {
    const s = saved || {};
    const resumed = Object.entries(s.resumed && typeof s.resumed === 'object' ? s.resumed : {})
        .map(([actionType, val]) => ({ actionType, resumed: val === true }));
    const clanOrders = Object.entries(s.clanOrders && typeof s.clanOrders === 'object' ? s.clanOrders : {})
        .map(([actionType, arr]) => ({ actionType, clanIds: list(arr).map(Number) }));
    const resumedClans = Object.entries(s.resumedClans && typeof s.resumedClans === 'object' ? s.resumedClans : {})
        .flatMap(([actionType, map]) => (map && typeof map === 'object'
            ? Object.entries(map).filter(([, val]) => val !== null && val !== undefined)
                .map(([clanId, val]) => ({ actionType, clanId, resumed: Boolean(val) }))
            : []));
    return {
        continuations: list(s.continuations).map(Number),
        order: list(s.order).filter((t) => typeof t === 'string'),
        resumed,
        clanOrders,
        hasResumedClans: Boolean(s.resumedClans),
        resumedClans
    };
}

function select(actions, saved = {}, at) {
    const packed = (actions || []).map((a) => ({
        id: Number(a?.id),
        clanId: Number(a?.clanId) || 0,
        actionType: String(a?.actionType ?? ''),
        status: String(a?.status ?? ''),
        priority: Number(a?.priority),
        availableAt: Number(a?.availableAt)
    }));
    const out = loadNative().clanSchedulerSelect(packed, packSaved(saved), Number(at));
    if (out.actionId === undefined || out.actionId === null) return { actionId: null };
    return { actionId: out.actionId, before: out.before, state: out.state };
}

function recordClaim(selection, action) {
    const receipt = loadNative().clanSchedulerRecordClaim(Number(action.id), Number(action.attempt), Number(action.leaseUntil));
    return { ...selection.state, claim: { ...receipt, before: selection.before } };
}

function refundClaim(saved, action) {
    const receipt = saved?.claim;
    if (!receipt || typeof receipt.id !== 'number' || typeof receipt.attempt !== 'number'
        || typeof receipt.leaseUntil !== 'number' || !loadNative().clanSchedulerRefundClaim(
        receipt.id, receipt.attempt, receipt.leaseUntil,
        Number(action.id), Number(action.attempt), Number(action.leaseUntil)
    )) return saved;
    const current = { ...saved };
    delete current.claim;
    return {
        ...current,
        order: receipt.before.order,
        resumed: receipt.before.resumed,
        clanOrders: receipt.before.clanOrders || {},
        resumedClans: receipt.before.resumedClans || {}
    };
}

function continueAction(saved = {}, actionId) {
    return {
        ...saved,
        continuations: loadNative().clanSchedulerContinueAction(list(saved?.continuations).map(Number), Number(actionId))
    };
}

module.exports = { key, select, recordClaim, refundClaim, continueAction };
