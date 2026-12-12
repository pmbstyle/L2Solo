const { territoryCastleId } = require('./Rules');

const MAX_ADENA = 2147483647;
const STARTING_TAX = 15;
const RESERVE_ADENA = 10000;
const MINUTE = 60000;
const SETTLEMENT_MS = 60 * MINUTE;

function taxQuote(siege, price) {
    return Math.floor(price * Math.min(siege.state.residence?.tax || 0, require('../Events/SevenSigns').taxLimit()) / 100);
}

function distributeTax(siege, residence, tax) {
    const income = [];
    const otherCastles = [];
    const aden = require('./Runtime').battlefield(5);
    const tribute = aden?.state.owner && aden !== siege ? taxQuote(aden, tax) : 0;
    function credit(castle, data, amount) {
        const current = data.treasury || 0;
        const received = Math.min(amount, MAX_ADENA - current);
        if (received <= 0) return false;
        data.treasury = current + received;
        income.push([castle.definition.id, received]);
        return true;
    }

    credit(siege, residence, tax - tribute);
    if (tribute) {
        const next = { ...aden.state, residence: { ...aden.state.residence } };
        if (credit(aden, next.residence, tribute)) otherCastles.push([aden, next]);
    }
    return { income, otherCastles };
}

function territoryTax(seller, base) {
    const siege = seller && base > 0 ? require('./Runtime').battlefield(territoryCastleId(seller)) : null;
    return siege?.state.owner ? { siege, owner: siege.state.owner, tax: taxQuote(siege, base) } : { owner: 0, tax: 0 };
}

function creditTax(store, { siege, tax }, now) {
    if (!tax) return;

    const next = { ...siege.state, residence: { ...siege.state.residence } };
    const { income, otherCastles } = distributeTax(siege, next.residence, tax);
    if (!income.length) return;
    if (next.residence.treasury !== siege.state.residence.treasury) otherCastles.push([siege, next]);
    for (const [castle, state] of otherCastles) store.saveCastleSiege(castle.definition.id, state);
    for (const [castleId, amount] of income) store.recordCastleTax(castleId, amount, now);
    return () => {
        for (const [castle, state] of otherCastles) castle.state = state;
    };
}

function review(siege, now) {
    const { owner, residence } = siege.state;
    if (!owner || siege.active() || !siege.store.settleCastleFinances) return;
    const finance = residence?.botFinance;
    const recent = siege.financeReview;
    if (finance?.owner === owner && now < finance.settleAt) return;
    if (recent?.owner === owner && now < recent.until) return;

    const result = siege.store.settleCastleFinances(siege.definition.id, owner, now, {
        startingTax: STARTING_TAX, reserve: RESERVE_ADENA, period: SETTLEMENT_MS
    });
    siege.financeReview = { owner, until: now + MINUTE };
    if (!result) return;
    siege.state = result.state;
    if (result.transferred) require('../Clan/ClanReviewEvents').changed(owner, 'warehouse');
}

module.exports = { MAX_ADENA, STARTING_TAX, SETTLEMENT_MS, taxQuote, distributeTax, territoryTax, creditTax, review };
