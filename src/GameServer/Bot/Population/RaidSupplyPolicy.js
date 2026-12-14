'use strict';

const Funding = require('../Economy/PurchaseFunding');
const OfferQuery = require('../Economy/OfferQuery');
const OfferOrder = require('../Economy/OfferOrder');
const { isMainThread } = require('node:worker_threads');

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botRaidSupplyActiveExpiry', 'botRaidSupplyHeldActive', 'botRaidSupplyWaitForSiege',
    'botRaidSupplyNonNegativeCost', 'botRaidSupplyQuoteBudget', 'botRaidSupplyPlanRow',
    'botRaidSupplyFinalizeRow', 'botRaidSupplyPurchaseBudget'
])();

let marketSource = null;
const strictNum = v => (typeof v === 'number' ? v : Number.NaN);
const parseTs = v => (typeof v === 'number' ? v : typeof v === 'string' && v.trim() !== '' ? Number(v) : Number.NaN);

function packPurchase(purchase) {
    return {
        hasPurchase: Boolean(purchase),
        units: Number(purchase?.units),
        npc: Number(purchase?.npc),
        npcPrice: Number(purchase?.npcPrice),
        linePrices: Array.from(purchase?.lines || [], e => Number(e?.price)),
        cost: Number(purchase?.cost),
        hasCost: purchase?.cost != null,
        landed: Number(purchase?.landed),
        hasLanded: purchase?.landed != null,
        tripField: parseTs(purchase?.trip),
        hasTripField: purchase?.trip !== undefined
    };
}

// Main reads the live book; the simulation thread supplies its existing mirror.
// Never replace absent physical supply with a valuation or an NPC list price.
function market() {
    if (marketSource) return marketSource();
    if (!isMainThread) return null;
    const offers = invoke('GameServer/Bot/Economy/MarketOpportunity');
    return { board: invoke('GameServer/AfkTrade/AfkTradeService').boardIndex(),
        npcOffersFor: id => [...offers.npcOffersAll(id), ...offers.fixedStoreOffers(id)],
        findSpot: id => invoke('GameServer/Bot/AI/SpotService').findById(id) };
}

// The board's sell lines, crafters' conditional ads included (graded shots sell to
// bots only from crafters); the purchase admits each line for its buyer (planPurchase).
function quote(state, selfId, amount, { timestamp = Date.now(), money = Infinity, claimed = new Map(), sources = market() } = {}) {
    if (!sources) return null;
    const trip = sources.tripFrom?.(state, timestamp)
        || OfferOrder.purchaseTrip(state, sources.findSpot || (() => null), timestamp);
    return OfferQuery.cheapestTown(sources.board, selfId, { amount, money, claimed, requireRepeatable: true,
        moneyForTown: town => {
            const fare = addon.botRaidSupplyNonNegativeCost(Number(trip(town)));
            return fare === Infinity ? 0 : Math.max(0, addon.botRaidSupplyNonNegativeCost(Number(money)) - fare);
        },
        excludeOwner: state?.characterId, npcOffers: sources.npcOffersFor?.(selfId) || [], cost: trip,
        accept: line => ['shop', 'sell_ad'].includes(line.kind) });
}

// Public stock is not reserved during a trip. The same quote already carries
// its town's repeatable price and route, so no extra market/route read is needed.
function quoteBudget(purchase, amount, trip) {
    return addon.botRaidSupplyQuoteBudget({
        ...packPurchase(purchase),
        amount: Number(amount),
        argTrip: trip === undefined ? undefined : Number(trip)
    });
}

function held(state, now = Date.now()) {
    const value = state?.stats?.raidSupplyPreparation;
    if (!value?.id) return null;
    const isClan = value.owner === 'clan';
    const objective = isClan ? state.stats?.clanPartyObjective : null;
    const roster = objective?.fullRoster;
    return addon.botRaidSupplyHeldActive(
        true, isClan, Number(value.clanId), Number(state.clanId ?? state.stats?.clanId),
        objective?.clanGoalKey === value.goalKey, roster?.generation === value.generation,
        Boolean(roster?.memberIds?.includes(Number(state.characterId))),
        parseTs(value.expiresAt), strictNum(now)
    ) ? value : null;
}

function siege(state, now = Date.now()) {
    const value = state?.stats?.siegeSupplyPreparation;
    if (!value?.id) return null;
    return addon.botRaidSupplyActiveExpiry(true, parseTs(value.expiresAt), strictNum(now)) ? value : null;
}

function occupation(state, now = Date.now()) {
    return siege(state, now) || held(state, now);
}

function waitForSiegeSupplies(state, now) {
    const assignment = siege(state, now);
    if (!assignment) return null;
    const nextResolveAt = addon.botRaidSupplyWaitForSiege(parseTs(assignment.expiresAt), String(state.activity || ''), Number(state.vitals?.hp));
    if (nextResolveAt === null || nextResolveAt === undefined) return null;
    return { patch: {}, events: [], materialize: { exp: 0, sp: 0, adena: 0, items: [] },
        nextResolveAt, eventWait: 'siege_supply_preparing',
        debug: { reason: 'siege_supply_preparing', fights: 0, wins: 0 } };
}

function cash(state) { return Funding.spendable(state || {}, 0, { upperBound: true }); }

function supplies(members, shotPlans, timestamp = Date.now()) {
    const Shots = invoke('GameServer/Inventory/ShotStock');
    const claimed = new Map(), sources = market();
    return shotPlans.map(plan => {
        const state = members.find(s => s.characterId === plan.id);
        const shot = Shots.planForState(state);
        const planned = addon.botRaidSupplyPlanRow(Number(plan.required), Number(plan.stock), Number(Shots.beginnerAmount(state, shot)));
        const purchase = planned.needsQuote ? quote(state, plan.selfId, planned.missing, { timestamp, claimed, sources }) : null;
        for (const { line, count } of purchase?.lines || []) {
            const key = `${line.recordId}:${line.lineId}`;
            claimed.set(key, (claimed.get(key) || 0) + count);
        }
        const fin = addon.botRaidSupplyFinalizeRow({ ...packPurchase(purchase), missing: planned.missing, cash: Number(cash(state)) });
        return { id: plan.id, selfId: plan.selfId, target: planned.target, missing: planned.missing, ...fin };
    });
}

// This is an explicit, expiring purchase authority, not another wallet.
// Native writers re-read the current bag, reserve and wallet on every debit.
function purchaseBudget(state, terms, now = Date.now()) {
    if (!terms?.raidPreparationId) return null;
    const prep = held(state, now), supply = prep?.supply;
    if (prep?.id !== terms.raidPreparationId || Number(supply?.selfId) !== Number(terms.itemId)) return 0;
    return addon.botRaidSupplyPurchaseBudget(
        true, true, Number(supply.target), Number(state.inventory?.[supply.selfId]?.amount),
        Number(supply.priceCap), Number(Funding.budget(state)),
        Number(Funding.clanCredit(state)), Number(Funding.operatingReserve(state))
    );
}

module.exports = { held, siege, occupation, waitForSiegeSupplies, cash, quote, quoteBudget, supplies, purchaseBudget,
    useMarket: source => { marketSource = source; } };
