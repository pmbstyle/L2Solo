const assert = require('assert');

require('../src/Global');

const Database = require('../src/Database');
const Generics = invoke(path.actor);
const Response = invoke('GameServer/Network/Response');
const World = invoke('GameServer/World/World');
const NpcObjectIndex = require('../src/GameServer/World/NpcObjectIndex');
const InventoryMutationQueue = require('../src/GameServer/Inventory/InventoryMutationQueue');
const HennaEquip = invoke('GameServer/Network/Request/HennaEquip');
const HennaList = invoke('GameServer/Network/Request/HennaList');
const HennaItemInfo = invoke('GameServer/Network/Request/HennaItemInfo');
const HennaRemove = invoke('GameServer/World/Generics/NpcBypasses/HennaRemove');
const hennaEquipList = invoke('GameServer/Network/Response/HennaEquipList');
const hennaItemInfo = invoke('GameServer/Network/Response/HennaItemInfo');
const hennaInfo = invoke('GameServer/Network/Response/HennaInfo');

const SYMBOL_MAKER = {
    fetchId: () => 8046001,
    fetchSelfId: () => 8046,
    fetchKind: () => 'SymbolMaker',
    fetchTitle: () => 'Symbol Maker',
    fetchLocX: () => 1000,
    fetchLocY: () => 2000,
    fetchLocZ: () => -3000,
    isDead: () => false
};

const NON_SYMBOL_MAKER = {
    fetchId: () => 7001001,
    fetchSelfId: () => 7001,
    fetchKind: () => 'Merchant',
    fetchTitle: () => 'Trader',
    fetchLocX: () => 1000,
    fetchLocY: () => 2000,
    fetchLocZ: () => -3000,
    isDead: () => false
};

function buildBackpack({ dyeAmount = 0, adena = 0, adenaStacks = null, extraItems = [], totalLoad = 0 } = {}) {
    const adenaEntries = Array.isArray(adenaStacks)
        ? adenaStacks.map((amt, idx) => ({ selfId: 57, amount: amt, objectId: 900 + idx }))
        : [{ selfId: 57, amount: adena, objectId: 900 }];
    const items = [
        ...adenaEntries,
        { selfId: 4445, amount: dyeAmount, objectId: 950 },
        ...extraItems
    ];
    return {
        items,
        fetchItems() { return this.items; },
        fetchTotalLoad() { return totalLoad; },
        fetchItemFromSelfId(selfId) {
            const entry = this.items.find((item) => item.selfId === Number(selfId) && item.amount > 0);
            if (!entry) return null;
            return {
                fetchId: () => entry.objectId,
                fetchAmount: () => entry.amount
            };
        },
        fetchTotalAdena() {
            return this.items
                .filter((item) => item.selfId === 57)
                .reduce((sum, item) => sum + item.amount, 0);
        },
        deleteItem(session, id, amount, callback) {
            const entry = this.items.find((item) => item.objectId === id);
            assert(entry && entry.amount >= amount, 'deleteItem must not overdraw the stack');
            entry.amount -= amount;
            callback(entry.selfId);
        }
    };
}

let nextActorId = 1234;

function buildSession({
    classId = 4, dyeAmount = 10, adena = 100000, adenaStacks = null, extraItems = [],
    locX = 1050, talk = { objectId: 8046001, selfId: 8046 },
    dead = false, storeType = 0, combat = false, actorId = null,
    maxLoad = 0, totalLoad = 0
}) {
    const id = actorId ?? nextActorId++;
    const packets = [];
    const session = {
        accountId: `headless-account-henna-${id}`,
        activeNpcTalk: talk,
        actor: {
            fetchId: () => id,
            fetchName: () => `headless-char-henna-${id}`,
            fetchClassId: () => classId,
            fetchLocX: () => locX,
            fetchLocY: () => 2000,
            fetchLocZ: () => -3000,
            fetchMaxLoad: () => maxLoad,
            isDead: () => dead,
            fetchPrivateStoreType: () => storeType,
            state: {
                fetchDead: () => dead,
                fetchCombats: () => combat,
                fetchHits: () => false,
                fetchCasts: () => false
            },
            fetchStr: () => 40,
            fetchDex: () => 30,
            fetchCon: () => 40,
            fetchInt: () => 20,
            fetchWit: () => 20,
            fetchMen: () => 20,
            backpack: buildBackpack({ dyeAmount, adena, adenaStacks, extraItems, totalLoad })
        },
        dataSendToMe: (packet) => packets.push(packet)
    };
    session.packets = packets;
    return session;
}

