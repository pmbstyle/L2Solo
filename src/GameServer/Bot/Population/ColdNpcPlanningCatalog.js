const OfferOrder = require('../Economy/OfferOrder');
const OfferQuery = require('../Economy/OfferQuery');
const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botPopNpcCatBuildRows',
    'botPopNpcCatGroupOffers'
]);
const addon = loadNative();
const EMPTY_OFFERS = Object.freeze([]);

function buildRows(options = {}) {
    const fetchForNpc = typeof options.fetchForNpc === 'function' ? options.fetchForNpc : () => [];
    const entries = [];
    for (const [town, npcIds] of Object.entries(options.townNpcSellers || {})) {
        for (const npcSelfId of npcIds || []) {
            for (const entry of fetchForNpc(npcSelfId) || []) {
                entries.push({
                    town: String(town),
                    sourceId: Number(npcSelfId),
                    selfId: Number(entry?.selfId || 0),
                    price: Number(entry?.price || 0)
                });
            }
        }
    }
    const items = (options.items || []).map((item) => ({
        selfId: Number(item?.selfId || 0),
        rank: item?.etc?.rank ? String(item.etc.rank) : 'none',
        slot: Number(item?.etc?.slot || 0)
    }));
    return Object.freeze(addon.botPopNpcCatBuildRows(items, entries).map(Object.freeze));
}

// The cold planner's offers: the NPC rows (none and D-grade gear, buildRows)
// and the board, read from `board()` (the worker's BoardIndex, null while its
// table is not whole). Both in the one order of OfferOrder with the bot's trip.
function createLookup(rows = [], board = () => null) {
    const grouped = addon.botPopNpcCatGroupOffers((rows || []).map((row) => ({
        sourceType: row?.sourceType ? String(row.sourceType) : undefined,
        sourceId: Number(row?.sourceId || 0),
        town: row?.town ? String(row.town) : undefined,
        selfId: Number(row?.selfId || 0),
        price: Number(row?.price || 0)
    })));
    const offersByItem = new Map(grouped.groups.map((g) => [g.selfId, Object.freeze(g.offers.map(Object.freeze))]));
    const offersFor = (target) => offersByItem.get(Number(target?.selfId ?? target)) || EMPTY_OFFERS;
    const bestOffer = (target, state, origin) => OfferQuery.bestSellOffer(null, Number(target?.selfId ?? target),
        { cost: OfferOrder.tripCost(state, { origin }), others: offersFor(target) });
    // A board line at price 0 is no purchase (GearAcquisitionPlanner: usable).
    const findMarketOffer = (target, state, origin) => OfferQuery.bestSellOffer(board(), Number(target?.selfId ?? target), {
        excludeOwner: state?.characterId,
        cost: OfferOrder.tripCost(state, { origin }),
        accept: (offer) => Number(offer.price) > 0,
        others: offersFor(target)
    });
    return Object.freeze({
        itemCount: grouped.itemCount,
        offerCount: grouped.offerCount,
        offersFor,
        bestOffer,
        findMarketOffer,
        plannerOptions: Object.freeze({ findNpcOffer: bestOffer, findMarketOffer })
    });
}

module.exports = { buildRows, createLookup };
