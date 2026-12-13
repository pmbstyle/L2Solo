'use strict';

const R = require('./Rules');
const { isBotAccount } = require('../../AfkTrade/BoardRules');
const MAX = 2147483647;

// A clan tends to stay together. Individuals distribute votes across seals,
// freeing up votes for Strife once their faction has a seal to retain.
function roll(id, cycle) {
    let n = Math.imul(id, 0x9e3779b1) ^ Math.imul(cycle, 0x85ebca6b);
    n = Math.imul(n ^ (n >>> 16), 0x7feb352d);
    return ((n ^ (n >>> 15)) >>> 0) % 100;
}

function registration(state, cfg, bot) {
    const { id, clanId, count } = bot;
    const rank = invoke('GameServer/ClassProgression').lineage(bot.classId).length - 1;
    if (rank < 1) return null;
    const castle = !!clanId && require('./Dialog').castle(clanId);
    const certificate = count(6388) > 0;
    const canPay = rank < 2 || !cfg.castleRules || certificate || count(57) >= cfg.fee * 3;
    const leader = state.players[bot.leader]?.side;
    const prefersDawn = leader ? leader === R.DAWN : certificate || roll(clanId || id, state.cycle) < 50;
    const side = castle || canPay && prefersDawn ? R.DAWN : R.DUSK;
    const vote = roll(id, state.cycle + 17);
    const avarice = state.owners[R.AVARICE] === side ? 18 : 41;
    const gnosis = state.owners[R.GNOSIS] === side ? 18 : 41;
    const seal = vote < avarice ? R.AVARICE : vote < avarice + gnosis ? R.GNOSIS : R.STRIFE;
    return { side, seal, rank, castle, certificate };
}

function fitsInventory(bot, offer) {
    if (bot.slots == null || !offer?.give?.length) return true;
    const capacity = bot.capacity ?? 80;
    const takeById = new Map();
    for (const [id, n] of offer.take || []) takeById.set(id, (takeById.get(id) || 0) + n);
    let freed = 0;
    for (const [id, n] of takeById) {
        if (n > 0 && bot.count(id) > 0 && n >= bot.count(id)) freed++;
    }
    let added = 0;
    for (const [id] of offer.give) {
        if (!bot.count(id)) added++;
    }
    return !added || bot.slots - freed + added <= capacity;
}

// Plan against a private participant copy. A stale, busy or full bot can
// decline without changing its vote or credit in the shared transaction.
function order(state, cfg, bot, now) {
    if (!cfg.botParticipation || !cfg.enabled || !isBotAccount(bot.account)) return;
    const { id, count } = bot;
    const saved = state.players[id];
    if (state.period === R.COMPETE && saved?.side && !R.stones.some(id => count(id))) return;
    const draft = { period: state.period, winner: state.winner, players: { [id]: { ...saved } } };
    const take = [];
    let side = saved?.side;
    if (state.period === R.COMPETE) {
        if (!side) {
            const choice = registration(state, cfg, bot);
            if (!choice) return;
            side = choice.side;
            take.push(...R.join(draft, cfg, id, side, choice.seal, choice).take);
        }
        const participant = draft.players[id];
        for (let i = R.stones.length - 1; i >= 0; i--) {
            const room = Math.min(cfg.limit - participant.contribution, MAX - participant.credit);
            const n = Math.min(count(R.stones[i]), Math.floor(room / R.values[i]));
            if (n > 0) take.push(...R.exchange(draft, cfg, id, side, 'contribute', R.stones[i], n).take);
        }
        const added = participant.contribution - (saved?.contribution || 0);
        // Batch small drops, including the final partial load before results.
        if (saved?.side && (!added || (added < 300 && participant.contribution + 3 <= cfg.limit
            && state.next - now > Math.min(3600000, (state.next - state.start) / 10)))) return;
        return { side, participant, take, give: [] };
    }
    if (state.period !== R.VALIDATE || !side || side !== state.winner) return;
    const aa = count(5575);
    if (aa && count(57) < MAX) {
        const cash = { market: true, ...R.cash(Math.min(aa, MAX - count(57))) };
        if (fitsInventory(bot, cash)) return cash;
    }
    let award = saved.credit + (saved.bonus || 0);
    if (award > MAX - aa) return;
    if (award) R.exchange(draft, cfg, id, side, 'claim');
    for (let i = 0; i < R.stones.length; i++) {
        const n = Math.min(count(R.stones[i]), Math.floor((MAX - aa - award) / R.values[i]));
        if (!n) continue;
        const conversion = R.exchange(draft, cfg, id, side, 'convert', R.stones[i], n);
        take.push(...conversion.take);
        award += conversion.give[0][1];
    }
    if (award) {
        const claim = { side, participant: draft.players[id], take, give: [[5575, award]] };
        if (fitsInventory(bot, claim)) return claim;
    }
}

module.exports = { order, registration, fitsInventory };
