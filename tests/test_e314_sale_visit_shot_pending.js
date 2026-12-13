'use strict';
// E314: a cold bot on a sale visit restocks shots in town. The cheapest shots
// are a conditional sell ad, paid through a trade meeting: the purchase comes
// back `pending` and the refusal comes later. The visit must end on that pass
// (no retry this visit), and the next pass must not plan the purchase again.
// The ended visit is saved before the meeting is staged (the meeting pins the
// row revision) and the staging pass ends there: the NPC basket runs on the next
// pass; a busy refusal (no meeting staged) leaves the shortfall to the basket.
// A goal purchase and a visit that did not come to sell keep the author's
// path: a pending meeting returns at once, with no cooldown; a busy seller is a line
// the bot could not buy.
const assert = require('node:assert/strict');
require('../src/Global');
invoke('GameServer/DataCache').init();
const World = invoke('GameServer/World/World');
const AfkTrade = invoke('GameServer/AfkTrade/AfkTradeService');
const Market = invoke('GameServer/Bot/Economy/MarketOpportunity');
const ColdMarket = invoke('GameServer/Bot/Economy/ColdMarketService');
const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const ShotStock = invoke('GameServer/Inventory/ShotStock');
const EconomyContext = invoke('GameServer/Bot/Economy/EconomyContext');
const ColdSafeEnchant = invoke('GameServer/Bot/Economy/ColdSafeEnchantService');
const StatsPacket = require('../src/GameServer/Bot/Economy/StatsPacket');
const NpcRestock = require('../src/GameServer/Bot/Economy/NpcRestockPlan');

const WEAPON = 2;
const ENCHANT_SCROLL_D = 955;
let nextRecord = 731400;
function record(ownerId, selfId, price, count, extra = {}) {
    const id = ++nextRecord;
    return AfkTrade.refreshRecord({ id, ownerId, ownerName: `Seller${ownerId}`, ownerAccount: `bot_${ownerId}`,
        kind: 'sell_ad', custodyPolicy: 1, storeType: 1, status: 'active', town: 'Giran', title: '', revision: 1, expiresAt: 0,
        locX: 83000, locY: 148000, locZ: -3400, ...extra,
        lines: [{ id: id * 10, selfId, name: `Item ${selfId}`, count, price, enchant: 0 }] });
}
const bot = (reason, stats = {}) => ({ characterId: 731410, name: 'E314Buyer', level: 20, adena: 100000,
    inventory: {}, phase: 'cold', activity: 'shopping', currentRegion: 'Giran',
    stats: { classId: 0, money: [100, 0, 1000, 0], playedHours: 10, ...stats,
        townVisit: { town: 'Giran', startedAt: Date.now() - 60000, reason } } });