async function main() {
    // The full stat refresh needs a live actor; the henna hook itself is a
    // plain actor.hennaStats read inside CalculateStats, asserted via totals.
    const originalStats = Generics.calculateStats;
    Generics.calculateStats = () => {};
    // UserInfo needs a fully loaded actor; the henna flow only asserts it is sent.
    const originalUserInfo = Response.userInfo;
    Response.userInfo = () => Buffer.from([0x04]);

    const writes = [];
    const purchases = [];
    const original = {
        fetchCharacterHennas: Database.fetchCharacterHennas,
        setCharacterHenna: Database.setCharacterHenna,
        deleteCharacterHenna: Database.deleteCharacterHenna
    };
    Database.fetchCharacterHennas = () => Promise.resolve([]);
    Database.setCharacterHenna = (characterId, slot, symbolId) => {
        writes.push({ kind: 'upsert', characterId, slot, symbolId });
        return Promise.resolve();
    };
    Database.deleteCharacterHenna = (characterId, slot) => {
        writes.push({ kind: 'delete', characterId, slot });
        return Promise.resolve();
    };
    const originalWorldNpc = World.npc;
    World.npc = { spawns: [SYMBOL_MAKER, NON_SYMBOL_MAKER], grid: {} };
    NpcObjectIndex.reset(World);
    NpcObjectIndex.add(World, SYMBOL_MAKER);
    NpcObjectIndex.add(World, NON_SYMBOL_MAKER);
    const originalPurchase = World.purchaseItem;
    World.purchaseItem = (session, selfId, amount) => {
        purchases.push({ selfId, amount });
        return Promise.resolve();
    };
    const DataCache = invoke('GameServer/DataCache');
    const originalFetchItem = DataCache.fetchItemFromSelfId;
    DataCache.fetchItemFromSelfId = (selfId, callback) => callback({ template: { name: `Dye ${selfId}`, mass: 150 } });

    const drain = () => new Promise((resolve) => setImmediate(resolve));
    let HennaService;
    try {
        HennaService = invoke('GameServer/Henna/HennaService');

        // Knight (classId 4) may draw symbol 1: STR+1, CON-3, dye 4445 x10, 37000 adena.
        const session = buildSession({ classId: 4, dyeAmount: 10, adena: 37000, actorId: 1234 });
        assert.strictEqual(HennaService.drawSymbol(session, 1), true, 'valid draw must succeed');
        await drain();
        assert.deepStrictEqual(writes, [{ kind: 'upsert', characterId: 1234, slot: 1, symbolId: 1 }], 'draw must persist slot one');
        assert.deepStrictEqual(session.hennas, [1, null, null], 'session must track the drawn symbol');
        assert.strictEqual(session.actor.backpack.items.find((i) => i.selfId === 4445).amount, 0, 'dye must be consumed');
        assert.strictEqual(session.actor.backpack.items.find((i) => i.selfId === 57).amount, 0, 'adena must be consumed');
        assert.deepStrictEqual(
            session.actor.hennaStats,
            { STR: 1, DEX: 0, CON: -3, INT: 0, WIT: 0, MEN: 0 },
            'henna deltas must be applied to the actor'
        );
        assert.ok(session.packets.some((p) => p[0] === 0xe4), 'draw must refresh HennaInfo');
        assert.ok(session.packets.some((p) => p[0] === 0x04), 'draw must refresh UserInfo');
        assert.ok(session.packets.some((p) => p[0] === 0x64 && p.readInt32LE(1) === 877), 'draw must report symbol added');

        // Class tree gate: a Knight may not draw the mage-oriented symbol 7.
        const blocked = buildSession({ classId: 4, dyeAmount: 10, adena: 100000 });
        assert.strictEqual(HennaService.symbol(7).STR, 0, 'symbol 7 is not a STR symbol');
        assert.strictEqual(HennaService.drawSymbol(blocked, 7), false, 'class tree must block forbidden symbols');
        assert.ok(blocked.packets.some((p) => p[0] === 0x64 && p.readInt32LE(1) === 899), 'forbidden draw must report 899');
        assert.ok(!blocked.hennas || !blocked.hennas.some(Boolean), 'blocked draw must not fill a slot');

        // Dye amount gate.
        const noDye = buildSession({ classId: 4, dyeAmount: 9, adena: 100000 });
        assert.strictEqual(HennaService.drawSymbol(noDye, 1), false, 'nine dyes must not be enough');

        // Adena gate.
        const poor = buildSession({ classId: 4, dyeAmount: 10, adena: 36999 });
        assert.strictEqual(HennaService.drawSymbol(poor, 1), false, 'short adena must not draw');

        // Slot cap: three symbols max.
        const full = buildSession({ classId: 4, dyeAmount: 10, adena: 100000 });
        full.hennas = [1, 2, 3];
        assert.strictEqual(HennaService.drawSymbol(full, 4), false, 'a fourth symbol must be refused');
        assert.ok(full.packets.some((p) => p[0] === 0x64 && p.readInt32LE(1) === 899));

        // Packet shapes (reference layouts).
        const listPacket = hennaEquipList(7000, [
            { symbolId: 1, dyeSelfId: 4445, dyeAmount: 10, price: 5100, owned: true },
            { symbolId: 2, dyeSelfId: 4446, dyeAmount: 10, price: 5100, owned: false }
        ]);
        assert.strictEqual(listPacket[0], 0xe2);
        assert.strictEqual(listPacket.readInt32LE(1), 7000, 'E2 starts with adena');
        assert.strictEqual(listPacket.readInt32LE(5), 3, 'E2 reports three slots');
        assert.strictEqual(listPacket.readInt32LE(9), 2, 'E2 reports the symbol count');
        assert.strictEqual(listPacket.readInt32LE(13), 1, 'owned symbol exposes the id');
        assert.strictEqual(listPacket.readInt32LE(17), 4445, 'owned symbol exposes the dye');
        assert.strictEqual(listPacket.readInt32LE(33), 0, 'unowned symbol is a zero row');

        const preview = hennaItemInfo({
            fetchInt: () => 21, fetchStr: () => 40, fetchCon: () => 40,
            fetchMen: () => 20, fetchDex: () => 30, fetchWit: () => 20
        }, HennaService.symbol(1), 12345);
        assert.strictEqual(preview.readInt32LE(1), 1, 'E3 starts with the symbol id');
        assert.strictEqual(preview.readInt32LE(5), 4445);
        assert.strictEqual(preview.readInt32LE(25), 21, 'E3 writes the base INT as D');
        assert.strictEqual(preview[29], 21, 'E3 previews INT unchanged');
        assert.strictEqual(preview.readInt32LE(30), 40, 'E3 writes the base STR as D');
        assert.strictEqual(preview[34], 41, 'E3 previews STR with the +1 delta');

        const summary = buildSession({ classId: 4 });
        summary.hennas = [1, 180, null];
        summary.actor.hennaStats = { INT: 0, STR: 1, CON: -3, MEN: -4, DEX: 0, WIT: 4 };
        const infoPacket = hennaInfo(summary);
        assert.strictEqual(infoPacket[0], 0xe4);
        assert.strictEqual(infoPacket[1], 0, 'E4 writes the INT total first');
        assert.strictEqual(infoPacket[2], 1, 'E4 writes the STR total second');
        assert.strictEqual(infoPacket[3], 253, 'negative henna totals are signed bytes');
        assert.strictEqual(infoPacket.readInt32LE(7), 3, 'E4 keeps the slot count');
        assert.strictEqual(infoPacket.readInt32LE(11), 2, 'E4 counts only drawn symbols');
        assert.strictEqual(infoPacket.readInt32LE(15), 1);
        assert.strictEqual(infoPacket.readInt32LE(19), 1);
        assert.strictEqual(infoPacket.readInt32LE(23), 180);
        assert.strictEqual(infoPacket.readInt32LE(27), 180);

        // Restore places saved symbols and recomputes stats.
        Database.fetchCharacterHennas = () => Promise.resolve([{ slot: 2, symbolId: 1 }]);
        const login = buildSession({ classId: 4, dyeAmount: 0, adena: 0 });
        await HennaService.restore(login);
        assert.deepStrictEqual(login.hennas, [null, 1, null], 'restore must place saved symbols in slots');
        assert.strictEqual(login.actor.hennaStats.STR, 1, 'restore must recompute henna stats');
        assert.ok(login.packets.some((p) => p[0] === 0xe4), 'restore must refresh HennaInfo');

        // Remove requires C4 20% cancel_fee (wear_fee / 5) and refunds half the dye.
        Database.fetchCharacterHennas = original.fetchCharacterHennas;
        const unpaidRemove = buildSession({ classId: 4, dyeAmount: 0, adena: 0 });
        unpaidRemove.hennas = [null, 1, null];
        assert.strictEqual(HennaService.removeSymbol(unpaidRemove, 2), false, 'remove without cancel_fee adena must fail');
        assert.deepStrictEqual(unpaidRemove.hennas, [null, 1, null], 'failed remove must keep symbol');
        const symbol1 = HennaService.symbol(1);
        const expectedCancelFee = Math.floor(symbol1.price / 5);
        const refund = buildSession({ classId: 4, dyeAmount: 0, adena: expectedCancelFee + 100 });
        refund.hennas = [null, 1, null];
        assert.strictEqual(HennaService.removeSymbol(refund, 2), true);
        await new Promise((resolve) => setImmediate(resolve));
        assert.strictEqual(refund.actor.backpack.fetchTotalAdena(), 100, 'remove must deduct C4 20% cancel_fee');
        assert.ok(writes.some((entry) => entry.kind === 'delete' && entry.slot === 2), 'remove must persist the slot clear');
        assert.strictEqual(refund.actor.hennaStats.STR, 0, 'remove must drop the delta');
        assert.deepStrictEqual(purchases, [{ selfId: 4445, amount: 5 }], 'remove must refund half of the dye');
        assert.ok(
            refund.packets.filter((p) => p[0] === 0x64).some((p) => p.readInt32LE(1) === 53),
            'remove must report the dye refund'
        );

        // Slot count follows class ancestry, not character level (C4: 0 / 2 / 3 slots).
        const ClassProgression = invoke('GameServer/ClassProgression');
        for (const root of Object.keys(ClassProgression.firstProfMap)) {
            assert.strictEqual(HennaService.availableSlots(buildSession({ classId: Number(root) })), 0);
        }
        for (const first of Object.keys(ClassProgression.secondProfMap)) {
            const firstSession = buildSession({ classId: Number(first) });
            assert.strictEqual(HennaService.availableSlots(firstSession), 2);
        }
        for (const second of Object.values(ClassProgression.secondProfMap).flat()) {
            assert.strictEqual(HennaService.availableSlots(buildSession({ classId: second })), 3);
        }
        for (const third of Object.keys(ClassProgression.thirdClasses)) {
            assert.strictEqual(HennaService.availableSlots(buildSession({ classId: Number(third) })), 3);
        }
        const firstProfession = buildSession({ classId: 4, dyeAmount: 30, adena: 111000 });
        assert.strictEqual(HennaService.drawSymbol(firstProfession, 1), true);
        await drain();
        assert.strictEqual(HennaService.drawSymbol(firstProfession, 1), true, 'repeated symbols remain allowed');
        await drain();
        assert.strictEqual(HennaService.drawSymbol(firstProfession, 1), false, 'first profession must reject a third symbol');
        assert.strictEqual(firstProfession.actor.backpack.fetchItemFromSelfId(4445).fetchAmount(), 10, 'rejected draw must not consume dyes');
        assert.strictEqual(firstProfession.actor.backpack.fetchTotalAdena(), 37000, 'rejected draw must not consume adena');

        const capped = buildSession({ classId: 5, dyeAmount: 30, adena: 1884000 });
        capped.actor.backpack.items.find((item) => item.selfId === 4445).selfId = 4613;
        assert.strictEqual(HennaService.drawSymbol(capped, 169), true);
        await drain();
        assert.strictEqual(HennaService.drawSymbol(capped, 169), true, 'installation above the effective +5 cap remains allowed');
        await drain();
        assert.strictEqual(capped.actor.hennaStats.STR, 5, 'two STR+4 symbols must yield +5');
        assert.strictEqual(capped.actor.hennaStats.CON, -8, 'two CON-4 penalties must yield -8');
        assert.strictEqual(HennaService.drawSymbol(capped, 169), true, 'second profession supports three repeated symbols');
        await drain();
        assert.strictEqual(capped.actor.hennaStats.STR, 5);
        assert.strictEqual(capped.actor.hennaStats.CON, -12);
        assert.strictEqual(hennaInfo(capped).readInt8(2), 5, 'HennaInfo must expose the capped STR bonus');
        assert.strictEqual(hennaInfo(capped).readInt8(3), -12, 'HennaInfo must preserve the full CON penalty');
        Database.fetchCharacterHennas = () => Promise.resolve([1, 2, 3].map((slot) => ({ slot, symbolId: 169 })));
        const restoredCap = buildSession({ classId: 5, dyeAmount: 0, adena: 1000000 });
        await HennaService.restore(restoredCap);
        assert.deepStrictEqual(restoredCap.hennas, [169, 169, 169], 'restore preserves repeated symbols');
        assert.strictEqual(restoredCap.actor.hennaStats.STR, 5, 'restore must apply the cap');
        assert.strictEqual(restoredCap.actor.hennaStats.CON, -12, 'restore must preserve all penalties');
        assert.strictEqual(HennaService.removeSymbol(restoredCap, 3), true);
        await drain();
        assert.strictEqual(restoredCap.actor.hennaStats.STR, 5, 'removing one of three leaves a capped bonus');
        assert.strictEqual(restoredCap.actor.hennaStats.CON, -8);
        assert.strictEqual(HennaService.removeSymbol(restoredCap, 2), true);
        await drain();
        assert.strictEqual(restoredCap.actor.hennaStats.STR, 4, 'removing another must recompute below the cap');
        assert.strictEqual(restoredCap.actor.hennaStats.CON, -4);

        // Split Adena stacks (TON14/L2Solo#98): total 40000 across [20000, 20000] must draw cleanly
        // without destroying dyes, and insufficient split stacks [18000, 18000] must keep all 10 dyes.
        const splitPoor = buildSession({ classId: 4, dyeAmount: 10, adenaStacks: [18000, 18000] });
        assert.strictEqual(HennaService.drawSymbol(splitPoor, 1), false, 'insufficient split Adena must fail');
        assert.strictEqual(splitPoor.actor.backpack.fetchItemFromSelfId(4445).fetchAmount(), 10,
            'failed split-Adena draw must never destroy dyes');

        const splitOk = buildSession({ classId: 4, dyeAmount: 10, adenaStacks: [20000, 20000] });
        assert.strictEqual(HennaService.drawSymbol(splitOk, 1), true,
            'positive control: split Adena stacks totaling >= price must draw cleanly');
        await drain();
        assert.deepStrictEqual(splitOk.hennas, [1, null, null]);
        assert.strictEqual(splitOk.actor.backpack.fetchTotalAdena(), 3000);
        assert.strictEqual(splitOk.actor.backpack.fetchItemFromSelfId(4445), null);

        // State, Symbol Maker NPC proximity, InventoryMutationQueue, and capacity guards (TON14/L2Solo#98).
        const guardedCases = [
            ['no activeNpcTalk', buildSession({ classId: 4, dyeAmount: 10, adena: 50000, talk: null })],
            ['non-SymbolMaker NPC', buildSession({ classId: 4, dyeAmount: 10, adena: 50000, talk: { objectId: 7001001, selfId: 7001 } })],
            ['SymbolMaker out of range', buildSession({ classId: 4, dyeAmount: 10, adena: 50000, locX: 5000 })],
            ['dead actor', buildSession({ classId: 4, dyeAmount: 10, adena: 50000, dead: true })],
            ['in private store', buildSession({ classId: 4, dyeAmount: 10, adena: 50000, storeType: 1 })],
            ['in combat', buildSession({ classId: 4, dyeAmount: 10, adena: 50000, combat: true })],
            ['active trade', Object.assign(buildSession({ classId: 4, dyeAmount: 10, adena: 50000 }), { activeTrade: {} })],
            ['active enchant', Object.assign(buildSession({ classId: 4, dyeAmount: 10, adena: 50000 }), { activeEnchantItem: { itemId: 1 } })]
        ];
        for (const [label, s] of guardedCases) {
            s.hennas = [1, null, null];
            assert.strictEqual(HennaService.drawSymbol(s, 1), false, `drawSymbol must reject ${label}`);
            assert.strictEqual(HennaService.removeSymbol(s, 1), false, `removeSymbol must reject ${label}`);
            assert.strictEqual(s.hennas[0], 1, `blocked removeSymbol (${label}) must keep tattoo intact`);
        }

        // Full inventory blocks removeSymbol so tattoo is not erased without refunding dye.
        const filler = Array.from({ length: 79 }, (_, idx) => ({ selfId: 1872, amount: 1, objectId: 5000 + idx }));
        const fullBag = buildSession({ classId: 4, dyeAmount: 0, adena: 100000, extraItems: filler });
        fullBag.hennas = [1, null, null];
        assert.strictEqual(HennaService.removeSymbol(fullBag, 1), false, 'full inventory must block removeSymbol refund');
        assert.strictEqual(fullBag.hennas[0], 1, 'blocked full-bag remove must keep the tattoo');

        // Weight-limit (template.mass) check on removeSymbol: 5 refunded dyes * 150 mass = 750 load.
        const overweight = buildSession({ classId: 4, dyeAmount: 0, adena: 100000, maxLoad: 1000, totalLoad: 300 });
        overweight.hennas = [1, null, null];
        assert.strictEqual(HennaService.removeSymbol(overweight, 1), false,
            'overweight inventory must block removeSymbol using template.mass');
        assert.strictEqual(overweight.hennas[0], 1, 'blocked overweight remove must keep the tattoo');
        assert(overweight.packets.some((p) => p[0] === 0x25), 'overweight remove must emit ActionFailed');

        const withinWeight = buildSession({ classId: 4, dyeAmount: 0, adena: 100000, maxLoad: 1000, totalLoad: 250 });
        withinWeight.hennas = [1, null, null];
        assert.strictEqual(HennaService.removeSymbol(withinWeight, 1), true,
            'positive control: dye refund fitting within maxLoad must succeed');
        await drain();
        assert.deepStrictEqual(withinWeight.hennas, [null, null, null]);

        // Int32 dye-stack overflow check on removeSymbol (+5 refund against existing stack).
        const overflowDye = buildSession({ classId: 4, dyeAmount: 0x7fffffff - 4, adena: 100000 });
        overflowDye.hennas = [1, null, null];
        const purchasesBeforeOverflow = purchases.length;
        const writesBeforeOverflow = writes.length;
        assert.strictEqual(HennaService.removeSymbol(overflowDye, 1), false,
            'removeSymbol must reject dye refund exceeding Int32 max stack');
        assert.strictEqual(overflowDye.hennas[0], 1, 'Int32 overflow rejection must keep tattoo intact');
        assert.strictEqual(purchases.length, purchasesBeforeOverflow, 'Int32 overflow must not call purchaseItem');
        assert.strictEqual(writes.length, writesBeforeOverflow, 'Int32 overflow must not delete DB henna');
        assert(overflowDye.packets.some((p) => p[0] === 0x25));

        const maxExactDye = buildSession({ classId: 4, dyeAmount: 0x7fffffff - 5, adena: 100000 });
        maxExactDye.hennas = [1, null, null];
        assert.strictEqual(HennaService.removeSymbol(maxExactDye, 1), true,
            'positive control: dye refund reaching exact Int32 ceiling must succeed');
        await drain();
        assert.deepStrictEqual(maxExactDye.hennas, [null, null, null]);

        // Failed or rejected refund in World.purchaseItem must NOT delete the tattoo or emit SYSTEM_EARNED_S2_S1.
        const savedMockPurchase = World.purchaseItem;
        const failedRefundSession = buildSession({ classId: 4, dyeAmount: 0, adena: 100000 });
        failedRefundSession.hennas = [1, null, null];
        const writesBeforeFail = writes.length;
        World.purchaseItem = () => Promise.resolve(false);
        assert.strictEqual(HennaService.removeSymbol(failedRefundSession, 1), true);
        await drain();
        assert.strictEqual(failedRefundSession.hennas[0], 1, 'false refund must preserve tattoo in memory');
        assert.strictEqual(writes.length, writesBeforeFail, 'false refund must not delete tattoo in DB');
        assert.strictEqual(
            failedRefundSession.packets.some((p) => p[0] === 0x64 && p.readInt32LE(1) === 53),
            false,
            'false refund must not emit SYSTEM_EARNED_S2_S1'
        );
        assert(failedRefundSession.packets.some((p) => p[0] === 0x25), 'false refund must emit ActionFailed');

        failedRefundSession.packets.length = 0;
        World.purchaseItem = () => Promise.reject(new Error('refund_write_error'));
        assert.strictEqual(HennaService.removeSymbol(failedRefundSession, 1), true);
        await drain();
        assert.strictEqual(failedRefundSession.hennas[0], 1, 'rejected refund must preserve tattoo in memory');
        assert.strictEqual(writes.length, writesBeforeFail, 'rejected refund must not delete tattoo in DB');
        assert.strictEqual(
            failedRefundSession.packets.some((p) => p[0] === 0x64 && p.readInt32LE(1) === 53),
            false,
            'rejected refund must not emit SYSTEM_EARNED_S2_S1'
        );
        assert(failedRefundSession.packets.some((p) => p[0] === 0x25), 'rejected refund must emit ActionFailed');

        // Positive control on same session once World.purchaseItem succeeds.
        World.purchaseItem = savedMockPurchase;
        failedRefundSession.packets.length = 0;
        assert.strictEqual(HennaService.removeSymbol(failedRefundSession, 1), true);
        await drain();
        assert.deepStrictEqual(failedRefundSession.hennas, [null, null, null]);
        assert(failedRefundSession.packets.some((p) => p[0] === 0x64 && p.readInt32LE(1) === 53));

        // Pet-locked dyes are ignored by stackPlan, and a failed deleteItem emits SYSTEM_CANT_DRAW_SYMBOL.
        const petLockedDye = buildSession({ classId: 4, dyeAmount: 0, adena: 50000, extraItems: [{ selfId: 4445, amount: 10, objectId: 960, petLocked: true }] });
        assert.strictEqual(HennaService.drawSymbol(petLockedDye, 1), false, 'pet-locked dye stack must not be consumed for henna');
        assert(petLockedDye.packets.some((p) => p[0] === 0x64 && p.readInt32LE(1) === 899));

        const failingDelete = buildSession({ classId: 4, dyeAmount: 10, adena: 50000 });
        failingDelete.actor.backpack.deleteItem = () => false;
        assert.strictEqual(HennaService.drawSymbol(failingDelete, 1), false, 'failed deleteItem must fail drawSymbol');
        assert(failingDelete.packets.some((p) => p[0] === 0x64 && p.readInt32LE(1) === 899),
            'failed deleteItem must emit SYSTEM_CANT_DRAW_SYMBOL');
        assert(!failingDelete.hennas?.some(Boolean), 'failed deleteItem must not fill a henna slot');

        // Pending InventoryMutationQueue blocks drawSymbol & removeSymbol, then succeeds after release.
        const queuedSession = buildSession({ classId: 4, dyeAmount: 10, adena: 50000 });
        queuedSession.hennas = [null, 1, null];
        let releaseHennaQueue;
        const hold = InventoryMutationQueue.run(InventoryMutationQueue.target(queuedSession.actor), () => new Promise((resolve) => {
            releaseHennaQueue = resolve;
        }));
        assert.strictEqual(HennaService.drawSymbol(queuedSession, 1), false, 'pending queue must block drawSymbol');
        assert.strictEqual(HennaService.removeSymbol(queuedSession, 2), false, 'pending queue must block removeSymbol');
        releaseHennaQueue();
        await hold;
        assert.strictEqual(HennaService.removeSymbol(queuedSession, 2), true, 'positive control: removeSymbol succeeds after queue drains');
        await drain();

        // HennaEquip (0xbc), HennaList (0xba), HennaItemInfo (0xbb), and HennaRemove guards + positive controls.
        const badHennaPackets = [];
        HennaEquip({ dataSendToMe: (p) => badHennaPackets.push(p) }, Buffer.from([0xbc, 1, 0, 0, 0]));
        const shortEquipSession = buildSession({ classId: 4, dyeAmount: 10, adena: 10000 });
        HennaEquip(shortEquipSession, Buffer.from([0xbc, 1]));
        assert.strictEqual(badHennaPackets[0][0], 0x25, 'HennaEquip without actor must emit ActionFailed');
        assert(shortEquipSession.packets.some((p) => p[0] === 0x25), 'short HennaEquip buffer must emit ActionFailed');
        assert(!shortEquipSession.hennas?.some(Boolean), 'short HennaEquip buffer must leave hennas unchanged');

        HennaList({ actor: null, dataSendToMe: () => assert.fail('HennaList without actor must not send') });
        const listSession = buildSession({ classId: 4, dyeAmount: 10, adena: 10000 });
        HennaList(listSession);
        assert(listSession.packets.some((p) => p[0] === 0xe2), 'positive control: HennaList sends HennaEquipList');

        HennaItemInfo({ actor: null, dataSendToMe: () => assert.fail('HennaItemInfo without actor must not send') }, Buffer.from([0xbb, 1, 0, 0, 0]));
        const itemInfoSession = buildSession({ classId: 4, dyeAmount: 10, adena: 10000 });
        HennaItemInfo(itemInfoSession, Buffer.from([0xbb, 1]));
        assert(itemInfoSession.packets.some((p) => p[0] === 0x25), 'short HennaItemInfo buffer must emit ActionFailed');
        itemInfoSession.packets.length = 0;
        const infoBuf = Buffer.alloc(5);
        infoBuf[0] = 0xbb;
        infoBuf.writeInt32LE(1, 1);
        HennaItemInfo(itemInfoSession, infoBuf);
        assert(itemInfoSession.packets.some((p) => p[0] === 0xe3), 'positive control: valid HennaItemInfo sends preview');

        const equipBuf = Buffer.alloc(5);
        equipBuf[0] = 0xbc;
        equipBuf.writeInt32LE(1, 1);
        const packetSession = buildSession({ classId: 4, dyeAmount: 10, adena: 50000 });
        HennaEquip(packetSession, equipBuf);
        await drain();
        assert.deepStrictEqual(packetSession.hennas, [1, null, null], 'positive control: valid HennaEquip packet draws symbol');

        const remoteRemove = buildSession({ classId: 4, dyeAmount: 0, adena: 100000, talk: null });
        remoteRemove.hennas = [1, null, null];
        HennaRemove(remoteRemove, ['henna-remove', '1']);
        assert.strictEqual(remoteRemove.hennas[0], 1, 'remote henna-remove bypass without Symbol Maker must be blocked');
        assert(remoteRemove.packets.some((p) => p[0] === 0x25));

        // Negative control: when refund fails, HennaRemove must restore cancel_fee adena and NOT emit a stale 0x0f remove-list dialog.
        const adenaBeforeFailedRemove = packetSession.actor.backpack.fetchTotalAdena();
        packetSession.packets.length = 0;
        World.purchaseItem = () => Promise.resolve(false);
        HennaRemove(packetSession, ['henna-remove', '1']);
        await drain();
        assert.deepStrictEqual(packetSession.hennas, [1, null, null], 'failed refund via HennaRemove must keep tattoo');
        assert.strictEqual(packetSession.actor.backpack.fetchTotalAdena(), adenaBeforeFailedRemove,
            'failed refund via HennaRemove must restore deducted cancel_fee adena');
        assert.strictEqual(packetSession.packets.some((p) => p[0] === 0x0f), false,
            'failed refund via HennaRemove must not send remove-list HTML dialog');
        assert(packetSession.packets.some((p) => p[0] === 0x25), 'failed refund via HennaRemove must emit ActionFailed');

        // Death during async dye refund must complete removal atomically without leaking free dyes.
        const deathSession = buildSession({ classId: 4, dyeAmount: 0, adena: 100000 });
        deathSession.hennas = [1, null, null];
        let isDeadDuringRefund = false;
        deathSession.actor.isDead = () => isDeadDuringRefund;
        deathSession.actor.state.fetchDead = () => isDeadDuringRefund;
        const origDelete = deathSession.actor.backpack.deleteItem.bind(deathSession.actor.backpack);
        deathSession.actor.backpack.deleteItem = (sess, id, amount, cb) => {
            if (sess?.actor?.isDead?.()) return false;
            return origDelete(sess, id, amount, cb);
        };
        World.purchaseItem = (sess, selfId, amount, meta, onAward, targetActor) => {
            assert.strictEqual(targetActor, deathSession.actor, 'removeSymbol must target original actor');
            isDeadDuringRefund = true;
            return savedMockPurchase(sess, selfId, amount);
        };
        assert.strictEqual(HennaService.removeSymbol(deathSession, 1), true);
        await drain();
        assert.strictEqual(deathSession.actor.backpack.fetchTotalAdena(), 100000 - Math.floor(HennaService.symbol(1).price / 5),
            'cancel_fee adena must already be deducted before async dye refund');
        assert.deepStrictEqual(deathSession.hennas, [null, null, null],
            'tattoo must be cleared after paid fee + completed dye refund even if actor died mid-await');

        // Positive control: successful HennaRemove emits updated 0x0f HTML after slot clears.
        World.purchaseItem = savedMockPurchase;
        packetSession.packets.length = 0;
        HennaRemove(packetSession, ['henna-remove', '1']);
        await drain();
        assert.deepStrictEqual(packetSession.hennas, [null, null, null],
            'positive control: nearby Symbol Maker henna-remove bypass removes tattoo');
        const removeHtmlPacket = packetSession.packets.find((p) => p[0] === 0x0f);
        assert.ok(removeHtmlPacket, 'successful HennaRemove must emit updated NpcHtml (0x0f)');
        const removeHtmlText = removeHtmlPacket.subarray(5).toString('ucs2');
        assert.ok(removeHtmlText.includes('You have no tattoos drawn.'),
            `updated HennaRemove HTML should show no tattoos remaining (got: ${removeHtmlText})`);
        assert.strictEqual(removeHtmlText.includes('Slot 1:'), false,
            'updated HennaRemove HTML must not show stale Slot 1 after removal');

        // Every base stat uses the same positive-only aggregate cap.
        for (const stat of HennaService.STAT_KEYS) {
            const high = require('../data/Henna/c4-henna.json').symbols.find((symbol) => symbol[stat] === 4);
            assert(high, `C4 data must include a +4 ${stat} symbol`);
            restoredCap.hennas = [high.id, high.id, high.id];
            assert.strictEqual(HennaService.refreshHennaStats(restoredCap)[stat], 5, `${stat} aggregate bonus must be capped`);
        }
    } finally {
        Generics.calculateStats = originalStats;
        Response.userInfo = originalUserInfo;
        World.purchaseItem = originalPurchase;
        World.npc = originalWorldNpc;
        DataCache.fetchItemFromSelfId = originalFetchItem;
        Object.assign(Database, original);
    }
}

