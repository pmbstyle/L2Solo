'use strict';
// Thin JS facade over Rust `l2-bot-economy-core::price_belief` via `l2-napi`.
const Diagnostics = require('./EconomyDiagnostics');
const Trace = require('../DecisionTrace');
const CombinedErrands = require('../Population/CombinedErrandPolicy');
const Packet = require('./StatsPacket');

const native = require('../../../NativeAddon').createRequiredLoader([
    'botEcoFundSignificant', 'botEcoFundBudgetFor', 'botEcoFundPacketFor',
    'botEcoFundPacketAfterPurchase', 'botEcoFundSpendable', 'botEcoFundPayable', 'botEcoFundOwnBids'
]);

const nonnegative = value => Math.max(0, Number(value) || 0);
let moneyPacketMissing = 0;
let EconomyContext = null;
let raidSupplyPolicy = null;
const raidSupply = () => (raidSupplyPolicy ||= require('../Population/RaidSupplyPolicy'));

const budget = (state = {}, escrow = 0) => nonnegative(state.adena ?? state.inventory?.[57]?.amount) + nonnegative(escrow);
const operatingReserve = (state = {}) => (EconomyContext ||= require('./EconomyContext')).refillReserve(state);
const shortfall = (state = {}, price = 0, reserve = 0, escrow = 0) => Math.max(0, nonnegative(price) + nonnegative(reserve) - budget(state, escrow));
const surplus = (state = {}, price = 0, reserve = 0) => Math.max(0, budget(state) - nonnegative(price) - nonnegative(reserve));

function toNumArray(packet) {
    if (!Array.isArray(packet)) return [];
    for (let i = 0; i < packet.length; i++) {
        if (typeof packet[i] !== 'number') return packet.map(v => (v == null ? NaN : Number(v)));
    }
    return packet;
}

const optNum = v => (v === undefined ? undefined : Number(v));
const toU32 = v => {
    const n = Math.trunc(Number(v) || 0);
    return n >= 0 && n <= 0xffffffff ? n : 0;
};
const toSpendableOptions = opts => ({
    itemId: toU32(opts.itemId),
    r: optNum(opts.r), root: toU32(opts.root), valueHours: optNum(opts.valueHours),
    survivalCost: Number(opts.survivalCost || 0),
    survivalShare: opts.survivalShare == null ? undefined : Number(opts.survivalShare),
    side: optNum(opts.side), free: opts.free === true, wholeWallet: opts.wholeWallet === true,
    upperBound: Boolean(opts.upperBound), quoteScale: optNum(opts.quoteScale), clanPart: optNum(opts.clanPart)
});

function budgetFor(packet, wallet, escrow, r, capture = null, root = 0) {
    const alloc = native().botEcoFundBudgetFor(toNumArray(packet), Number(wallet), Number(escrow), Number(r), toU32(root));
    if (capture) capture.priorityReserve = alloc.priorityReserve;
    return alloc.available;
}

function packetAfterPurchase(packet, spent, funding = {}) {
    const opts = funding || {};
    if (!Packet.hasMoney(packet) || !(spent > 0) || !Number.isFinite(spent)
        || opts.free === true || opts.side !== undefined) return packet;
    return native().botEcoFundPacketAfterPurchase(toNumArray(packet), Number(spent), toSpendableOptions(opts)) ?? packet;
}

function clanCredit(state, own = null) {
    const stats = state?.stats;
    if (stats?.marketErrand?.purpose !== 'clan'
        && !(Array.isArray(stats?.marketErrands) && stats.marketErrands.some(errand => errand?.purpose === 'clan'))) return 0;
    let held = 0;
    for (const errand of CombinedErrands.pending(state)) {
        if (errand.purpose !== 'clan' || own && (own.clanId === undefined || Number(errand.tag?.clanId) === Number(own.clanId))
            && Number(errand.selfId) === Number(own.selfId)) continue;
        held += nonnegative(errand.tag?.clanPart);
    }
    return held;
}

function itemRate(packet, itemId) {
    for (let row = 0, rows = Packet.fundedRows(packet); row < rows; row++) {
        if (Packet.fundedItem(packet, row) === Number(itemId)) return Packet.fundedRatio(packet, row);
    }
    return undefined;
}