(async () => {
    const kept = { user: World.user, buy: AfkTrade.buyFromShop, restock: ShotStock.restockPlan, npc: NpcRestock.purchase,
        upsert: LifeState.upsertState, scrollPurchase: ColdSafeEnchant.scrollPurchase };
    const meetings = [];
    const backedBuys = [];
    let baskets = 0, busy = false;
    const savedBeforeBuy = [];
    try {
        World.user = { sessions: [] };
        // The conditional deal: the payer's meeting is still being prepared.
        // The real staged reply (TradeMeetingService); a busy seller throws instead.
        // A backed shop (custodyPolicy: 0) commits immediately without a meeting.
        // The row store is the edge here: it keeps the row the visit saves.
        let saved = null;
        LifeState.upsertState = async (row) => { saved = row; return row; };
        AfkTrade.buyFromShop = async (id, store, selfId, qty, options) => {
            if (store.custodyPolicy !== 1) {
                backedBuys.push({ shopId: store.shopId, selfId: Number(selfId), qty, custodyPolicy: store.custodyPolicy });
                const totalPrice = qty * Number(options.expectedPrice || 0);
                const state = {
                    ...options.coldState,
                    adena: Number(options.coldState.adena || 0) - totalPrice,
                    inventory: {
                        ...(options.coldState.inventory || {}),
                        [selfId]: { selfId: Number(selfId), amount: Number(options.coldState.inventory?.[selfId]?.amount || 0) + qty }
                    }
                };
                return { amount: qty, totalPrice, coldState: state };
            }
            meetings.push(Number(selfId));
            savedBeforeBuy.push(options.coldState.stats.townVisit.completed === true);
            if (busy) throw Error('trade_meeting_preparation_busy');
            return { pending: true, token: 't314', preparationId: 't314', outcome: 'preparing' };
        };
        NpcRestock.purchase = async (state) => { baskets++; return { state }; };
        const shot = ShotStock.planForState(bot('sell_inventory')).selfId;
        assert(shot > 0, 'the fixture bot uses shots');
        ShotStock.restockPlan = () => ({ needed: true, amount: 100, targetAmount: 100, currentAmount: 0, cost: 100000 });
        record(731401, shot, 1, 500);
        const planned = ColdMarket.planPurchase(bot('sell_inventory'), shot, 100, { towns: ['Giran'], money: 100000, purpose: 'shots' });
        assert(planned?.lines?.length, 'the shot restock plans the board line');

        // A sale visit: the pending shot deal ends the visit on this pass.
        const first = await ColdMarket.finishTownErrands(bot('sell_inventory'), { saleVisit: true });
        assert.equal(meetings.length, 1, 'the sale visit answered the shot ad through a trade meeting');
        assert.equal(first.stats.townVisit.completed, true, 'E314: a pending shot deal ends the sale visit');
        assert.equal(baskets, 0, 'the staging pass ends with the meeting: no NPC basket on it');
        assert.deepEqual(savedBeforeBuy, [true], 'the ended visit is saved before the meeting is staged');
        assert.equal(saved.stats.townVisit.completed, true, 'the saved row is the ended visit');
        // The next pass (the meeting refused later) does not plan it again; the basket restocks the shots.
        const later = { ...first, stats: { ...first.stats, playedHours: 10.2 } };
        const second = await ColdMarket.finishTownErrands(later, { saleVisit: false });
        assert.equal(meetings.length, 1, 'E314: the next pass does not plan the shot purchase again');
        assert.equal(baskets, 1, 'the next pass runs the NPC basket');
        assert.equal(second.stats.townVisit.completed, true, 'the visit stays ended');
        // A busy seller stages no meeting: the visit ends and the NPC basket buys the shots.
        busy = true;
        const refused = await ColdMarket.finishTownErrands(bot('sell_inventory'), { saleVisit: true });
        busy = false;
        assert.equal(refused.stats.townVisit.completed, true, 'a busy refusal ends the sale visit');
        assert.equal(baskets, 2, 'E314: with no meeting staged the NPC basket runs on the same pass');

        // Another visit reason keeps the author's path on pass 1: pending returns at once, unfinished.
        const other = await ColdMarket.finishTownErrands(bot('restock'));
        assert.equal(meetings.length, 3, 'the other visit answered the shot ad');
        assert.notEqual(other.stats.townVisit.completed, true, 'a visit that did not come to sell keeps waiting');
        assert.equal(baskets, 2, 'the waiting visit runs no NPC basket on that pass');

        // Pass 2 on the same non-sale visit after meeting refusal: does not re-stage the conditional ad,
        // runs the NPC basket, and completes the visit instead of looping.
        const afterRefusal = await ColdMarket.finishTownErrands({ ...other, stats: { ...other.stats, playedHours: 10.2 } });
        assert.equal(meetings.length, 3, 'pass 2 on the same visit does not re-stage the conditional shot ad');
        assert.equal(baskets, 3, 'pass 2 falls back to the NPC basket');
        assert.equal(afterRefusal.stats.townVisit.completed, true, 'pass 2 finishes the visit');
        // Positive control: a new visit (startedAt bumped) stages a conditional meeting again.
        const nextVisitState = {
            ...other,
            stats: { ...other.stats, townVisit: { ...other.stats.townVisit, startedAt: other.stats.townVisit.startedAt + 1000 } }
        };
        const nextVisit = await ColdMarket.finishTownErrands(nextVisitState);
        assert.equal(meetings.length, 4, 'a new visit stages the conditional shot ad again');
        assert.notEqual(nextVisit.stats.townVisit.completed, true, 'pass 1 of the new visit waits for its meeting');
        assert.equal(baskets, 3, 'pass 1 of the new visit runs no NPC basket');

        // Safe-enchant scroll inline meeting guard on non-sale visits: pass 1 stages once,
        // pass 2 skips the conditional ad and finishes, and a new visit stages again.
        record(731404, ENCHANT_SCROLL_D, 100, 2);
        const scrollVisitStart = Date.now() - 30000;
        const scrollBot = (startedAt) => ({
            ...bot('restock'),
            characterId: 731412,
            name: 'headless-char-scroll',
            stats: { ...bot('restock').stats, townVisit: { town: 'Giran', startedAt, reason: 'restock' } }
        });
        ShotStock.restockPlan = () => ({ needed: false, amount: 0, targetAmount: 0, currentAmount: 0, cost: 0 });
        ColdSafeEnchant.scrollPurchase = () => ({ selfId: ENCHANT_SCROLL_D, amount: 1, money: 10000 });
        const scrollPass1 = await ColdMarket.finishTownErrands(scrollBot(scrollVisitStart));
        assert.equal(meetings.length, 5, 'pass 1 stages the conditional safe-enchant scroll ad');
        assert.equal(meetings.at(-1), ENCHANT_SCROLL_D);
        assert.notEqual(scrollPass1.stats.townVisit.completed, true, 'pass 1 waits for the scroll meeting');
        const scrollPass2 = await ColdMarket.finishTownErrands(scrollPass1);
        assert.equal(meetings.length, 5, 'pass 2 on the same visit does not re-stage the scroll ad');
        assert.equal(scrollPass2.stats.townVisit.completed, true, 'pass 2 finishes the visit');
        assert.equal(baskets, 4, 'pass 2 runs the NPC basket');
        const scrollNewVisit = await ColdMarket.finishTownErrands(scrollBot(scrollVisitStart + 1000));
        assert.equal(meetings.length, 6, 'a new visit stages the conditional scroll ad again');
        assert.notEqual(scrollNewVisit.stats.townVisit.completed, true, 'pass 1 of the new scroll visit waits');
        // Positive control: on pass 2 of that same visit (inlineMeetingTried true), a backed scroll
        // shop (custodyPolicy: 0) is still bought even while the cheaper conditional sell_ad stays on the board.
        record(731405, ENCHANT_SCROLL_D, 150, 2, { kind: 'shop', custodyPolicy: 0 });
        const backedBeforeScrollPass2 = backedBuys.length;
        const scrollNewVisitPass2 = await ColdMarket.finishTownErrands(scrollNewVisit);
        assert.equal(meetings.length, 6, 'pass 2 still skips the cheaper conditional scroll ad');
        assert.equal(backedBuys.length, backedBeforeScrollPass2 + 1, 'pass 2 buys safe-enchant scrolls from a backed shop');
        assert.equal(backedBuys.at(-1).custodyPolicy, 0);
        assert.equal(backedBuys.at(-1).selfId, ENCHANT_SCROLL_D);
        assert.equal(scrollNewVisitPass2.stats.townVisit.completed, true, 'backed scroll purchase finishes the visit');
        assert.equal(baskets, 5, 'pass 2 runs the NPC basket after backed scroll purchase');
        ColdSafeEnchant.scrollPurchase = kept.scrollPurchase;

        // Rated bot above its survival line (current >= line && current < target): skips conditional
        // sell_ad meetings (0 meetings, finishes visit) while still buying from a backed shop.
        ShotStock.restockPlan = kept.restock;
        const ratedKitRates = StatsPacket.kitRates({
            shotId: shot, shotBenefit: 0.001, shotsPay: true, shotsCanRestock: true,
            potionId: 1060, potionRestUse: 0, potionBenefit: 0.01, scrollHours: 0, bagHours: 3, gapHorizonHours: 1
        });
        const ratedBot = (shotAmount, startedAt) => ({
            characterId: 731411, name: 'headless-char-rated', level: 20, adena: 100000,
            inventory: { [shot]: { selfId: shot, amount: shotAmount } },
            phase: 'cold', activity: 'shopping', currentRegion: 'Giran',
            stats: {
                classId: 0, money: [100, 0, 1000, 0], playedHours: 10,
                earning: { spotId: 'headless_spot', shotsPerHour: 100, potionsPerHour: 5 },
                kitRates: ratedKitRates,
                townVisit: { town: 'Giran', startedAt, reason: 'restock' }
            }
        });
        const aboveState = ratedBot(150, Date.now() - 20000);
        const aboveStock = EconomyContext.keptKit(aboveState).stock('shots');
        assert.equal(aboveStock.line, 100, 'fixture: rated bot has a positive shot line');
        assert.equal(aboveStock.needed, false, 'fixture: above-line bot does not need survival shots');
        assert(aboveStock.current >= aboveStock.line && aboveStock.current < aboveStock.target,
            'fixture: above-line bot sits between line and target');
        const aboveRestock = ShotStock.restockPlan(aboveState, { plan: ShotStock.planForState(aboveState), unitPrice: 10 });
        assert.equal(aboveRestock.needed, true, 'fixture: real restockPlan still wants optional shots up to target');

        const meetingsBeforeAbove = meetings.length;
        const basketsBeforeAbove = baskets;
        const aboveDone = await ColdMarket.finishTownErrands(aboveState);
        assert.equal(meetings.length, meetingsBeforeAbove,
            'above-line rated bot skips conditional sell_ad meetings for optional shot top-up');
        assert.equal(baskets, basketsBeforeAbove + 1, 'above-line rated bot runs the NPC basket');
        assert.equal(aboveDone.stats.townVisit.completed, true, 'above-line rated bot finishes the visit');

        // Positive control 1: the same rated bot below its shot line still stages the conditional sell_ad.
        const belowState = ratedBot(50, Date.now() - 15000);
        const belowStock = EconomyContext.keptKit(belowState).stock('shots');
        assert.equal(belowStock.needed, true, 'fixture: below-line rated bot needs survival shots');
        const belowPending = await ColdMarket.finishTownErrands(belowState);
        assert.equal(meetings.length, meetingsBeforeAbove + 1, 'below-line rated bot still stages the conditional sell_ad');
        assert.equal(meetings.at(-1), shot);
        assert.notEqual(belowPending.stats.townVisit.completed, true, 'below-line pass 1 waits for its meeting');

        // Positive control 2: with a backed shop (custodyPolicy: 0) alongside the cheaper conditional
        // sell_ad (price 1 vs price 2), the above-line rated bot skips the conditional ad and buys from the backed shop.
        record(731403, shot, 2, 500, { kind: 'shop', custodyPolicy: 0 });
        const meetingsBeforeBacked = meetings.length;
        const backedBeforeShots = backedBuys.length;
        const aboveBacked = await ColdMarket.finishTownErrands(ratedBot(150, Date.now() - 10000));
        assert.equal(meetings.length, meetingsBeforeBacked, 'above-line bot still skips the cheaper conditional sell_ad');
        assert.equal(backedBuys.length, backedBeforeShots + 1, 'above-line bot still buys optional shots from a backed shop');
        assert.equal(backedBuys.at(-1).custodyPolicy, 0);
        assert.equal(backedBuys.at(-1).selfId, shot);
        assert.equal(aboveBacked.stats.townVisit.completed, true, 'backed purchase finishes the visit');

        // A goal purchase keeps the author's no-cooldown pending (ColdMarketService :149).
        ShotStock.restockPlan = () => ({ needed: true, amount: 100, targetAmount: 100, currentAmount: 0, cost: 100000 });
        record(731402, WEAPON, 10, 1);
        const goal = { type: 'upgrade_gear', status: 'active', plan: { expectedBenefit: 'market_search_for_weapon' },
            target: { itemId: WEAPON, amount: 1, adena: 1000, itemSlot: 0 } };
        const offer = Market.bestOffer(WEAPON, { town: 'Giran', buyerCharacterId: 731410 });
        assert(offer && offer.sourceType !== 'npc', 'the goal finds the board offer');
        const bought = await ColdMarket.tryPurchase(bot('sell_inventory'), goal);
        assert.equal(meetings.at(-1), WEAPON, 'the goal purchase answered the ad through a trade meeting');
        assert.equal(bought.pending, true, 'the goal purchase is pending');
        assert.notEqual(bought.state?.stats?.townVisit?.completed, true, 'a pending goal purchase does not end the visit');
        // A seller busy with another buyer's preparation: the line is not for sale now. The
        // goal purchase fails as on any line it could not buy, not pending: a pending answer
        // left the row unchanged and the bot stepped again at once until that preparation ended.
        busy = true;
        const busyGoal = await ColdMarket.tryPurchase(bot('sell_inventory'), goal);
        busy = false;
        assert.equal(busyGoal.pending, undefined, 'a busy seller is no pending purchase');
        assert.equal(busyGoal.purchased, false, 'and buys nothing');
        console.log('E314 pending shot deal ends the sale visit: passed');
    } finally {
        World.user = kept.user;
        AfkTrade.buyFromShop = kept.buy;
        ShotStock.restockPlan = kept.restock;
        ColdSafeEnchant.scrollPurchase = kept.scrollPurchase;
        NpcRestock.purchase = kept.npc;
        LifeState.upsertState = kept.upsert;
    }
})().catch(error => { console.error(error); process.exitCode = 1; });
