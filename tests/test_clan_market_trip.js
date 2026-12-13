// A clan's market purchase is made in the seller's town (group C, б5): the
// member who buys it goes there on an errand (ColdMarketService.acquire)
// and deposits the item at a later resolve; nothing is bought from afar.
const assert = require('assert');
require('../src/Global');

invoke('GameServer/DataCache').init();
const Database = invoke('Database');
const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const ColdMarketService = invoke('GameServer/Bot/Economy/ColdMarketService');
const ClanOrderService = invoke('GameServer/Clan/ClanOrderService');
const ClanCrestService = invoke('GameServer/Clan/ClanCrestService');
const ClanMarketService = invoke('GameServer/Clan/ClanMarketService');

const BLOOD_MARK = 1419;
const ClanEconomy = require('../src/GameServer/Clan/ClanEconomyContext');
const Market = invoke('GameServer/Bot/Economy/MarketOpportunity');
const GoalService = invoke('GameServer/Clan/ClanGoalService');
const originals = {
    cachedState: LifeState.cachedState, acquire: ColdMarketService.acquire, marketMembers: ClanOrderService.marketMembers,
    memberOffer: ClanOrderService.memberOffer, fetchItems: Database.fetchItems,
    transfer: Database.transferInventoryToClanWarehouse, upsertDemand: Database.upsertClanMarketDemand,
    syncSignal: Database.syncClanMarketDemandSignal, recordEvent: Database.recordClanGoalEvent,
    fetchWarehouse: Database.fetchClanWarehouseItems, fetchAuctions: Database.fetchClanHallAuctions,
    economy: ClanEconomy.forClan, bestOffer: Market.bestOffer, payMember: Database.payClanMember, acceptRow: LifeState.acceptNewerLifecycleRow,
    advance: Database.advanceAutonomousClanLevel, crest: ClanCrestService.ensureAutonomousCrest,
    clanProjection: GoalService.clanProjectionById
};