function walletInput(s, escrow, opts, raid) {
    const own = opts.ownClanErrand || (opts.free === true && opts.clanPart !== undefined && opts.itemId
        ? { selfId: opts.itemId } : null);
    const packet = s.stats?.money;
    const hasPkt = raid === null && Packet.hasMoney(packet);
    if (raid === null && !hasPkt && Diagnostics.active()) moneyPacketMissing++;
    const opReserve = raid === null && !hasPkt && opts.wholeWallet !== true ? operatingReserve(s) : 0;
    return {
        adena: nonnegative(s.adena ?? s.inventory?.[57]?.amount),
        escrow: nonnegative(escrow),
        clanCredit: clanCredit(s, own),
        operatingReserve: opReserve,
        moneyPacket: hasPkt ? toNumArray(packet) : undefined,
        raidBudget: raid === null ? undefined : Number(raid),
        options: toSpendableOptions(opts)
    };
}

function recordTelemetry(s, escrow, opts, captureOutput, available, reason, priorityReserve) {
    const selected = Trace.detailed(s.characterId);
    const capture = Diagnostics.active() || selected ? captureOutput || (selected ? {} : null) : null;
    if (capture && priorityReserve != null) capture.priorityReserve = priorityReserve;
    if (Diagnostics.active()) Diagnostics.count('funding', available > 0 ? 'allowed' : 'refused', reason);
    if (!selected) return;
    const packet = s.stats?.money;
    Trace.detail({
        owner: Number(s.characterId), phase: 'funding', caller: opts.caller || 'spendable', reason,
        item: Number(opts.itemId), wallet: nonnegative(s.adena ?? s.inventory?.[57]?.amount),
        escrow: nonnegative(escrow), available, budget: available, reserve: Number(Packet.refillReserve(packet)),
        priorityReserve: capture.priorityReserve, moneyPrice: Number(Packet.moneyPrice(packet)),
        valueHours: Number(opts.valueHours), decisionSeq: Number(s.stats?.decisionSeq),
        activityLeaf: Number(s.stats?.activityLeaf), revision: Number(s.simulation?.revision),
        wishKey: s.stats?.wishFocus?.[0]
    });
}

function spendable(state = {}, escrow = 0, options = {}, captureOutput = null) {
    const s = state || {}, opts = options || {}, raid = raidSupply().purchaseBudget(s, opts);
    if (raid !== null) return raid;
    const res = native().botEcoFundSpendable(walletInput(s, escrow, opts, null));
    recordTelemetry(s, escrow, opts, captureOutput, res.available, res.reason, res.priorityReserve);
    return res.available;
}

function payable(state = {}, escrow = 0, options = {}, captureOutput = null, stepBids = 0) {
    const s = state || {}, opts = options || {}, raid = raidSupply().purchaseBudget(s, opts);
    const res = native().botEcoFundPayable(walletInput(s, escrow, opts, raid), Number(stepBids || 0));
    if (raid === null) recordTelemetry(s, escrow, opts, captureOutput, res.spendable, res.reason, res.priorityReserve);
    return res.available;
}

function ownBids(lines) {
    const held = new Map();
    if (!lines) return held;
    const list = Array.isArray(lines) ? lines : [...lines];
    if (!list.length) return held;
    const mapped = list.map(l => ({
        selfId: toU32(l.selfId), storeType: Number(l.storeType),
        custodyPolicy: Number(l.custodyPolicy || 0), count: Number(l.count || 0), price: Number(l.price || 0)
    }));
    for (const entry of native().botEcoFundOwnBids(mapped)) held.set(entry.selfId, entry.amount);
    return held;
}

const STEP_BIDS = 8;
const bidMoney = (own, items) => {
    let money = 0;
    for (const id of items || []) money += own.get(Number(id)) || 0;
    return money;
};
const stepBids = (own, bids) => (own?.size && bids?.length ? bidMoney(own, bids.slice(0, STEP_BIDS)) : 0);

const quoteScale = (estimate, quote) => (Number(estimate) > 0 && Number(quote) > 0 ? Number(estimate) / Number(quote) : 1);
const significant = value => native().botEcoFundSignificant(Number(value));
const survivalTranche = (economy, itemId, quote = null) => ({ cost: economy.kitCost(itemId, quote), share: economy.kitCost(itemId) });

