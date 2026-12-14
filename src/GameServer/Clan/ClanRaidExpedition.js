'use strict';

// One durable encounter owns all parties, so HP, regeneration, admission and
// rewards have one writer. Party skills still see groups of at most nine.
const addon = require('../../NativeAddon').createRequiredLoader([
    'clanRaidExpeditionValidGroups', 'clanRaidExpeditionGroups', 'clanRaidExpeditionCapacity'
])();
const PARTY_MEMBERS = 9, MAX_MEMBERS = 40;
const id = value => Number(value?.characterId ?? value?.actor?.fetchId?.() ?? value?.fetchId?.() ?? value?.id ?? value);
const markerFor = value => value?.stats?.objective?.fullRoster || value?.fullRoster || value;
const coreIds = value => { const marker = markerFor(value); return marker?.coreMemberIds || marker?.memberIds || []; };
const arrF64 = value => Float64Array.from(Array.isArray(value) ? value : [], v => (v === undefined ? NaN : Number(v)));

const validGroups = marker => {
    const all = marker?.memberIds, core = coreIds(marker);
    return addon.clanRaidExpeditionValidGroups(Array.isArray(all), arrF64(all), Array.isArray(core), Boolean(marker?.coreMemberIds), arrF64(core));
};
const helper = (value, member) => {
    const marker = markerFor(value), memberId = id(member);
    return !!marker?.coreMemberIds && marker.memberIds.includes(memberId) && !marker.coreMemberIds.includes(memberId);
};
const groups = value => {
    const marker = markerFor(value), core = coreIds(marker);
    if (!marker?.coreMemberIds) return Array.isArray(core) ? addon.clanRaidExpeditionGroups(arrF64(core), undefined) : [core];
    return addon.clanRaidExpeditionGroups(arrF64(marker.memberIds), arrF64(core));
};
const partyMembers = (members, value, member) => {
    const marker = markerFor(value);
    if (!marker?.coreMemberIds) return members;
    const memberId = id(member);
    const core = marker.coreMemberIds;
    if (core.includes(memberId)) return members.filter(m => core.includes(id(m)));
    const helpers = marker.memberIds.filter(v => !core.includes(v));
    const at = helpers.indexOf(memberId);
    if (at < 0) return [];
    const start = Math.floor(at / PARTY_MEMBERS) * PARTY_MEMBERS;
    const slice = helpers.slice(start, start + PARTY_MEMBERS);
    return members.filter(m => slice.includes(id(m)));
};
const capacity = value => {
    const marker = markerFor(value), all = marker?.memberIds, core = coreIds(marker);
    return addon.clanRaidExpeditionCapacity(Array.isArray(all), arrF64(all), Array.isArray(core), Boolean(marker?.coreMemberIds), arrF64(core));
};
const memberMarker = value => {
    const state = value?.coldLifeState || value?.session?.coldLifeState || value;
    return state?.stats?.clanPartyObjective?.fullRoster || state?.stats?.partyRequest?.fullRoster;
};
module.exports = { PARTY_MEMBERS, MAX_MEMBERS, id, markerFor, coreIds, helper, groups, validGroups, partyMembers, capacity, memberMarker };
