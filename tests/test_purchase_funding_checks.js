'use strict';
const assert = require('node:assert/strict');
require('../src/GameServer/Bot/Population/PopulationConfig').developerDiagnostics = true;
require('../src/Global');
invoke('GameServer/DataCache').init();
const Funding = invoke('GameServer/Bot/Economy/PurchaseFunding');
const Economy = invoke('GameServer/Bot/Economy/EconomyContext');
const packet = [77000, 1.3e-5, 15000, 0, 4e-5, 20000, 1463];
const dwarf = { characterId: 71, level: 30, adena: 900000, stats: { classId: 1, money: packet } };
assert.equal(Funding.spendable(dwarf, 0, { r: 1.73e-6 }), 0, 'low-margin crystals cannot take wish money');
assert.equal(Funding.spendable(dwarf, 0, { r: 4e-6 }), 0, 'a low-value party fee is refused');
assert.equal(Funding.spendable(dwarf, 0, { itemId: 1463 }), 885000);
assert.equal(Funding.spendable(dwarf, 0, { itemId: 123 }), 0);
assert.equal(Funding.spendable(dwarf, 0, { free: true }), 865000);
assert.equal(Funding.spendable(dwarf, 0, { upperBound: true }), 885000);
assert(Math.abs(Funding.spendable(dwarf, 0, { valueHours: .519 }) - 39923.076923) < .001);
const saving = { ...dwarf, stats: { ...dwarf.stats, money: [77000, 2e-5, 15000, 1200000, 4e-5, 20000, 1463] } };
assert.equal(Funding.spendable(saving, 0, { free: true }), 0);
assert.equal(Funding.spendable(saving, 0, { itemId: 123 }), 0);
assert.equal(Funding.spendable(saving, 0, { r: 2e-5 }), 865000, 'the live gap ratio receives only money above earlier wishes');
assert.equal(Funding.spendable({ ...saving, adena: 10000 }, 0, { survivalCost: 15552 }), 10000);
assert.equal(Funding.spendable({ ...saving, adena: 10000 }, 0, { r: 4e-5 }), 0);
assert.equal(Funding.spendable(saving, 0, { free: true, clanPart: 10000 }), 10000,
    'the actual treasury credit can pay while personal free cash is unavailable');
assert.equal(Funding.spendable({ ...dwarf, adena: 36000 }, 0, { free: true, clanPart: 10000 }), 10000,
    'the same treasury credit is excluded from personal cash before protection');
assert.equal(Funding.spendable({ ...saving, adena: 5000 }, 0, { free: true, clanPart: 10000 }), 5000,
    'a credited allowance never adds an independent purse beyond the physical wallet');
const nativeClanPacket = [1000, .001, 100, 2000, .002, 700, 999];
const nativeClanState = { adena: 1000, stats: { money: nativeClanPacket } };
assert.equal(Funding.spendable(nativeClanState, 0, { free: true, clanPart: 300, survivalCost: 200 }), 500,
    'the former native clan rule adds the survival allowance within the one physical wallet');
assert.equal(Funding.spendable(nativeClanState, 0, { free: true, clanPart: 300, survivalCost: 5000 }), 1000);
assert.equal(Funding.spendable(nativeClanState, 0, { free: true, clanPart: 300, valueHours: .8, survivalCost: 150 }), 350,
    'native value-hours terms override the clan allowance before adding survival');
const before = Funding.summary().moneyPacketMissing;
assert.equal(Funding.spendable({ adena: 10000, stats: { money: [77000, 1e-5, 1000] } }, 500), 9500);
assert.equal(Funding.summary().moneyPacketMissing, before + 1);
const queue = Array.from({ length: 9 }, (_, i) => ({ key: String(i), funded: true, price: 100,
    ratio: (9-i) * 1e-4, object: { itemId: 100+i } }));
const merged = Funding.packetFor({ queue, moneyPrice: 1e-5 }, 100000, 1000);
const MergedPacket = require('../src/GameServer/Bot/Economy/StatsPacket');
assert.equal(MergedPacket.fundedRows(merged), 8);
assert.deepEqual([MergedPacket.fundedRatio(merged, 7), MergedPacket.fundedCumulative(merged, 7), MergedPacket.fundedItem(merged, 7)],
    [1e-4, 900, 0], 'the merged tail carries no item');
