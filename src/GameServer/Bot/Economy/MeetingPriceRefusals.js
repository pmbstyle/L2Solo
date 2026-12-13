'use strict';

// A buyer's fresh bilateral check can reject a specific advertised sale.
// (A buy ad its own payer refuses is withdrawn by the meeting instead.)
// Remember the exact buyer, quote and quantity while its
// authority and sources hold, or while a dominating backed outside option
// and its route remain valid. This is selection advice, not consent.
const refused = new Map(), byBuyer = new Map(), byBuyerItem = new Map(), LIMIT = 1024;
const scopeGroups = new WeakMap();
const bump = (map, key, delta) => {
    const next = (map.get(key) || 0) + delta;
    if (next > 0) map.set(key, next);
    else map.delete(key);
};
function setRefused(key, buyerId, itemId, entry) {
    deleteRefused(key);
    refused.set(key, { ...entry, buyerId, itemId });
    bump(byBuyer, buyerId, 1);
    bump(byBuyerItem, `${buyerId}:${itemId}`, 1);
    if (refused.size > LIMIT) deleteRefused(refused.keys().next().value);
}
function deleteRefused(key) {
    const existing = refused.get(key);
    if (!existing) return;
    refused.delete(key);
    bump(byBuyer, existing.buyerId, -1);
    bump(byBuyerItem, `${existing.buyerId}:${existing.itemId}`, -1);
}
function hasAnyFor(buyer) {
    return !!(refused.size && buyer && byBuyer.has(Number(buyer.characterId)));
}
function hasFor(buyer, selfId) {
    return !!(refused.size && buyer && byBuyerItem.has(`${Number(buyer.characterId)}:${Number(selfId)}`));
}
const authority = state => [state?.phase, Number(state?.simulation?.revision ?? -1),
    Number(state?.lastHotAt || state?.simulation?.lastHotAt || 0), Number(state?.updatedAt || 0)].join(':');
const keyOf = (owner, record, item, enchant, units) => `${owner}:${record}:${item}:${enchant}:${units}`;
const fingerprint = value => require('node:crypto').createHash('sha256').update(JSON.stringify(value)).digest('hex').slice(0, 24);

// A dominance proof only depends on the actual reserved offers it consumed.
// Other quotations of the same item do not make those offers disappear.
function witnessCurrent(board, offers, purchase) {
    if (!Array.isArray(offers) || offers.length > 5) return false;
    const seen = new Set();
    return offers.every(row => {
        if (!Array.isArray(row) || row.length !== 5 || !row.every(n => Number.isSafeInteger(n) && n > 0)) return false;
        const [recordId, lineId, revision, count, price] = row;
        if (seen.has(lineId)) return false;
        seen.add(lineId);
        return !!board.records.get(recordId)?.find(line => line.lineId === lineId && line.revision === revision
            && line.storeType === 1 && line.custodyPolicy !== 1 && line.selfId === purchase.selfId
            && Number(line.enchant || 0) === Number(purchase.enchant || 0) && line.price === price && line.count >= count
            && line.available !== false && line.executable !== false);
    });
}

// Admission revisions are local to each board mirror. Hash the same public
// category fingerprints instead, so evidence can cross to the main thread.
function admissionFingerprint(board, scope) {
    if (scope == null) return null;
    const match = /^recipe-production:([0-9])$/.exec(String(scope));
    if (!match) return null;
    const level = Number(match[1]);
    let levels = scopeGroups.get(board);
    if (!levels) { levels = new Map(); scopeGroups.set(board, levels); }
    if (!levels.has(level)) {
        const groups = new Set();
        if (level) {
            const index = invoke('GameServer/Bot/Population/ColdOccupationSources').recipeIndex(board);
            const counters = invoke('GameServer/Bot/Economy/MarketCounters');
            for (const recipe of index.catalog.rows) if (recipe.level <= level && index.accept(recipe))
                groups.add(counters.counterOf(recipe.productId));
        }
        levels.set(level, [...groups].sort());
    }
    const production = invoke('GameServer/Bot/Economy/ProductionPolicy');
    const inputs = [scope, production.buyersDisabled(), production.shotsDisabled(),
        ...levels.get(level).map(group => [group, board.groupFingerprint(group)])];
    return fingerprint(inputs);
}

// Build the retained check outside a preparation's generator/catch scope.
// A callback created there also keeps its input, error and economic graph
// alive. Only the bounded proof and these shared source readers may survive.
function sourceCheck(board, evidence, { meetingRevisionOf, workshopDigest }) {
    const item = { selfId: Number(evidence.purchase.selfId), enchant: Number(evidence.purchase.enchant || 0) };
    const scopes = [...evidence.scopes], items = evidence.items ? [...evidence.items] : null;
    const offers = evidence.offers?.map(row => [...row]);
    const source = evidence.source, npcAllowed = evidence.npcAllowed;
    const fundingDominance = evidence.fundingDominance === true;
    const admissionScope = evidence.admissionScope, admission = evidence.admission ?? null;
    return () => (offers !== undefined
        ? fundingDominance && scopes.length === 0 && witnessCurrent(board, offers, item)
        : fingerprint(items
            ? [items.map(id => [id, board.itemFingerprint(id)]),
                scopes.map(scope => [scope, meetingRevisionOf(scope), workshopDigest(scope)])]
            : scopes.map(scope => [scope, board.groupFingerprint(scope),
                meetingRevisionOf(scope), workshopDigest(scope)])) === source)
        && invoke('GameServer/Bot/Economy/ProductionPolicy').allowsNpcShot(item.selfId) === npcAllowed
        && admissionFingerprint(board, admissionScope) === admission;
}