async function run() {
    const clan = { id: 77, level: 2, state: { goal: { type: 'item', plan: { kind: 'market' }, progress: 0, required: 1,
        target: { itemId: BLOOD_MARK, itemName: 'Blood Mark' }, assignedMemberIds: [501], updatedAt: 5 } } };
    GoalService.clanProjectionById = async () => clan;
    let member = { characterId: 501, name: 'Buyer', phase: 'cold', activity: 'hunting', currentRegion: 'Giran', adena: 900000,
        inventory: {}, stats: { money: [77000, 2e-5, 15000, 1200000, 4e-5, 20000, 1463] }, simulation: { revision: 3 } };
    const acquired = [];
    const deposits = [];
    LifeState.cachedState = (id) => (Number(id) === 501 ? member : null);
    ClanOrderService.marketMembers = () => [{ characterId: 501 }];
    ClanOrderService.memberOffer = () => ({ price: 50000, sourceType: 'afk_bot_store', sourceId: 900, town: 'Giran' });
    let clanPaid = 0;
    Database.fetchClanWarehouseItems = async () => [];
    Database.fetchClanHallAuctions = async () => [];
    ClanEconomy.forClan = () => ({ budgetFor: () => 50000 });
    // This fixture supplies the treasury's native free purse without opening a database.
    const HallPolicy = invoke('GameServer/ClanHall/Policy'), originalFree = HallPolicy.freeAdena;
    HallPolicy.freeAdena = () => 50000;
    originals.hallFreeAdena = originalFree;
    Market.bestOffer = (_itemId, opts = {}) => opts.budget >= 50000 ? { price: 50000, sourceType: 'afk_bot_store', sourceId: 900, town: 'Giran' } : null;
    Database.payClanMember = async ({ amount }) => { clanPaid += amount; member = { ...member, adena: member.adena + amount }; return { ok: true, row: member }; };
    LifeState.acceptNewerLifecycleRow = row => row;
    ColdMarketService.acquire = async (state, selfId, amount, options) => {
        acquired.push({ selfId, amount, options });
        member = { ...state, activity: 'traveling', stats: { ...state.stats, marketErrand: { selfId, amount, town: 'Giran',
            purpose: options.purpose, tag: options.tag, at: Date.now() } } };
        return { state: member, bought: false, traveling: true };
    };
    Database.fetchItems = async () => [{ id: 1, selfId: BLOOD_MARK, amount: 1 }];
    Database.transferInventoryToClanWarehouse = async (request) => { deposits.push(request); return { ok: true }; };
    Database.upsertClanMarketDemand = async () => null;
    Database.syncClanMarketDemandSignal = async () => null;
    Database.recordClanGoalEvent = async () => null;
    Database.advanceAutonomousClanLevel = async () => ({ ok: false });
    ClanCrestService.ensureAutonomousCrest = async () => null;

    const leaving = await ClanMarketService.resolveClan(clan);
    assert.strictEqual(leaving.reason, 'market_buyer_traveling', 'the member goes to the seller\'s town');
    assert.deepStrictEqual(acquired.map((entry) => [entry.selfId, entry.amount, entry.options.towns[0], entry.options.purpose]),
        [[BLOOD_MARK, 1, 'Giran', 'clan']]);
    assert.strictEqual(acquired[0].options.maxPrice, 50000);
    assert.strictEqual(clanPaid, 50000, 'a clan funds the entire purchase while the member has an unpaid own wish');
    assert.strictEqual(deposits.length, 0, 'nothing is deposited before the purchase');
    assert.strictEqual((await ClanMarketService.resolveClan(clan)).reason, 'market_buyer_traveling', 'still on its way');
    assert.strictEqual(acquired.length, 1, 'one errand at a time');

    // Back from its errand (bought on arrival): it deposits the item.
    member = { ...member, activity: 'hunting', inventory: { [BLOOD_MARK]: { selfId: BLOOD_MARK, amount: 1 } },
        stats: { lastErrand: { purpose: 'clan', selfId: BLOOD_MARK, units: 1, tag: member.stats.marketErrand.tag, at: 9 } } };
    const deposited = await ClanMarketService.resolveClan(clan);
    assert.strictEqual(deposited.purchased, true);
    assert.strictEqual(deposits.length, 1);
    assert.strictEqual(deposits[0].characterId, 501);
    assert.strictEqual(deposits[0].expectedSimulationRevision, 3);

    // Regression: clan market offer selectors exclude conditional sell_ads (custodyPolicy: 1) upstream
    // and accept backed shops (custodyPolicy: 0) consistently with backedOnly: true acquisition.
    const condOffer = { price: 40000, sourceType: 'afk_bot_store', sourceId: 901, town: 'Giran', conditional: true, custodyPolicy: 1, available: true, count: 1 };
    const backedOffer = { price: 50000, sourceType: 'afk_bot_store', sourceId: 900, town: 'Giran', conditional: false, custodyPolicy: 0, available: true, count: 1 };
    const seenAccepts = [];
    Market.bestOffer = (_itemId, opts = {}) => {
        seenAccepts.push(opts.accept);
        const candidates = [condOffer, backedOffer].filter(c => c.price <= (opts.budget ?? Infinity) && (!opts.accept || opts.accept(c)));
        return candidates[0] || null;
    };
    const memberPick = originals.memberOffer({ characterId: 501, currentRegion: 'Giran', adena: 100000, stats: {} }, BLOOD_MARK, 100000);
    assert.strictEqual(memberPick?.sourceId, 900, 'ClanOrderService.memberOffer skips conditional sell_ad and picks backed shop');
    assert.strictEqual(seenAccepts[seenAccepts.length - 1](condOffer), false, 'memberOffer accept rejects conditional sell_ad');
    assert.strictEqual(seenAccepts[seenAccepts.length - 1](backedOffer), true, 'memberOffer accept admits backed shop');

    // Negative control: when ONLY a conditional sell_ad exists, ClanMarketService skips with market_no_offer instead of funding a doomed errand.
    Market.bestOffer = (_itemId, opts = {}) => (!opts.accept || opts.accept(condOffer)) ? condOffer : null;
    member = { characterId: 501, name: 'Buyer', phase: 'cold', activity: 'hunting', currentRegion: 'Giran', adena: 900000,
        inventory: {}, stats: { money: [77000, 2e-5, 15000, 1200000, 4e-5, 20000, 1463] }, simulation: { revision: 4 } };
    const skippedCond = await ClanMarketService.resolveClan(clan);
    assert.strictEqual(skippedCond.reason, 'market_no_offer', 'ClanMarketService skips conditional-only board before funding clan credit');
    assert.strictEqual(acquired.length, 1, 'conditional-only offer does not dispatch acquire');
    assert.strictEqual(clanPaid, 50000, 'conditional-only offer does not spend clan treasury');

    // ColdMarketService.tryPurchase forwards backedOnly: true on clan market_errand in another town.
    {
        const Afk = invoke('GameServer/AfkTrade/AfkTradeService');
        const { BoardIndex } = require('../src/GameServer/AfkTrade/BoardIndex');
        const origBoardIndex = Afk.boardIndex;
        const origTry = ColdMarketService.acquire;
        const origUpsert = LifeState.upsertState;
        ColdMarketService.acquire = originals.acquire;
        LifeState.upsertState = async (next) => next;
        try {
            const board = new BoardIndex();
            board.put({ id: 98001, ownerId: 901, storeType: 1, custodyPolicy: 1, kind: 'sell_ad', town: 'Dion', revision: 1,
                lines: [{ lineId: 98002, selfId: BLOOD_MARK, enchant: 0, count: 1, price: 40000 }] });
            Afk.boardIndex = () => board;
            const errandState = {
                characterId: 501, name: 'Buyer', phase: 'cold', activity: 'shopping', currentRegion: 'Giran', adena: 100000,
                loc: { locX: 83396, locY: 147904, locZ: -3400 },
                inventory: {}, stats: { townVisit: { completed: true },
                    marketErrand: { selfId: BLOOD_MARK, amount: 1, town: 'Dion', purpose: 'clan', free: true, maxPrice: 60000, money: 60000, at: Date.now() } },
                simulation: { revision: 5 }
            };
            const res = await ColdMarketService.tryPurchase(errandState, { type: 'market_errand' });
            assert.strictEqual(res.bought, false);
            assert.strictEqual(res.plan, null, 'clan market_errand forwarding to another town rejects conditional-only sell_ad via backedOnly');
            assert.strictEqual(res.traveling, false);

            // Positive control on the same fixture: adding a backed shop in Dion plans Dion and dispatches travel cleanly.
            board.put({ id: 98003, ownerId: 902, storeType: 1, custodyPolicy: 0, kind: 'shop', town: 'Dion', revision: 1,
                lines: [{ lineId: 98004, selfId: BLOOD_MARK, enchant: 0, count: 1, price: 50000 }] });
            const posRes = await ColdMarketService.tryPurchase(errandState, { type: 'market_errand' });
            assert.strictEqual(posRes.plan?.town, 'Dion', 'positive control: clan market_errand plans backed Dion shop');
            assert.strictEqual(posRes.traveling, true, 'positive control: clan market_errand travels to Dion when a backed shop is listed');
        } finally {
            Afk.boardIndex = origBoardIndex;
            ColdMarketService.acquire = origTry;
            LifeState.upsertState = origUpsert;
        }
    }
    console.log('Clan market purchase by trip checks passed');
}