// All 10 official C4 symbol makers must be defined, spawned, and offer the henna bypass.
const fs = require('fs');
[
    ...require('../data/Npcs/c4_symbol_makers.json'),
    ...require('../data/Npcs/c4_goddard_rune.json').filter((npc) => npc.selfId === 8264 || npc.selfId === 8308)
].forEach((npc) => {
    assert.strictEqual(npc.template.kind, 'SymbolMaker', `npc ${npc.selfId} should be a SymbolMaker`);
    assert.ok(npc.template.name, `npc ${npc.selfId} should have a name`);
    const html = fs.readFileSync(`data/Html/${npc.selfId}.html`, 'utf8');
    assert.ok(html.includes('bypass -h henna"'), `symbol maker ${npc.selfId} dialog should offer the henna bypass`);
    assert.ok(html.includes('bypass -h henna-remove"'), `symbol maker ${npc.selfId} dialog should offer tattoo removal`);
});
const symbolMakerSpawns = [
    ...require('../data/Npcs/Spawns/c4_symbol_makers.json').flatMap((region) => region.spawns),
    ...require('../data/Npcs/Spawns/c4_goddard_rune.json').flatMap((region) => region.spawns)
];
for (let selfId = 8046; selfId <= 8053; selfId++) {
    assert.ok(symbolMakerSpawns.some((spawn) => spawn.selfId === selfId), `symbol maker ${selfId} should have a spawn spot`);
}