function stableRoute(state) {
    // The buyer's whole route frame (its activity, point, scroll count), not only what its route rows read.
    return JSON.stringify([state?.phase, JSON.stringify(invoke('GameServer/Bot/Economy/EconomicTrip').frame(state)), state?.stats?.tradeMeeting || null]);
}
const routeFingerprint = state => fingerprint(stableRoute(state)).slice(0, 16);
function remember(state, board, request, purchase, sourcesCurrent, { minimumFree, fundingDominance = false } = {}) {
    if (!state || !board || !purchase || typeof sourcesCurrent !== 'function') return;
    const payer = Number(request.actorA) === Number(state.characterId) ? 0 : 1;
    const lines = request.lines.filter(line => line.payer === payer && line.selfId === purchase.selfId
        && Number(line.enchant || 0) === Number(purchase.enchant || 0));
    if (!lines.length || lines.some(line => line.adId !== lines[0].adId || line.adRevision !== lines[0].adRevision)) return;
    const buyerId = Number(state.characterId), sellerId = Number(payer === 0 ? request.actorB : request.actorA);
    const quote = board.records.get(Number(lines[0].adId))?.find(line =>
        line.storeType === 1 && line.ownerId === sellerId && line.custodyPolicy === 1 && line.selfId === purchase.selfId
        && Number(line.enchant || 0) === Number(purchase.enchant || 0)
        && line.revision === lines[0].adRevision && lines.every(part => part.price === line.price));
    if (!quote) return;
    const key = keyOf(buyerId, quote.recordId, quote.selfId, quote.enchant || 0, purchase.units);
    const stable = (fundingDominance === true || Number.isFinite(minimumFree) && minimumFree >= 0) && state.phase === 'cold'
        ? { minimumFree: fundingDominance === true ? null : minimumFree, route: stableRoute(state) } : null;
    setRefused(key, buyerId, Number(quote.selfId), { authority: authority(state), stable, revision: quote.revision, price: quote.price, sourcesCurrent });
}

function rejects(line, units, buyer) {
    if (!buyer || !Number.isSafeInteger(units) || units < 1 || !(Number(buyer.characterId) > 0)
        || line.storeType !== 1 || Number(line.ownerId) === Number(buyer.characterId)) return false;
    const key = keyOf(Number(buyer.characterId), line.recordId, line.selfId, line.enchant || 0, units);
    const saved = refused.get(key);
    if (!saved) return false;
    const ownerCurrent = saved.stable ? stableRoute(buyer) === saved.stable.route
        && (saved.stable.minimumFree === null
            || invoke('GameServer/Bot/Economy/PurchaseFunding').spendable(buyer, 0, { free: true }) >= saved.stable.minimumFree)
        : saved.authority === authority(buyer);
    if (!ownerCurrent || saved.revision !== line.revision || saved.price !== line.price
        || !saved.sourcesCurrent(buyer)) { deleteRefused(key); return false; }
    return true;
}
const REFUSAL_TTL_MS = 60000;
// A buyer's need or funding refusal of a seller's conditional ad: skip the
// exact (buyer, record, item, enchant, units) quote until the quote, board,
// buyer wallet/stock, route, or bounded TTL changes.
function rememberRefusal(state, board, request, purchase, reason, { ttlMs = REFUSAL_TTL_MS } = {}) {
    if (!state || state.phase !== 'cold' || !board || !purchase) return;
    const selfId = Number(purchase.selfId);
    if (!(selfId > 0)) return;
    const savedAdena = Number(state.adena || 0);
    const savedHeld = Number(state.inventory?.[selfId]?.amount || 0);
    const expiresAt = Date.now() + ttlMs;
    const current = currentBuyer => Date.now() < expiresAt
        && (reason === 'trade_meeting_funding'
            ? Number(currentBuyer?.adena || 0) <= savedAdena
            : Number(currentBuyer?.adena || 0) === savedAdena
                && Number(currentBuyer?.inventory?.[selfId]?.amount || 0) === savedHeld);
    remember(state, board, request, purchase, current, { fundingDominance: true });
}
function clear() { refused.clear(); byBuyer.clear(); byBuyerItem.clear(); }
module.exports = { remember, rememberRefusal, rejects, hasFor, hasAnyFor, stableRoute, routeFingerprint, clear, sourceCheck, admissionFingerprint, fingerprint, witnessCurrent };