run().catch((error) => {
    console.error(error);
    process.exitCode = 1;
}).finally(() => {
    LifeState.cachedState = originals.cachedState;
    ColdMarketService.acquire = originals.acquire;
    ClanOrderService.marketMembers = originals.marketMembers;
    ClanOrderService.memberOffer = originals.memberOffer;
    Database.fetchItems = originals.fetchItems;
    Database.transferInventoryToClanWarehouse = originals.transfer;
    Database.upsertClanMarketDemand = originals.upsertDemand;
    Database.syncClanMarketDemandSignal = originals.syncSignal;
    Database.recordClanGoalEvent = originals.recordEvent;
    Database.advanceAutonomousClanLevel = originals.advance;
    ClanCrestService.ensureAutonomousCrest = originals.crest;
    Database.fetchClanWarehouseItems = originals.fetchWarehouse; Database.fetchClanHallAuctions = originals.fetchAuctions;
    ClanEconomy.forClan = originals.economy; Market.bestOffer = originals.bestOffer;
    Database.payClanMember = originals.payMember; LifeState.acceptNewerLifecycleRow = originals.acceptRow;
    GoalService.clanProjectionById = originals.clanProjection;
    if (originals.hallFreeAdena) invoke('GameServer/ClanHall/Policy').freeAdena = originals.hallFreeAdena;
});