assert.equal(Funding.spendable({ adena: 10000, stats: { money: merged } }, 0, { itemId: 108 }), 0);
for (let row = 0; row < 8; row++) {
    assert(MergedPacket.fundedRatio(merged, row) >= MergedPacket.moneyPrice(merged));
    assert(Funding.spendable({ adena: 10000, stats: { money: merged } }, 0, { r: MergedPacket.fundedRatio(merged, row) }) >= 100);
}
// Eight rows and their root ids.
assert(Buffer.byteLength(JSON.stringify(merged)) <= 320);
// Native basket bookkeeping retains the actual unpaid funded contribution.
const originalPacket = [1000, .001, 0, 0, .1, 100, 2509, .05, 200, 1060];
const paidA = Funding.packetAfterPurchase(originalPacket, 100, { r: .1, itemId: 2509 });
assert.deepEqual(paidA, [1000, .001, 0, 0, .1, 0, 2509, .05, 100, 1060]);
assert.equal(Funding.spendable({ adena: 100, stats: { money: paidA } }, 0, { r: .05 }), 100,
    'a lower funded wish does not protect already paid cash a second time');
const partialA = Funding.packetAfterPurchase(originalPacket, 40, { r: .1 });
assert.equal(Funding.spendable({ adena: 160, stats: { money: partialA } }, 0, { r: .05 }), 100);
assert.deepEqual(Funding.packetAfterPurchase(partialA, 100, { r: .05 }).slice(4), [.1, 60, 2509, .05, 60, 1060]);
assert.deepEqual(originalPacket, [1000, .001, 0, 0, .1, 100, 2509, .05, 200, 1060], 'input packet is immutable');
for (const terms of [{ r: .2 }, { r: 0, itemId: 2509 }, { r: .1, free: true }, { valueHours: 10 }, { itemId: 999 }]) {
    assert.equal(Funding.packetAfterPurchase(originalPacket, 100, terms), originalPacket, 'an unmatched expense cannot release another wish');
}
// A companion buys ahead of the queue: the wish's own row is paid, no other row moves.
assert.deepEqual(Funding.packetAfterPurchase(originalPacket, 40, Funding.companionTerms(1060)).slice(4), [.1, 100, 2509, .05, 160, 1060]);
assert.equal(Funding.packetAfterPurchase(originalPacket, 40, Funding.companionTerms(999)), originalPacket);
assert.equal(Funding.spendable({ adena: 1000, stats: { money: [1000, .001, 300, 0, .1, 600, 2509] } }, 0, Funding.companionTerms(999)), 700,
    'a companion spends everything above the reserve');
const inputs = Funding.packetAfterPurchase(originalPacket, 25, { r: .1, itemId: 1785 });
assert.equal(inputs[5], 75, 'paid craft input consumes the same admitted priority bucket as its different final root item');
assert.equal(Funding.packetAfterPurchase(inputs, 75, { r: .1, itemId: 2508 })[5], 0);
assert.equal(Funding.packetAfterPurchase(paidA, 100, { r: .1 })[8], 100, 'exhausted bucket cannot consume the lower wish');
const equal = [1000, .001, 10, 77, .1, 100, 1, .1, 200, 2, .05, 250, 3];
const equalPaid = Funding.packetAfterPurchase(equal, 150, { r: .1 });
assert.deepEqual(equalPaid, [1000, .001, 10, 77, .1, 0, 1, .1, 50, 2, .05, 100, 3]);
assert.equal(Funding.packetAfterPurchase(equal, 150, { itemId: 1 })[8], 100, 'known item payment cannot consume its different equal-priority neighbour');
const protectedPacket = [1000, .001, 10, 77, .2, 80, 999, .1, 180, 2509, .05, 280, 1060];
const protectedPaid = Funding.packetAfterPurchase(protectedPacket, 100, { r: .1 });
assert.deepEqual(protectedPaid, [1000, .001, 10, 77, .2, 80, 999, .1, 80, 2509, .05, 180, 1060]);

