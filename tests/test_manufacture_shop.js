const assert = require('assert');

require('../src/Global');

const Database = invoke('Database');
const DataCache = invoke('GameServer/DataCache');
const ManufactureShop = invoke('GameServer/Crafting/ManufactureShop');
const BasicAction = invoke('GameServer/Actor/Generics/BasicAction');
const Select = invoke('GameServer/Actor/Generics/Select');
const BotManager = invoke('GameServer/Bot/BotManager');
const recipeShopMakeItem = invoke('GameServer/Network/Request/RecipeShopMakeItem');
const recipeShopManagePrev = invoke('GameServer/Network/Request/RecipeShopManagePrev');
const ServerResponse = invoke('GameServer/Network/Response');
const World = invoke('GameServer/World/World');

function item(id, selfId, amount) {
    return {
        id,
        selfId,
        amount,
        fetchId: () => id,
        fetchSelfId: () => selfId,
        fetchAmount: () => amount,
        setAmount: (value) => { amount = value; },
        fetchEquipped: () => false,
        fetchClass1: () => 4,
        fetchClass2: () => 0,
        fetchSlot: () => 0
    };
}

function actor(id, items, options = {}) {
    let mp = options.mp ?? 50;
    let storeType = options.storeType ?? 0;
    let replenishes = 0;
    let destinationId = 0;
    return {
        model: {},
        backpack: {
            items,
            fetchItems() { return this.items; },
            fetchTotalAdena: () => items.find((entry) => entry.fetchSelfId() === 57)?.fetchAmount() || 0,
            fetchDwarvenCraftLevel: () => 1,
            fetchRecipeBook: () => [{ recipeId: 1 }]
        },
        fetchId: () => id,
        fetchName: () => `CraftTest${id}`,
        fetchTitle: () => '',
        fetchKarma: () => 0,
        fetchPvpFlag: () => 0,
        fetchMp: () => mp,
        fetchMaxMp: () => 100,
        setMp: (value) => { mp = value; },
        fetchPrivateStoreType: () => storeType,
        setPrivateStoreType: (value) => { storeType = value; },
        fetchDestId: () => destinationId,
        setDestId: (value) => { destinationId = value; },
        fetchLocX: () => options.x ?? 0,
        fetchLocY: () => options.y ?? 0,
        isDead: () => false,
        statusUpdateVitals: () => {},
        automation: { replenishVitals: () => { replenishes += 1; } },
        fetchReplenishes: () => replenishes
    };
}

function session(actor) {
    const packets = [];
    return {
        actor,
        packets,
        dataSendToMe: (packet) => packets.push(packet),
        dataSendToMeAndOthers: (packet) => packets.push(packet)
    };
}

const originalCraftForCustomer = Database.craftForCustomer;
const originalItems = DataCache.items;
const originalUser = World.user;
const originalOpen = ManufactureShop.open;
const originalBotSessions = BotManager.sessions;

