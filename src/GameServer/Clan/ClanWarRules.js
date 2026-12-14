'use strict';

const addon = require('../../NativeAddon').createRequiredLoader([
    'clanRulesExtWarConstants',
    'clanRulesExtWarDeclaration',
    'clanRulesExtWarCanWage'
])();
const C = addon.clanRulesExtWarConstants();
const packClan = (clan) => clan ? {
    id: clan.id == null ? undefined : Number(clan.id),
    level: Number(clan.level),
    members: Number(clan.members),
    allyId: Number(clan.allyId),
    dissolvingExpiryTime: Number(clan.dissolvingExpiryTime)
} : undefined;
const id = (value) => Number.isSafeInteger(value) && value > 0;
const key = (from, to) => `${from}:${to}`;
const pairKey = (a, b) => `${Math.min(a, b)}:${Math.max(a, b)}`;
function relation(outgoing, incoming) {
    const sent = outgoing?.active === 1, received = incoming?.active === 1;
    return {
        outgoing: sent, incoming: received, mutual: sent && received,
        revision: Math.max(outgoing?.revision || 0, incoming?.revision || 0),
        status: sent && received ? 'mutual' : sent ? 'outgoing' : received ? 'incoming' : 'neutral'
    };
}
const declaration = (clan, target, outgoingCount = 0, { manual = false, replying = false } = {}) =>
    addon.clanRulesExtWarDeclaration(packClan(clan), packClan(target), Number(outgoingCount), Boolean(manual), Boolean(replying)) ?? null;
const canWage = (clan, members) => addon.clanRulesExtWarCanWage(packClan(clan), Number(members));

module.exports = {
    MIN_LEVEL: C.minLevel, MIN_MEMBERS: C.minMembers, MAX_DECLARATIONS: C.maxDeclarations,
    CLAN_WAR_PRIVILEGE: C.clanWarPrivilege, id, key, pairKey, relation, declaration, canWage
};