// The saved and messaged stats packet arrays keep their slots (StatsPacket owns them).
const Packet = require('../src/GameServer/Bot/Economy/StatsPacket');
const written = Packet.money({ hourAdena: 1000, moneyPrice: .001, refillReserve: 10, firstUnfundedPrice: 77 });
Packet.addFunded(written, .2, 80, 999, 2); Packet.addFunded(written, .1, 180, 2509, 2); Packet.addFunded(written, .05, 280, 0, 2);
assert.deepEqual(written, [1000, .001, 10, 77, .2, 80, 999, .05, 280, 0], 'a full packet merges the tail into its last row');
assert.deepEqual([Packet.hourAdena(protectedPacket), Packet.moneyPrice(protectedPacket), Packet.refillReserve(protectedPacket),
    Packet.firstUnfundedPrice(protectedPacket), Packet.fundedRows(protectedPacket)], [1000, .001, 10, 77, 3]);
assert.deepEqual([Packet.fundedRatio(protectedPacket, 1), Packet.fundedCumulative(protectedPacket, 1), Packet.fundedItem(protectedPacket, 1)], [.1, 180, 2509]);
assert.equal(Packet.hasMoney([77000, 1e-5, 1000]), false);
assert.equal(Packet.hourAdena(undefined), undefined);
const rates = { shotId: 1835, shotUse: 1200, shotBenefit: 0.0002, shotsPay: true, shotsCanRestock: true, potionId: 1061, potionUse: 9.2,
    potionRestUse: 3, potionBenefit: 0.01, scrollHours: null, bagHours: 2, gapHorizonHours: 2.5 };
// The per-bot row; the spot's use per hour lives in the earning answer.
const earning = { shotsPerHour: 1200, potionsPerHour: 9.2 };
assert.deepEqual(Packet.kitRates(rates), [1835, 0.0002, 2, 1061, 3, 0.01, -1, 2, 2.5]);
assert.deepEqual(Packet.kitRates({ ...rates, shotsCanRestock: false, scrollHours: 0.25 }).slice(2, 7), [1, 1061, 3, 0.01, 0.25],
    'shots it holds pay, a restock does not');
assert.equal(Packet.kitRates({ ...rates, shotsPay: false, shotsCanRestock: false })[2], 0);
assert.deepEqual(Packet.ratesOf(Packet.kitRates(rates), earning), rates);
assert.deepEqual([Packet.ratesOf(Packet.kitRates(rates)).shotUse, Packet.ratesOf(Packet.kitRates(rates)).potionUse], [0, 0],
    'no answer, no use');
// The precision decisions read: three significant digits, the outing to a tenth of an hour, so a
// loot pickup that moves the free slots by a fraction does not move the row.
assert.deepEqual(Packet.kitRates({ ...rates, potionBenefit: 0.0123456, bagHours: 2.04, gapHorizonHours: 2.4567 }),
    [1835, 0.0002, 2, 1061, 3, 0.0123, -1, 2, 2.46]);
assert.equal(Packet.ratesOf([1061, 40, 1835, 3000, 500, 10, 2.5, 1, 600, -1]), null, 'a saved targets row reads as no rates');
assert.equal(Packet.ratesOf([1835, 1200, 0.0002, 2, 1061, 9.2, 3, 0.01, -1, 2, 2.5]), null, 'nor a row of the spot\'s use');
assert.equal(Packet.ratesOf(undefined), null);
// The line: one hour of the answer's use, whole units (the survival drinks for potions).
assert.deepEqual([Packet.lineOf(Packet.kitRates(rates), earning, 'shots'), Packet.lineOf(Packet.kitRates(rates), earning, 'potions'),
    Packet.bagHours(Packet.kitRates(rates)), Packet.gapHorizonHours(Packet.kitRates(rates)), Packet.lineOf(undefined, earning, 'potions')],
[1200, 10, 2, 2.5, undefined]);
assert.equal(Packet.lineOf(Packet.kitRates({ ...rates, shotsPay: false, shotsCanRestock: false }), earning, 'shots'), 0,
    'shots that do not pay have no line');
