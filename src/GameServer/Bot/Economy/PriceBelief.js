'use strict';
// Thin JS facade over Rust `l2-bot-economy-core::price_belief` via `l2-napi`.
const TendencyRoll = require('../AI/TendencyRoll');
const { SELL, BUY } = require('../../AfkTrade/BoardIndex');
const MarketCounters = invoke('GameServer/Bot/Economy/MarketCounters');
const PriceLearning = invoke('GameServer/Bot/Economy/PriceLearning');
const Diagnostics = require('./EconomyDiagnostics');

const native = require('../../../NativeAddon').createRequiredLoader([
    'NativePriceBeliefCache', 'botEcoBeliefSigma', 'botEcoBeliefLearn',
    'botEcoBeliefLineObservations', 'botEcoBeliefDemandValue'
]);

const S0 = 0.6;
const K_MAX = 60;
const errorOf = PriceLearning.errorOf;
let beliefCache = null;
const getCache = () => (beliefCache ||= new (native().NativePriceBeliefCache)());
const optNum = v => (v == null ? undefined : Number(v));

const sigma = belief => native().botEcoBeliefSigma(Number(belief.K));

function demandValue(selfId, context = {}) {
    const source = context?.derivedDemandValue;
    const prepared = typeof source === 'function' ? source(Number(selfId))
        : source instanceof Map ? source.get(Number(selfId)) : source;
    const isObj = prepared !== null && typeof prepared === 'object';
    const input = isObj || prepared !== undefined ? {
        known: isObj ? prepared.known === true : context?.derivedDemandSupported === true,
        supported: isObj ? prepared.supported !== false : true,
        value: Number(isObj ? prepared.value : prepared),
        ownerId: isObj && prepared.ownerId !== undefined ? Number(prepared.ownerId) : undefined
    } : undefined;
    const charId = context?.characterId === undefined ? undefined : Number(context.characterId);
    return native().botEcoBeliefDemandValue(input, charId) ?? null;
}

function prior(selfId, ctx) {
    const id = Number(selfId);
    const deals = MarketCounters.itemPriceEvidence(id);
    const ask = ctx.board?.first(id, SELL, { excludeOwner: ctx.characterId, enchant: 0 });
    const bid = ctx.board?.first(id, BUY, { excludeOwner: ctx.characterId, enchant: 0 });
    const first = MarketCounters.firstPrice(id, ctx.timestamp);
    const index = MarketCounters.indexOf(MarketCounters.counterOf(id));
    const demand = demandValue(id, ctx);
    const lookup = getCache().mixture(id, {
        dealsLogMedian: deals.logMedian ?? undefined, dealsCount: Number(deals.deals),
        askPrice: ask?.price > 0 ? Number(ask.price) : 0, bidPrice: bid?.price > 0 ? Number(bid.price) : 0,
        firstPrice: optNum(first), counterIndex: optNum(index), demandValue: optNum(demand)
    });
    if (Diagnostics.active()) Diagnostics.count('price_mixture', lookup.cacheHit ? 'hit' : 'build',
        lookup.cacheHit ? 'same_sources' : 'sources_changed');
    if (!lookup.known) return null;
    const counter = MarketCounters.counterOf(id);
    const enabled = ctx.knowledgeEnabled ?? PriceLearning.knowledgeEnabled();
    const experience = Math.max(0, Number(ctx.marketTrades?.[counter]) || 0);
    const bias = enabled
        ? (2 * TendencyRoll.roll('n45e', ctx.characterId, id) - 1) * errorOf(ctx.understanding, experience, counter)
        : 0;
    return { selfId: id, mu: lookup.mu + Math.log1p(bias), K: lookup.k, bias };
}

function learn(belief, observations) {
    const list = Array.isArray(observations) ? observations : [...observations];
    if (!list.length) return false;
    const flat = new Float64Array(list.length * 2);
    for (let i = 0; i < list.length; i++) {
        flat[i * 2] = typeof list[i][0] === 'number' ? list[i][0] : NaN;
        flat[i * 2 + 1] = Number(list[i][1]);
    }
    const res = native().botEcoBeliefLearn(Number(belief.mu), Number(belief.K), flat);
    if (!res.updated) return false;
    belief.mu = res.mu;
    belief.K = res.k;
    return true;
}

function lineObservations(line, belief, ctx) {
    const prev = line.pricing;
    const counter = MarketCounters.counter(MarketCounters.counterOf(line.selfId), ctx.timestamp);
    return native().botEcoBeliefLineObservations({
        storeType: Number(line.storeType) || 0, fills: Number(line.fills || 0),
        seenFills: Number(prev.seenFills || 0), seenCounter: Number(prev.seenCounter),
        price: Number(prev.price), counterDeals: Number(counter.deals), visit: Boolean(ctx.visit)
    }, Number(belief.mu), Number(belief.K)).map(r => [r.value, r.weight]);
}

const resetCaches = () => { if (beliefCache) beliefCache.clear(); };

module.exports = { S0, K_MAX, sigma, errorOf, prior, learn, lineObservations, demandValue, resetCaches };
