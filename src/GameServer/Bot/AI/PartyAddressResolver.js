'use strict';

const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botPartyAddrNameVariants',
    'botPartyAddrEditDistanceAtMostOne',
    'botPartyAddrResolve'
]);
const addon = loadNative();

const MIN_PREFIX_LENGTH = 4;

const nameVariants = (name) => addon.botPartyAddrNameVariants(String(name || ''));
const editDistanceAtMostOne = (left, right) => addon.botPartyAddrEditDistanceAtMostOne(String(left), String(right));

function candidateName(candidate) {
    if (candidate?.name) return String(candidate.name);
    const actor = candidate?.session?.actor || candidate?.actor;
    return typeof actor?.fetchName === 'function' ? actor.fetchName() : '';
}

function candidateId(candidate) {
    if (candidate?.id !== undefined && candidate?.id !== null) return candidate.id;
    const actor = candidate?.session?.actor || candidate?.actor;
    return typeof actor?.fetchId === 'function' ? actor.fetchId() : candidateName(candidate);
}

const idKey = (id) => (id === null ? 'null' : id === undefined ? 'undef' : `${typeof id}:${String(id)}`);

function resolve(text, candidates = [], options = {}) {
    const list = Array.isArray(candidates) ? candidates : [];
    const packed = list.map((candidate) => ({
        idKey: idKey(candidateId(candidate)),
        name: String(candidateName(candidate) || '')
    }));
    const rawMin = options?.minPrefixLength;
    const minPrefixLength = rawMin === undefined ? undefined : Number(rawMin || MIN_PREFIX_LENGTH);
    const out = addon.botPartyAddrResolve(String(text || ''), packed, minPrefixLength);
    return {
        status: out.status,
        candidate: out.candidateIndex !== undefined ? list[out.candidateIndex] : null,
        matches: out.matchIndices.map((idx) => list[idx]),
        alias: out.alias ?? null,
        matchType: out.matchType ?? null
    };
}

module.exports = {
    MIN_PREFIX_LENGTH,
    editDistanceAtMostOne,
    nameVariants,
    resolve
};
