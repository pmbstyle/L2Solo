'use strict';

const loadNative = require('../../NativeAddon').createRequiredLoader([
    'clanRulesExtRaidSupplyMissing',
    'clanRulesExtRaidSupplyValidateQuote',
    'clanRulesExtRaidSupplyClaimDeltas',
    'clanRulesExtRaidSupplyMarkerMeta',
    'clanRulesExtRaidSupplyAdvanceDecision'
]);
const Supply = require('../Bot/Population/RaidSupplyPolicy');
const Errands = require('../Bot/Population/CombinedErrandPolicy');

function reserve(state, objective, target, market, claimed, timestamp = Date.now()) {
    const native = loadNative();
    const roster = objective?.fullRoster;
    const missing = native.clanRulesExtRaidSupplyMissing(
        Boolean(roster), Boolean(target), Number(target?.target), Number(state.inventory?.[target?.selfId]?.amount || 0)
    );
    if (missing == null) return { ok: true, marker: null };
    const cash = Number(Supply.cash(state));
    const quote = market.planPurchase(state, target.selfId, missing, { purpose: 'raid_supply', money: cash, claimed });
    const budget = quote && Number(quote.units) >= missing ? Supply.quoteBudget(quote, missing) : null;
    const err = native.clanRulesExtRaidSupplyValidateQuote(
        Boolean(quote), Number(quote?.units), missing, cash, Number(budget?.cashNeeded), Number(budget?.priceCap)
    );
    if (err) return { ok: false, code: err };
    for (const { key, count } of native.clanRulesExtRaidSupplyClaimDeltas(
        (quote.lines || []).map(({ line, count }) => ({ recordId: String(line.recordId), lineId: String(line.lineId), count: Number(count) }))
    )) claimed.set(key, (claimed.get(key) || 0) + count);
    const meta = native.clanRulesExtRaidSupplyMarkerMeta(String(roster.generation), Number(state.characterId), Number(timestamp));
    return { ok: true, marker: {
        id: meta.id, owner: 'clan', clanId: objective.clanId, goalKey: objective.clanGoalKey,
        generation: roster.generation, expiresAt: meta.expiresAt,
        supply: { selfId: target.selfId, target: target.target, town: quote.town, ...budget }
    } };
}

async function advance(state, life, market, timestamp = Date.now()) {
    const marker = Supply.held(state, timestamp);
    const s = marker?.supply;
    const decision = loadNative().clanRulesExtRaidSupplyAdvanceDecision(
        marker?.owner == null ? undefined : String(marker.owner),
        Boolean(state.stats?.travel), Boolean(state.stats?.marketReturn),
        String(state.activity || ''), Number(s?.target), Number(state.inventory?.[s?.selfId]?.amount || 0), Number(timestamp)
    );
    if (decision.action === 'noop') return state;
    if (decision.action === 'complete') {
        const next = Errands.withPending(state, Errands.pending(state).filter((e) => e.raidPreparationId !== marker.id));
        return await life.upsertState({ ...next, activity: 'party_wait',
            stats: { ...next.stats, raidSupplyPreparation: null },
            timing: { ...next.timing, nextResolveAt: decision.nextResolveAt } }, 'clan_raid_supplied') || state;
    }
    const result = await market.acquire(state, s.selfId, decision.missing, { purpose: 'raid_supply',
        raidPreparationId: marker.id, towns: [s.town], maxPrice: s.priceCap, money: Supply.cash(state) });
    return result.state || state;
}

module.exports = { reserve, advance };