// A finite-value purchase at a funded row's rank reads the money above the rows ranked before it
// (as the build funded it: its own row is no money held from it); any other rank, the money above every row.
{
    const ranked = Packet.money({ hourAdena: 1000, moneyPrice: .001, refillReserve: 0, firstUnfundedPrice: 0 });
    Packet.addFunded(ranked, .01, 300, 11); Packet.addFunded(ranked, .005, 800, 12);
    const purse = { characterId: 1, adena: 1000, inventory: { 57: { selfId: 57, amount: 1000 } }, stats: { money: ranked } };
    assert.equal(Funding.spendable(purse, 0, { valueHours: 1000, r: .005 }), 700, 'its own row is not held from it');
    assert.equal(Funding.spendable(purse, 0, { valueHours: 1000, r: .007 }), 200, 'an unfunded rank keeps every row held');
    assert.equal(Funding.spendable(purse, 0, { valueHours: 1000, r: Infinity }), 200, 'so does an unbounded one');
    assert.equal(Funding.spendable(purse, 0, { valueHours: 1000 }), 200, 'and none');
}
// One jewel in two slots: two funded roots of one value per Adena. Each spends at its own root's
// row (the second after the first slot's money), and a purchase pays its own root's row alone.
{
    const slots = Packet.money({ hourAdena: 1000, moneyPrice: .001, refillReserve: 100, firstUnfundedPrice: 0 });
    Packet.addFunded(slots, .01, 300, 854, Packet.MONEY_ROWS, 'power:854:1');
    Packet.addFunded(slots, .01, 700, 854, Packet.MONEY_ROWS, 'power:854:2');
    const purse = { characterId: 1, adena: 1000, inventory: { 57: { selfId: 57, amount: 1000 } }, stats: { money: slots } };
    const slot = key => Funding.goalTerms({ plan: { valueRate: .01, wishKey: key } });
    assert.equal(Funding.spendable(purse, 0, slot('power:854:1')), 900, 'the first slot reads the money above the reserve');
    assert.equal(Funding.spendable(purse, 0, slot('power:854:2')), 600, 'the second slot reads what the first slot\'s row leaves');
    assert.equal(Funding.spendable(purse, 0, slot('power:854:3')), 200, 'a third slot the queue does not fund keeps both rows held');
    assert.equal(Funding.spendable(purse, 0, { r: .01 }), 900, 'a spend naming no root reads by its ratio');
    const paid = Funding.packetAfterPurchase(slots, 400, slot('power:854:2'));
    assert.deepEqual([0, 1].map(row => [Packet.fundedCumulative(paid, row), Packet.fundedRoot(paid, row)]),
        [[300, Packet.rootId('power:854:1')], [300, Packet.rootId('power:854:2')]], 'the second slot\'s purchase pays its own row');
    assert.equal(Packet.fundedRows([1000, .001, 100, 0, .01, 300, 854]), 1, 'a packet without root ids reads as before');
    assert.equal(Packet.fundedRoot(merged, 7), 0, 'the merged tail names no root');
}
assert.deepEqual(Packet.dangerPrice({ deathHours: 0.4, riskWeight: 1.5 }), [0.4, 1.5]);
assert.deepEqual([Packet.deathHours([0.4, 1.5]), Packet.riskWeight([0.4, 1.5]), Packet.deathHours(undefined)], [0.4, 1.5, undefined]);