// Drawn dyes must move real combat stats: CalculateStats reads actor.hennaStats
// as base, so a +STR/-CON symbol must lift pAtk and sink maxHp, maxCp, and maxLoad.
function verifyHennaStatEffects() {
    const HennaService = invoke('GameServer/Henna/HennaService');
    const Formulas = invoke('GameServer/Formulas');
    const symbols = require('../data/Henna/c4-henna.json').symbols;
    const strong = symbols.find((symbol) => symbol.STR > 0 && symbol.CON < 0);
    const swift = symbols.find((symbol) => symbol.DEX > 0 && symbol.STR <= 0);
    assert.ok(strong && swift, 'c4 henna data should carry a STR/CON symbol and a DEX symbol');

    const fighter = {
        level: 20,
        classId: 1,
        hp: 100,
        mp: 100,
        cp: 0,
        effects: {},
        hennaStats: {},
        fetchLevel() { return this.level; },
        fetchClassId() { return this.classId; },
        fetchCon() { return 43; },
        fetchMen() { return 25; },
        fetchStr() { return 40; },
        fetchDex() { return 30; },
        fetchInt() { return 21; },
        fetchWit() { return 11; },
        fetchHp() { return this.hp; },
        fetchMp() { return this.mp; },
        fetchCp() { return this.cp; },
        fetchMaxHp() { return this.maxHp; },
        fetchMaxMp() { return this.maxMp; },
        fetchMaxCp() { return this.maxCp; },
        fetchPAtk() { return 4; },
        fetchMAtk() { return 6; },
        fetchPDef() { return 80; },
        fetchMDef() { return 41; },
        fetchAccur() { return 0; },
        fetchEvasion() { return 0; },
        fetchCritical() { return 40; },
        fetchAtkSpd() { return 300; },
        fetchWalkSpd() { return 80; },
        fetchRunSpd() { return 115; },
        isSpellcaster() { return 0; },
        setMaxHp(value) { this.maxHp = value; },
        setHp(value) { this.hp = value; },
        setMaxMp(value) { this.maxMp = value; },
        setMp(value) { this.mp = value; },
        setMaxCp(value) { this.maxCp = value; },
        setCp(value) { this.cp = value; },
        setMaxLoad(value) { this.maxLoad = value; },
        setLoad(value) { this.load = value; },
        setCollectivePAtk(value) { this.collectivePAtk = value; },
        setCollectiveMAtk(value) { this.collectiveMAtk = value; },
        setCollectivePDef(value) { this.collectivePDef = value; },
        setCollectiveMDef(value) { this.collectiveMDef = value; },
        setCollectiveAccur(value) { this.collectiveAccur = value; },
        setCollectiveEvasion(value) { this.collectiveEvasion = value; },
        setCollectiveCritical(value) { this.collectiveCritical = value; },
        setCollectiveAtkSpd(value) { this.collectiveAtkSpd = value; },
        setCollectiveCastSpd(value) { this.collectiveCastSpd = value; },
        setCollectiveWalkSpd(value) { this.collectiveWalkSpd = value; },
        setCollectiveRunSpd(value) { this.collectiveRunSpd = value; },
        backpack: {
            fetchTotalArmorBonusMp: () => 0,
            fetchTotalLoad: () => 0,
            fetchTotalWeaponPAtk: () => 120,
            fetchTotalWeaponMAtk: () => 6,
            fetchTotalArmorPDef: () => 76,
            fetchTotalArmorMDef: () => 41,
            fetchTotalWeaponAccur: () => 0,
            fetchTotalArmorEvasion: () => 0,
            fetchTotalWeaponCritical: () => 40,
            fetchTotalWeaponAtkSpd: () => 300
        }
    };

    const session = { hennas: [null, null, null], actor: fighter };
    invoke(path.actor).calculateStats(session, fighter);
    const baseline = {
        pAtk: fighter.collectivePAtk,
        critical: fighter.collectiveCritical,
        maxHp: fighter.maxHp,
        maxCp: fighter.maxCp,
        maxLoad: fighter.maxLoad
    };
    assert.strictEqual(baseline.pAtk, Math.round(Formulas.calcPAtk(20, 40, 120)), 'plain pAtk should match the sourced formula');

    // A +STR/-CON symbol must flow through CalculateStats as a base-stat rewrite:
    // pAtk equals the formula recomputed with the tattooed STR, hp/cp/load sink.
    session.hennas = [strong.id, null, null];
    const totals = HennaService.refreshHennaStats(session);
    assert.strictEqual(totals.STR, strong.STR, `${strong.name} should add its STR delta`);
    assert.strictEqual(totals.CON, strong.CON, `${strong.name} should add its CON delta`);
    assert.strictEqual(
        fighter.collectivePAtk,
        Math.round(Formulas.calcPAtk(20, 40 + strong.STR, 120)),
        `${strong.name} (+STR) should lift pAtk to the tattooed formula value`
    );
    assert.ok(fighter.maxHp < baseline.maxHp, `${strong.name} (-CON) must sink maxHp`);
    assert.ok(fighter.maxCp < baseline.maxCp, `${strong.name} (-CON) must sink maxCp`);
    assert.ok(fighter.maxLoad < baseline.maxLoad, `${strong.name} (-CON) must sink maxLoad`);

    // DEX symbols are read by the combat formulas too (critical scales 4 per DEX).
    session.hennas = [swift.id, null, null];
    HennaService.refreshHennaStats(session);
    assert.ok(
        fighter.collectiveCritical > baseline.critical,
        `${swift.name} (+DEX) must lift critical rate above the base ${baseline.critical}`
    );

    // Two drawn symbols stack additively, and clearing the slots restores the baseline.
    session.hennas = [strong.id, swift.id, null];
    const stacked = HennaService.refreshHennaStats(session);
    ['INT', 'STR', 'CON', 'MEN', 'DEX', 'WIT'].forEach((stat) => {
        assert.strictEqual(stacked[stat], Math.min(5, strong[stat] + swift[stat]), `stacked ${stat} totals must respect the positive cap`);
    });

    session.hennas = [169, 169, 169];
    const cappedStats = HennaService.refreshHennaStats(session);
    assert.strictEqual(cappedStats.STR, 5);
    assert.strictEqual(cappedStats.CON, -12);
    assert.strictEqual(fighter.collectivePAtk, Math.round(Formulas.calcPAtk(20, 45, 120)), 'combat formulas must use capped STR');
    const normalCon = fighter.fetchCon;
    fighter.fetchCon = () => 1;
    HennaService.refreshHennaStats(session);
    assert.strictEqual(fighter.maxHp, Formulas.calcHp(20, 1, 1), 'final CON must remain at least one despite the full penalty');
    fighter.fetchCon = normalCon;

    session.hennas = [null, null, null];
    HennaService.refreshHennaStats(session);
    assert.strictEqual(fighter.collectivePAtk, baseline.pAtk, 'removing all symbols must restore pAtk');
    assert.strictEqual(fighter.collectiveCritical, baseline.critical, 'removing all symbols must restore critical');
    assert.strictEqual(fighter.maxHp, baseline.maxHp, 'removing all symbols must restore maxHp');
    assert.strictEqual(fighter.maxCp, baseline.maxCp, 'removing all symbols must restore maxCp');
    assert.strictEqual(fighter.maxLoad, baseline.maxLoad, 'removing all symbols must restore maxLoad');
}

main().then(() => {
    verifyHennaStatEffects();
    console.log('Henna tests passed');
});