function stockTerms(wish, itemId, survival) {
    const cost = typeof survival === 'object' && survival ? survival.cost : survival;
    const share = typeof survival === 'object' && survival ? survival.share : survival;
    return { itemId, survivalCost: cost, ...(share !== cost ? { survivalShare: share } : {}),
        ...(wish ? { r: significant(wish.ratio), root: Packet.rootId(wish.key) } : {}) };
}
function stockAllowance(state, wish, itemId, survival, scale = 1, extra = null) {
    return spendable(state, 0, { ...stockTerms(wish, itemId, survival), quoteScale: scale, ...extra });
}
function forOpportunity(state, opportunity, escrow = 0) {
    if (!opportunity?.known || !Number.isFinite(opportunity.valueHours) || opportunity.valueHours <= 0
        || !Number.isFinite(opportunity.cashNow) || opportunity.cashNow < 0) return 0;
    return spendable(state, escrow, { r: opportunity.cashNow > 0 ? opportunity.valueHours / opportunity.cashNow : Infinity });
}
function nativeTerms(options = {}, itemId = 0) {
    const terms = { itemId: Math.max(0, Number(itemId) || 0) };
    if (typeof options.raidPreparationId === 'string') terms.raidPreparationId = options.raidPreparationId;
    if (Number.isFinite(Number(options.r)) || options.r === Infinity) terms.r = Number(options.r);
    if (Number.isSafeInteger(options.root) && options.root > 0) terms.root = options.root;
    if (options.valueHours !== undefined && Number.isFinite(Number(options.valueHours))) terms.valueHours = Math.max(0, Number(options.valueHours));
    if (options.survivalCost !== undefined && Number.isFinite(Number(options.survivalCost))) terms.survivalCost = Math.max(0, Number(options.survivalCost));
    if (options.survivalShare !== undefined && Number.isFinite(Number(options.survivalShare))) terms.survivalShare = Math.max(0, Number(options.survivalShare));
    if (options.side !== undefined && Number.isFinite(Number(options.side))) terms.side = Math.max(0, Number(options.side));
    if (options.free === true) terms.free = true;
    if (options.wholeWallet === true) terms.wholeWallet = true;
    if (options.quoteScale !== undefined && Number.isFinite(Number(options.quoteScale)) && Number(options.quoteScale) > 0) terms.quoteScale = Number(options.quoteScale);
    if (options.clanPart !== undefined && Number.isFinite(Number(options.clanPart)) && Number(options.clanPart) >= 0) terms.clanPart = Number(options.clanPart);
    return terms;
}
const companionTerms = itemId => nativeTerms({ r: Infinity }, itemId);
const rootRatio = wish => (wish?.funded && Number(wish.ratio) > 0 ? significant(Number(wish.ratio)) : 0);
const leafRatio = (leaf, wish) => (leaf?.r > 0 ? leaf.r : rootRatio(wish));
function stampRatio(leaf, wish) {
    const r = leafRatio(leaf, wish);
    if (r > 0) leaf.r = r;
    return leaf;
}
function goalTerms(goal, itemId = goal?.target?.itemId) {
    if (goal?.plan?.weaponBridge === true) return { itemId, wholeWallet: true };
    return goal?.plan?.valueRate === undefined ? { itemId }
        : { r: goal.plan.valueRate, ...(goal.plan.wishKey ? { root: Packet.rootId(goal.plan.wishKey) } : {}) };
}
const intentTerms = intent => ({ r: intent.valueRate, root: Packet.rootId(intent.key) });

const PACKET_ROWS = Packet.MONEY_ROWS;
const packetRowWishes = funded => (funded.length <= PACKET_ROWS ? funded : funded.slice(0, PACKET_ROWS - 1));
const toWish = (w, funded) => ({
    key: w.key ? String(w.key) : '', itemId: toU32(w.object?.itemId),
    supported: true, resolved: true, funded, ratio: Number(w.ratio || 0),
    price: Number(w.price || 0), reserved: Number(w.reserved || 0)
});
function packetFor(network, hour, reserve) {
    const queue = [];
    for (const wish of network.queue) {
        if (wish.supported === false || wish.resolved === false) continue;
        if (!wish.funded) break;
        queue.push(toWish(wish, true));
    }
    return native().botEcoFundPacketFor({
        networkMoneyPrice: Number(network.moneyPrice),
        gap: network.gap ? toWish(network.gap, false) : undefined,
        queue, hourAdena: Number(hour), reserve: Number(reserve)
    });
}

module.exports = { itemRate, budget, operatingReserve, shortfall, surplus, spendable, payable, ownBids, STEP_BIDS, stepBids, clanCredit, stockAllowance, survivalTranche, quoteScale, forOpportunity, nativeTerms, companionTerms, budgetFor, packetAfterPurchase, packetFor, packetRowWishes, PACKET_ROWS, significant, rootRatio, leafRatio, stampRatio, goalTerms, intentTerms, stockTerms,
    summary: () => Diagnostics.active() ? ({ moneyPacketMissing }) : ({ enabled: false }), resetCounters: () => { moneyPacketMissing = 0; } };