async function run() {
    DataCache.items = [
        { selfId: 17, template: { name: 'Wooden Arrow' }, etc: { stackable: true } },
        { selfId: 57, template: { name: 'Adena' }, etc: { stackable: true } }
    ];

    const crafter = actor(100, [item(30, 57, 50)], { storeType: 5, mp: 50 });
    const customer = actor(200, [item(10, 1864, 4), item(11, 1869, 2), item(12, 57, 1000)]);
    const crafterSession = session(crafter);
    const customerSession = session(customer);
    World.user = { sessions: [crafterSession, customerSession] };
    ManufactureShop.shop(crafter).entries = [{ recipeId: 1, price: 100 }];

    const persisted = [];
    Database.craftForCustomer = (_crafterId, _customerId, exchange) => {
        persisted.push(exchange);
        return Promise.resolve({
            sources: exchange.materials.map((material) => ({ id: material.id, amount: 0 })),
            product: exchange.product ? { id: 1017, amount: exchange.product.amount } : null,
            customerAdena: { id: 12, amount: 900 },
            crafterAdena: { id: 30, amount: 150 }
        });
    };

    assert.strictEqual(ManufactureShop.makeInfo(customerSession, 100, 1), true, 'Customer should receive native manufacture make-info for an advertised recipe');
    assert.strictEqual(customerSession.packets.at(-1)[0], 0xda, 'Manufacture make-info must use C4 RecipeShopItemInfo');
    assert.strictEqual(customerSession.packets.at(-1).readInt32LE(17), -1, 'Make-info must report pending C4 status');

    assert.strictEqual(await ManufactureShop.craft(customerSession, 100, 1, () => 0), true, 'A nearby customer with materials and Adena must craft through the dwarf');
    assert.strictEqual(crafter.fetchMp(), 20, 'Dwarf MP must be charged for a manufacture order');
    assert.strictEqual(crafter.fetchReplenishes(), 1, 'A manufacture order must restart normal MP regeneration for a standing crafter');
    assert.strictEqual(customer.backpack.fetchItems().find((entry) => entry.fetchSelfId() === 57).fetchAmount(), 900, 'Customer must pay the advertised fee');
    assert.strictEqual(crafter.backpack.fetchItems().find((entry) => entry.fetchSelfId() === 57).fetchAmount(), 150, 'Dwarf must receive the advertised fee');
    assert.strictEqual(customer.backpack.fetchItems().find((entry) => entry.fetchId() === 1017)?.fetchAmount(), 500, 'Customer must receive the crafted product');
    assert.strictEqual(persisted[0].price, 100, 'The durable exchange must include the advertised fee');
    assert.strictEqual(customerSession.packets.at(-1)[0], 0xda, 'Manufacture result must use C4 RecipeShopItemInfo');
    assert.strictEqual(customerSession.packets.at(-1).readInt32LE(17), 1, 'Successful manufacture must report status 1');

    const stationCrafter = actor(101, [item(31, 57, 50)], { storeType: 5, mp: 1 });
    const stationCustomer = actor(201, [item(13, 1864, 4), item(14, 1869, 2), item(15, 57, 1000)]);
    const stationSession = session(stationCrafter);
    stationSession.accountId = 'bot_craft_27';
    const stationCustomerSession = session(stationCustomer);
    World.user = { sessions: [stationSession, stationCustomerSession] };
    ManufactureShop.shop(stationCrafter).entries = [{ recipeId: 1, price: 100 }];
    assert.strictEqual(await ManufactureShop.craft(stationCustomerSession, 101, 1, () => 0), true, 'A public craft station must accept orders even when its displayed MP is low');
    assert.strictEqual(stationCrafter.fetchMp(), 1, 'A public craft station must retain its MP after a customer order');
    assert.strictEqual(persisted.at(-1).crafterMp, 1, 'A public craft station must persist unchanged MP for the order');

    const packet = Buffer.alloc(13);
    packet[0] = 0xb6;
    packet.writeInt32LE(100, 1);
    packet.writeInt32LE(1, 5);
    await recipeShopMakeItem(customerSession, packet);
    assert.strictEqual(customerSession.packets.at(-2)[0], 0xda, 'Opcode 0xB6 must dispatch native manufacture crafting');

    customerSession.viewedPrivateStoreSeller = crafter;
    recipeShopManagePrev(customerSession);
    assert.strictEqual(customerSession.packets.at(-1)[0], 0xd9, 'Opcode 0xB7 must return the customer to the native manufacture list');

    customer.setPrivateStoreType(1);
    assert.strictEqual(await ManufactureShop.craft(customerSession, 100, 1, () => 0), false, 'A customer with an active private store must not manufacture items');
    assert.strictEqual(persisted.length, 2, 'Rejected store-mode customer must not enter the durable exchange');
    customer.setPrivateStoreType(0);

    const list = ServerResponse.recipeShopSellList(crafter, customer);
    assert.strictEqual(list[0], 0xd9, 'Manufacture window must use C4 RecipeShopSellList');
    assert.strictEqual(list.readInt32LE(1), 100, 'Manufacture list must identify its crafter');
    assert.strictEqual(list.readInt32LE(17), 1, 'Manufacture list must advertise configured recipes');

    BotManager.sessions = [{ actor: crafter, plan: 'merchant' }];
    customerSession.packets.length = 0;
    Select(customerSession, customer, { id: crafter.fetchId() });
    Select(customerSession, customer, { id: crafter.fetchId() });
    assert.strictEqual(customerSession.packets.at(-1)[0], 0xd9, 'A merchant-plan bot with manufacture type must open the C4 recipe list, not a generic sale window');
    assert.strictEqual(customerSession.packets.at(-2)[0], 0x25, 'Opening a manufacture list must end the interaction before the C4 window opens');
    assert(!customerSession.packets.some((entry) => entry[0] === 0xdb), 'Opening a manufacture list must not resend its world-state title packet to the customer');

    const commonCrafter = actor(300, []);
    commonCrafter.backpack.fetchRecipeBook = (_actor, type) => type === 'common' ? [{ recipeId: 303 }] : [];
    ManufactureShop.shop(commonCrafter).type = 'common';
    const commonManageList = ServerResponse.recipeShopManageList(commonCrafter);
    assert.strictEqual(commonManageList.readInt32LE(1), 1, 'General Manufacture must identify the common-recipe book to the C4 client');

    const opened = [];
    ManufactureShop.open = (_session, type) => { opened.push(type); return true; };
    const actionActor = { effects: {}, isDead: () => false };
    const actionSession = { dataSendToMe: () => assert.fail('Known manufacture action must not fail') };
    BasicAction(actionSession, actionActor, { actionId: 37 });
    BasicAction(actionSession, actionActor, { actionId: 51 });
    assert.deepStrictEqual(opened, ['dwarven', 'common'], 'C4 Actions must dispatch Dwarven and General Manufacture to their matching shops');
    ManufactureShop.open = originalOpen;

    // ManufactureShop.open must refuse active Private Store, active trade, mounted, combat/cast, and missing craft skill
    {
        const AfkTrade = invoke('GameServer/AfkTrade/AfkTradeService');
        const origAfkFind = AfkTrade.findOwnerProjection;
        const origAfkStop = AfkTrade.stop;
        const origUserInfo = ServerResponse.userInfo;
        const origCharInfo = ServerResponse.charInfo;
        AfkTrade.findOwnerProjection = () => null;
        ServerResponse.userInfo = () => Buffer.alloc(0);
        ServerResponse.charInfo = () => Buffer.alloc(0);
        try {
            const makeCandidate = (opts = {}) => {
                const a = actor(opts.id ?? 400, [], { storeType: opts.storeType ?? 0 });
                a.fetchMounted = () => !!opts.mounted;
                a.state = {
                    fetchSeated: () => false, setSeated: () => {},
                    fetchCasts: () => !!opts.casts, fetchHits: () => !!opts.hits, fetchCombats: () => !!opts.combats
                };
                a.backpack.fetchDwarvenCraftLevel = () => opts.level ?? 1;
                a.backpack.fetchCommonCraftLevel = () => opts.level ?? 1;
                const s = session(a);
                if (opts.trade) s.activeTrade = { state: 'committing' };
                return s;
            };
            assert.strictEqual(ManufactureShop.open(makeCandidate({ storeType: 1 }), 'dwarven'), false, 'Active sell store must block ManufactureShop.open');
            assert.strictEqual(ManufactureShop.open(makeCandidate({ storeType: 3 }), 'dwarven'), false, 'Active buy store must block ManufactureShop.open');
            assert.strictEqual(ManufactureShop.open(makeCandidate({ trade: true }), 'dwarven'), false, 'Active trade must block ManufactureShop.open');
            assert.strictEqual(ManufactureShop.open(makeCandidate({ mounted: true }), 'dwarven'), false, 'Mounted actor must block ManufactureShop.open');
            assert.strictEqual(ManufactureShop.open(makeCandidate({ casts: true }), 'dwarven'), false, 'Casting actor must block ManufactureShop.open');
            assert.strictEqual(ManufactureShop.open(makeCandidate({ level: 0 }), 'dwarven'), false, 'Zero craft level must block ManufactureShop.open');
            const activeMfgSession = makeCandidate({ storeType: ManufactureShop.MANUFACTURE, level: 1 });
            assert.strictEqual(ManufactureShop.open(activeMfgSession, 'dwarven'), true, 'Active manufacture shop must be able to reopen manage window');
            assert.strictEqual(activeMfgSession.actor.fetchPrivateStoreType(), ManufactureShop.MANUFACTURE_MANAGE);
            const idleSession = makeCandidate({ level: 1 });
            assert.strictEqual(ManufactureShop.open(idleSession, 'dwarven'), true, 'Idle skilled dwarf must open ManufactureShop');
            assert.strictEqual(idleSession.actor.fetchPrivateStoreType(), ManufactureShop.MANUFACTURE_MANAGE);

            // publish() must enforce canManage (e.g., combat) and MAX_INT32 price cap
            const pubCombat = makeCandidate({ storeType: ManufactureShop.MANUFACTURE_MANAGE, combats: true });
            assert.strictEqual(ManufactureShop.publish(pubCombat, [{ recipeId: 1, price: 100 }]), false, 'Combat must block ManufactureShop.publish');
            const pubOverPrice = makeCandidate({ storeType: ManufactureShop.MANUFACTURE_MANAGE });
            assert.strictEqual(ManufactureShop.publish(pubOverPrice, [{ recipeId: 1, price: 0x80000000 }]), false, 'Price above MAX_INT32 must block ManufactureShop.publish');

            // Async AfkTrade.stop path: success, rejection handled cleanly (ActionFailed, no unhandled rejection), and leaving session
            AfkTrade.findOwnerProjection = () => ({ ownerId: 391 });
            AfkTrade.stop = async () => {};
            const afkOkSession = makeCandidate({ id: 391, level: 1 });
            assert.strictEqual(await ManufactureShop.open(afkOkSession, 'dwarven'), true, 'Async AfkTrade.stop success opens ManufactureShop');
            assert.strictEqual(afkOkSession.actor.fetchPrivateStoreType(), ManufactureShop.MANUFACTURE_MANAGE);

            AfkTrade.stop = async () => { throw new Error('afk stop boom'); };
            const afkFailSession = makeCandidate({ id: 392, level: 1 });
            assert.strictEqual(await ManufactureShop.open(afkFailSession, 'dwarven'), false, 'Async AfkTrade.stop rejection returns false cleanly');
            assert.strictEqual(afkFailSession.packets.at(-1)[0], 0x25, 'Async AfkTrade.stop rejection sends ActionFailed');

            const afkLeaveSession = makeCandidate({ id: 393, level: 1 });
            AfkTrade.stop = async () => { afkLeaveSession.characterLeaving = true; throw new Error('afk stop boom'); };
            assert.strictEqual(await ManufactureShop.open(afkLeaveSession, 'dwarven'), false);
            assert.strictEqual(afkLeaveSession.packets.length, 0, 'Leaving session receives no packets after AfkTrade.stop rejection');
        } finally {
            AfkTrade.findOwnerProjection = origAfkFind;
            AfkTrade.stop = origAfkStop;
            ServerResponse.userInfo = origUserInfo;
            ServerResponse.charInfo = origCharInfo;
        }
    }

    // RecipeShopSellList & RecipeShopManageList must bound oversized values via WireD.bounded
    {
        const richCustomer = actor(401, [item(4011, 57, 0x180000000)]);
        const boundedSell = ServerResponse.recipeShopSellList(crafter, richCustomer);
        assert.strictEqual(boundedSell.readUInt32LE(13), 0xffffffff, 'RecipeShopSellList must saturate oversized Adena via WireD.bounded');
        const bigPriceCrafter = actor(402, []);
        ManufactureShop.shop(bigPriceCrafter).entries = [{ recipeId: 1, price: 0x180000000 }];
        const boundedManage = ServerResponse.recipeShopManageList(bigPriceCrafter);
        assert.strictEqual(boundedManage[0], 0xd8);
        assert.strictEqual(boundedManage.readUInt32LE(37), 0xffffffff, 'RecipeShopManageList must saturate oversized price via WireD.bounded');
    }

    // ManufactureShop.craft must reject customer slot overflow, weight overflow, and crafter Adena MAX_INT32 overflow
    {
        const richCrafter = actor(410, [item(4101, 57, 2147483600)], { storeType: 5, mp: 100 });
        const richCrafterSession = session(richCrafter);
        ManufactureShop.shop(richCrafter).entries = [{ recipeId: 1, price: 100 }];
        const payer = actor(411, [item(4111, 1864, 10), item(4112, 1869, 10), item(4113, 57, 500)]);
        const payerSession = session(payer);
        World.user = { sessions: [richCrafterSession, payerSession] };
        assert.strictEqual(await ManufactureShop.craft(payerSession, 410, 1, () => 0), false, 'Crafter Adena MAX_INT32 overflow must be rejected');

        // Customer at 80/80 slots when materials + Adena are not fully depleted must be rejected
        const okCrafter = actor(412, [item(4121, 57, 100)], { storeType: 5, mp: 100 });
        const okCrafterSession = session(okCrafter);
        ManufactureShop.shop(okCrafter).entries = [{ recipeId: 1, price: 100 }];
        const fullBag = [item(4131, 1864, 10), item(4132, 1869, 10), item(4133, 57, 500)];
        for (let i = 0; i < 77; i += 1) fullBag.push(item(4200 + i, 5000 + i, 1));
        const fullCustomer = actor(413, fullBag);
        fullCustomer.fetchRace = () => 0;
        const fullCustomerSession = session(fullCustomer);
        World.user = { sessions: [okCrafterSession, fullCustomerSession] };
        assert.strictEqual(await ManufactureShop.craft(fullCustomerSession, 412, 1, () => 0), false, 'Customer at 80/80 slots must be rejected');

        // Weight overflow check via real DataCache template.mass shape (and reducing-weight craft allowed while overweight)
        const prevProdMass = DataCache.items[0].template.mass;
        try {
            DataCache.items[0].template.mass = 10;
            const heavyCustomer = actor(414, [item(4141, 1864, 4), item(4142, 1869, 2), item(4143, 57, 500)]);
            heavyCustomer.fetchMaxLoad = () => 100;
            heavyCustomer.backpack.fetchTotalLoad = () => 0;
            const heavyCustomerSession = session(heavyCustomer);
            World.user = { sessions: [okCrafterSession, heavyCustomerSession] };
            assert.strictEqual(await ManufactureShop.craft(heavyCustomerSession, 412, 1, () => 0), false, 'Overweight workshop customer must be rejected via template.mass');

            const heavyMat1 = { ...item(4151, 1864, 4), fetchMass: () => 2000 };
            const heavyMat2 = { ...item(4152, 1869, 2), fetchMass: () => 1000 };
            const reducingCustomer = actor(415, [heavyMat1, heavyMat2, item(4153, 57, 500)]);
            reducingCustomer.fetchMaxLoad = () => 100;
            reducingCustomer.backpack.fetchTotalLoad = () => 10000;
            const reducingCustomerSession = session(reducingCustomer);
            World.user = { sessions: [okCrafterSession, reducingCustomerSession] };
            assert.strictEqual(await ManufactureShop.craft(reducingCustomerSession, 412, 1, () => 0), true, 'Weight-reducing workshop craft succeeds even while overweight');
        } finally {
            if (prevProdMass === undefined) delete DataCache.items[0].template.mass;
            else DataCache.items[0].template.mass = prevProdMass;
        }
    }

    // Real SQLite Database.craftForCustomer checks: exact-balance Adena deletion (no ghost 0-row),
    // human equipped-material rejection, MAX_INT32 product & fee caps, and slot cap.
    {
        const fs = require('node:fs');
        const os = require('node:os');
        const path = require('node:path');
        const { DatabaseSync } = require('node:sqlite');
        const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'l2-mfg-shop-db-'));
        const dbPath = path.join(tmpDir, 'world.sqlite');
        const prevDbPath = options.default.Database.path;
        Database.craftForCustomer = originalCraftForCustomer;
        try {
            options.default.Database.path = dbPath;
            Database.init();
            await Database.createAccount('headless_1', 'pw');
            await Database.createCharacter('headless_1', {
                name: 'headless_char1', race: 4, classId: 53, maxHp: 500, maxMp: 500,
                sex: 0, face: 0, hair: 0, hairColor: 0, locX: 0, locY: 0, locZ: 0
            });
            await Database.createCharacter('headless_1', {
                name: 'headless_char2', race: 0, classId: 0, maxHp: 500, maxMp: 500,
                sex: 0, face: 0, hair: 0, hairColor: 0, locX: 0, locY: 0, locZ: 0
            });
            const crafterId = Number((await Database.fetchCharacterName('headless_char1'))[0].id);
            const customerId = Number((await Database.fetchCharacterName('headless_char2'))[0].id);

            // Equipped material must be rejected even for human workshop crafts
            const eqMat = Number((await Database.setItem(customerId, { selfId: 1864, name: 'Stem', amount: 5, equipped: true, slot: 0 })).insertId);
            await assert.rejects(Database.craftForCustomer(crafterId, customerId, {
                materials: [{ id: eqMat, selfId: 1864, amount: 1 }],
                product: { selfId: 17, name: 'Wooden Arrow', amount: 10, stackable: true, slot: 0 },
                crafterMp: 400, price: 0, adena: { name: 'Adena' }
            }), /customer craft material changed/);

            // Exact-balance Adena payment must DELETE the SQLite row (zero ghost 0-amount rows) and remove from memory
            const matId = Number((await Database.setItem(customerId, { selfId: 1864, name: 'Stem', amount: 4, equipped: false, slot: 0 })).insertId);
            const mat2Id = Number((await Database.setItem(customerId, { selfId: 1869, name: 'Iron Ore', amount: 2, equipped: false, slot: 0 })).insertId);
            const custAdenaId = Number((await Database.setItem(customerId, { selfId: 57, name: 'Adena', amount: 100, equipped: false, slot: 0 })).insertId);
            const craftAdenaId = Number((await Database.setItem(crafterId, { selfId: 57, name: 'Adena', amount: 50, equipped: false, slot: 0 })).insertId);

            // NaN price must reject rather than silently coercing into a free craft
            await assert.rejects(Database.craftForCustomer(crafterId, customerId, {
                materials: [{ id: matId, selfId: 1864, amount: 4 }, { id: mat2Id, selfId: 1869, amount: 2 }],
                product: { selfId: 17, name: 'Wooden Arrow', amount: 500, stackable: true, slot: 0 },
                crafterMp: 400, price: Number.NaN, adena: { name: 'Adena' }
            }), /craft_fee_overflow/);

            // Crafter Adena MAX_INT32 overflow rejected atomically
            await Database.updateItemAmount(crafterId, craftAdenaId, 2147483600);
            await assert.rejects(Database.craftForCustomer(crafterId, customerId, {
                materials: [{ id: matId, selfId: 1864, amount: 4 }, { id: mat2Id, selfId: 1869, amount: 2 }],
                product: { selfId: 17, name: 'Wooden Arrow', amount: 500, stackable: true, slot: 0 },
                crafterMp: 400, price: 100, adena: { name: 'Adena' }
            }), /craft_fee_overflow/);
            await Database.updateItemAmount(crafterId, craftAdenaId, 50);

            // Legacy 0-amount ghost Adena row with lower id must be ignored by customerAdena/crafterAdena queries
            const ghostCheckDb = new DatabaseSync(dbPath);
            try {
                ghostCheckDb.prepare("INSERT INTO items(id,selfId,name,amount,equipped,slot,characterId) VALUES (1,57,'Adena',0,0,0,?)").run(customerId);
            } finally {
                ghostCheckDb.close();
            }

            const dbCrafter = actor(crafterId, [item(craftAdenaId, 57, 50)], { storeType: 5, mp: 100 });
            const dbCustomer = actor(customerId, [item(matId, 1864, 4), item(mat2Id, 1869, 2), item(custAdenaId, 57, 100)]);
            const dbCrafterSession = session(dbCrafter);
            const dbCustomerSession = session(dbCustomer);
            World.user = { sessions: [dbCrafterSession, dbCustomerSession] };
            ManufactureShop.shop(dbCrafter).entries = [{ recipeId: 1, price: 100 }];

            assert.strictEqual(await ManufactureShop.craft(dbCustomerSession, crafterId, 1, () => 0), true, 'Exact-balance craft must succeed');
            assert.strictEqual(dbCustomer.backpack.fetchItems().some((entry) => entry.fetchSelfId() === 57), false,
                'Exact-balance Adena payment must remove Adena item from memory backpack');
            await Database.close();
            const raw = new DatabaseSync(dbPath, { readOnly: true });
            const ghostRow = raw.prepare('SELECT id, amount FROM items WHERE id = ?').get(custAdenaId);
            raw.close();
            assert.strictEqual(ghostRow, undefined, 'Exact-balance Adena payment must DELETE row from SQLite (no ghost 0-amount row)');
        } finally {
            await Database.close?.().catch(() => {});
            options.default.Database.path = prevDbPath;
            fs.rmSync(tmpDir, { recursive: true, force: true });
        }
    }

    console.log('Manufacture shop checks passed');
}

run().finally(() => {
    Database.craftForCustomer = originalCraftForCustomer;
    DataCache.items = originalItems;
    World.user = originalUser;
    ManufactureShop.open = originalOpen;
    BotManager.sessions = originalBotSessions;
}).catch((error) => {
    process.exitCode = 1;
    throw error;
});

process.on('exit', () => {
    Database.craftForCustomer = originalCraftForCustomer;
    DataCache.items = originalItems;
    ManufactureShop.open = originalOpen;
    BotManager.sessions = originalBotSessions;
});
