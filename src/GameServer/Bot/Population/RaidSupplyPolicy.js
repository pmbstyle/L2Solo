'use strict';

const Funding = require('../Economy/PurchaseFunding');
const OfferQuery = require('../Economy/OfferQuery');
const OfferOrder = require('../Economy/OfferOrder');
const { isMainThread } = require('node:worker_threads');
let marketSource = null;

function finiteNonNegative(value) {
    const num = Number(value);
    return Number.isFinite(num) && num > 0 ? num : 0;
}

function nonNegativeCost(value) {
    const num = Number(value);
    return Number.isNaN(num) || num <= 0 ? 0 : num;
}

function finiteTimestamp(value) {
    if (typeof value === 'number') return Number.isFinite(value) ? value : NaN;
    if (typeof value === 'string' && value.trim() !== '') {
        const num = Number(value);
        return Number.isFinite(num) ? num : NaN;
    }
    return NaN;
}

function activeExpiry(value, now) {
    if (!value?.id || typeof now !== 'number' || !Number.isFinite(now)) return false;
    const expiresAt = finiteTimestamp(value.expiresAt);
    return Number.isFinite(expiresAt) && expiresAt > now;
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
            const fare = nonNegativeCost(trip(town));
            return fare === Infinity ? 0 : Math.max(0, nonNegativeCost(money) - fare);
        },
        excludeOwner: state?.characterId, npcOffers: sources.npcOffersFor?.(selfId) || [], cost: trip,
        accept: line => ['shop', 'sell_ad'].includes(line.kind) });
}

// Public stock is not reserved during a trip. The same quote already carries
// its town's repeatable price and route, so no extra market/route read is needed.
function quoteBudget(purchase, amount, trip) {
    const reservePrice = finiteNonNegative(purchase?.npcPrice);
    const units = nonNegativeCost(amount);
    const baseCost = nonNegativeCost(purchase?.cost);
    let rawTrip = trip;
    if (rawTrip === undefined) {
        const ownTrip = typeof purchase?.trip === 'number' ? purchase.trip
            : typeof purchase?.trip === 'string' && purchase.trip.trim() !== '' ? Number(purchase.trip) : NaN;
        if (!Number.isNaN(ownTrip)) rawTrip = ownTrip;
        else if (Number(purchase?.landed) === Infinity) rawTrip = Infinity;
        else if (purchase?.landed != null && purchase?.cost != null) {
            const landed = Number(purchase.landed), cost = Number(purchase.cost);
            rawTrip = Number.isFinite(landed) && Number.isFinite(cost) ? landed - Math.max(0, cost) : 0;
        }
    }
    const tripCost = nonNegativeCost(rawTrip);
    const reserveCost = units > 0 && reservePrice > 0 ? units * reservePrice : 0;
    return { priceCap: Math.max(OfferQuery.topPrice(purchase), reservePrice),
        cashNeeded: Math.max(baseCost, reserveCost) + tripCost };
}

function held(state, now = Date.now()) {
    const value = state?.stats?.raidSupplyPreparation;
    if (value?.owner === 'clan') {
        const objective = state.stats?.clanPartyObjective, roster = objective?.fullRoster;
        if (Number(value.clanId) !== Number(state.clanId ?? state.stats?.clanId)
            || objective?.clanGoalKey !== value.goalKey || roster?.generation !== value.generation
            || !roster?.memberIds?.includes(Number(state.characterId))) return null;
    }
    return activeExpiry(value, now) ? value : null;
}

function siege(state, now = Date.now()) {
    const value = state?.stats?.siegeSupplyPreparation;
    return activeExpiry(value, now) ? value : null;
}

function occupation(state, now = Date.now()) {
    return siege(state, now) || held(state, now);
}

function waitForSiegeSupplies(state, now) {
    const assignment = siege(state, now);
    if (!assignment || ['traveling', 'dead'].includes(state.activity) || !(state.vitals?.hp > 0)) return null;
    return { patch: {}, events: [], materialize: { exp: 0, sp: 0, adena: 0, items: [] },
        nextResolveAt: Number(assignment.expiresAt), eventWait: 'siege_supply_preparing',
        debug: { reason: 'siege_supply_preparing', fights: 0, wins: 0 } };
}

function cash(state) { return Funding.spendable(state || {}, 0, { upperBound: true }); }

function supplies(members, shotPlans, timestamp = Date.now()) {
    const Shots = invoke('GameServer/Inventory/ShotStock');
    const claimed = new Map(), sources = market();
    return shotPlans.map(plan => {
        const state = members.find(s => s.characterId === plan.id);
        const shot = Shots.planForState(state);
        const required = nonNegativeCost(plan.required);
        const stock = finiteNonNegative(plan.stock);
        const target = Math.max(0, required - finiteNonNegative(Shots.beginnerAmount(state, shot)));
        const missing = Math.max(0, required - stock);
        const purchase = missing > 0 && Number.isFinite(missing)
            ? quote(state, plan.selfId, missing, { timestamp, claimed, sources }) : null;
        for (const { line, count } of purchase?.lines || []) {
            const key = `${line.recordId}:${line.lineId}`;
            claimed.set(key, (claimed.get(key) || 0) + count);
        }
        return { id: plan.id, selfId: plan.selfId, target, missing,
            available: finiteNonNegative(purchase?.units), price: OfferQuery.topPrice(purchase), cost: nonNegativeCost(purchase?.landed),
            reserveCost: purchase ? quoteBudget(purchase, missing).cashNeeded : 0,
            cash: finiteNonNegative(cash(state)) };
    });
}

// This is an explicit, expiring purchase authority, not another wallet.
// Native writers re-read the current bag, reserve and wallet on every debit.
function purchaseBudget(state, terms, now = Date.now()) {
    if (!terms?.raidPreparationId) return null;
    const prep = held(state, now), supply = prep?.supply;
    if (prep?.id !== terms.raidPreparationId || Number(supply?.selfId) !== Number(terms.itemId)) return 0;
    const target = finiteNonNegative(supply.target);
    const heldAmount = nonNegativeCost(state.inventory?.[supply.selfId]?.amount);
    const missing = Math.max(0, target - heldAmount);
    const priceCap = finiteNonNegative(supply.priceCap);
    const spendable = Math.max(0, finiteNonNegative(Funding.budget(state))
        - nonNegativeCost(Funding.clanCredit(state)) - nonNegativeCost(Funding.operatingReserve(state)));
    return Math.min(spendable, missing * priceCap);
}

module.exports = { held, siege, occupation, waitForSiegeSupplies, cash, quote, quoteBudget, supplies, purchaseBudget,
    useMarket: source => { marketSource = source; } };