// Weapon-bridge wholeWallet funding bypasses refillReserve and queue rows while still
// protecting pending clan credit, and strictly requires wholeWallet === true / weaponBridge === true.
{
    const bridgePacket = Packet.money({ hourAdena: 1000, moneyPrice: .001, refillReserve: 15000, firstUnfundedPrice: 0 });
    Packet.addFunded(bridgePacket, .01, 4000, 999, Packet.MONEY_ROWS, 'power:999:7');
    Packet.addFunded(bridgePacket, .005, 5000, 129, Packet.MONEY_ROWS, 'power:129:7');
    const unarmed = { characterId: 72, level: 22, adena: 10000, stats: { classId: 0, money: bridgePacket } };
    assert.deepEqual(Funding.goalTerms({ target: { itemId: 129 }, plan: { valueRate: .005, wishKey: 'power:129:7', weaponBridge: true } }),
        { itemId: 129, wholeWallet: true }, 'weaponBridge goalTerms yields wholeWallet');
    assert.deepEqual(Funding.goalTerms({ target: { itemId: 129 }, plan: { valueRate: .005, wishKey: 'power:129:7', weaponBridge: 1 } }),
        { r: .005, root: Packet.rootId('power:129:7') }, 'non-boolean truthy weaponBridge never yields wholeWallet');
    assert.deepEqual(Funding.nativeTerms({ wholeWallet: true }, 129), { itemId: 129, wholeWallet: true });
    assert.deepEqual(Funding.nativeTerms({ wholeWallet: 1 }, 129), { itemId: 129 }, 'non-boolean wholeWallet is dropped');
    assert.equal(Funding.spendable(unarmed, 0, { r: .005 }), 0, 'non-bridge purchase still enforces refillReserve');
    assert.equal(Funding.spendable(unarmed, 0, { itemId: 129 }), 0, 'non-bridge item lookup still enforces refillReserve');
    assert.equal(Funding.spendable(unarmed, 0, { wholeWallet: 1 }), 0, 'truthy non-boolean wholeWallet does not bypass refillReserve');
    assert.equal(Funding.spendable(unarmed, 0, { itemId: 129, wholeWallet: true }), 10000,
        'weaponBridge wholeWallet spends full wallet when wallet < refillReserve');
    assert.equal(Funding.payable(unarmed, 0, { itemId: 129, wholeWallet: true }), 10000);
    assert.equal(Funding.spendable(unarmed, 0, { itemId: 129, wholeWallet: true, valueHours: .001, side: 0 }), 10000,
        'wholeWallet is not capped by valueHours or side terms');
    const noPacket = { characterId: 72, level: 22, adena: 10000, stats: { classId: 0 } };
    assert.equal(Funding.spendable(noPacket, 0, { wholeWallet: true }), 10000,
        'wholeWallet bypasses operatingReserve when money packet is absent');
    const clanErrand = { selfId: 1785, amount: 1, town: 'Giran', purpose: 'clan', at: Date.now(), tag: { clanId: 3, clanPart: 6000 } };
    const withClan = { ...unarmed, stats: { ...unarmed.stats, marketErrand: clanErrand, marketErrands: [clanErrand] } };
    assert.equal(Funding.spendable(withClan, 0, { itemId: 129, wholeWallet: true }), 4000,
        'wholeWallet still protects pending clan credit');
    assert.equal(Funding.payable(withClan, 0, { itemId: 129, wholeWallet: true }), 4000);
    const paidBridge = Funding.packetAfterPurchase(bridgePacket, 1000, { itemId: 129, wholeWallet: true });
    assert.equal(Packet.fundedCumulative(paidBridge, 0), 4000, 'wholeWallet payment preserves unrelated funded rows');
    assert.equal(Packet.fundedCumulative(paidBridge, 1), 4000, 'wholeWallet payment clears the bridge item funded row');
}

// ARCH-NOTE: the previous fixture pinned removed percentage reserves and a removed
// priority ladder. The packet now proves planner/shop agreement on the real shared gate.
const plan = { status: 'active', strategy: 'market', target: { selfId: 123, slot: 7 }, market: { price: 30000, sourceType: 'npc', town: 'Giran' } };
const state = { ...saving, phase: 'cold', activity: 'hunting', currentRegion: 'Giran', inventory: {},
    stats: { ...saving.stats, equipmentPlan: plan }, timing: {}, vitals: { hp: 100, maxHp: 100, mp: 100, maxMp: 100 } };
const Market = invoke('GameServer/Bot/Economy/ColdMarketService');
const Opportunity = invoke('GameServer/Bot/Economy/MarketOpportunity');
const Life = invoke('GameServer/Bot/Population/BotLifeState');
const Afk = invoke('GameServer/Bot/Economy/BotAfkMarketService');
const originals = [Opportunity.bestOffer, Life.upsertState, Afk.canTradeRemotely];
let seenBudget;
Opportunity.bestOffer = (_id, options) => { seenBudget = options.budget; return null; };
Life.upsertState = async state => state;
Afk.canTradeRemotely = () => false;
(async () => {
    try {
        const refused = await Market.tryPurchase({ ...state, activity: 'shopping' }, { type: 'upgrade_gear',
            target: { itemId: 123, adena: 30000 }, plan: { expectedBenefit: 'market_search_for_gear', marketTown: 'Giran' } });
        assert.equal(refused.reason, 'funding_short', 'the shop refuses the same unfunded item, for money');
        assert.equal(seenBudget, undefined, 'a purse short of the step looks up no seller');
        console.log('Money queue budgets, survival, merge, escrow and planner/shop agreement: PASS');
    } finally { [Opportunity.bestOffer, Life.upsertState, Afk.canTradeRemotely] = originals; Economy.reset(); }
})().catch(error => { console.error(error); process.exitCode = 1; });
