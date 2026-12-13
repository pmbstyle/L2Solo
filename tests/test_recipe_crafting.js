const assert = require('assert');

require('../src/Global');

const RecipeCrafting = invoke('GameServer/Crafting/RecipeCrafting');
const Database = invoke('Database');
const DataCache = invoke('GameServer/DataCache');
const recipeItemMakeInfo = invoke('GameServer/Network/Request/RecipeItemMakeInfo');
const recipeItemMakeSelf = invoke('GameServer/Network/Request/RecipeItemMakeSelf');

function item(id, selfId, amount, equipped = false) {
    return {
        fetchId: () => id,
        fetchSelfId: () => selfId,
        fetchAmount: () => amount,
        fetchEquipped: () => equipped,
        fetchClass1: () => 4,
        fetchClass2: () => 0,
        fetchSlot: () => 0,
        fetchKind: () => 'Other.Material',
        setAmount: (value) => { amount = value; }
    };
}

function session(options = {}) {
    const recipeId = options.recipeId ?? 1;
    const items = options.items || [item(10, 1864, 4), item(11, 1869, 2)];
    const deleted = [];
    const packets = [];
    let mp = options.mp ?? 50;
    const actor = {
        fetchId: () => 99,
        isDead: () => false,
        fetchPrivateStoreType: () => 0,
        fetchMp: () => mp,
        fetchMaxMp: () => 100,
        setMp: (value) => { mp = value; },
        statusUpdateVitals: () => {},
        backpack: {
            items,
            fetchDwarvenCraftLevel: () => options.craftLevel ?? 1,
            fetchCommonCraftLevel: () => 1,
            fetchRecipeBook: (_actor, type) => type === 'dwarven' && options.learned !== false ? [{ recipeId }] : [],
            hasRecipe: (_actor, knownRecipeId) => options.learned !== false && Number(knownRecipeId) === recipeId,
            fetchItems() { return this.items; },
            deleteItem: (_session, id, amount) => {
                const target = actor.backpack.items.find((candidate) => candidate.fetchId() === id);
                assert(target, 'Craft may consume only an existing material stack');
                assert(target.fetchAmount() >= amount, 'Craft may never over-consume a material stack');
                target.setAmount(target.fetchAmount() - amount);
                deleted.push({ id, amount });
            }
        }
    };
    return { actor, items, deleted, packets, fetchMp: () => mp, dataSendToMe: (packet) => packets.push(packet) };
}

DataCache.items = [
    { selfId: 17, template: { name: 'Wooden Arrow' }, etc: { stackable: true } },
    { selfId: 3846, template: { name: 'Craft Test Product' }, etc: { stackable: false } }
];

const originalCraftInventoryItems = Database.craftInventoryItems;
const persisted = [];
Database.craftInventoryItems = (_characterId, exchange) => {
    persisted.push(exchange);
    return Promise.resolve({
        sources: exchange.materials.map((material) => ({ id: material.id, amount: 0 })),
        product: exchange.product ? { id: 1000 + exchange.product.selfId, amount: exchange.product.amount } : null
    });
};

async function run() {
    const successful = session();
    assert.strictEqual(await RecipeCrafting.craftSelf(successful, 1, () => 0), true, 'Known recipe with all materials must craft');
    assert.deepStrictEqual(successful.deleted, [], 'Craft may not mutate inventory before the durable exchange commits');
    assert.strictEqual(successful.fetchMp(), 20, 'Successful craft must consume the recipe MP');
    assert.strictEqual(successful.actor.backpack.items.find((entry) => entry.fetchId() === 1017)?.fetchAmount(), 500, 'Successful craft must award the sourced product and count');
    assert.strictEqual(persisted.at(-1).product.selfId, 17, 'Successful craft must persist its product in the same exchange');
    assert.strictEqual(successful.packets.at(-1)[0], 0xd7, 'Craft must end with C4 RecipeItemMakeInfo');
    assert.strictEqual(successful.packets.at(-1).readInt32LE(17), 1, 'Successful craft result must report status 1');

    const failedRoll = session({ recipeId: 322, craftLevel: 2, mp: 100, items: [item(12, 3845, 1)] });
    assert.strictEqual(await RecipeCrafting.craftSelf(failedRoll, 322, () => 0.999), false, 'A failed chance roll must not create an item');
    assert.strictEqual(failedRoll.fetchMp(), 0, 'Failed craft still consumes MP');
    assert.strictEqual(failedRoll.actor.backpack.items.length, 0, 'Failed craft still consumes its persisted materials');
    assert.strictEqual(failedRoll.actor.backpack.items.some((entry) => entry.fetchId() === 4846), false, 'Failed craft must not create the product');
    assert.strictEqual(failedRoll.packets.at(-1).readInt32LE(17), 0, 'Failed craft result must report status 0');

    const missingMaterial = session({ items: [item(10, 1864, 3), item(11, 1869, 2)] });
    assert.strictEqual(await RecipeCrafting.craftSelf(missingMaterial, 1, () => 0), false, 'Craft without every material must be rejected');
    assert.strictEqual(missingMaterial.deleted.length, 0, 'Rejected craft must not partially consume materials');
    assert.strictEqual(missingMaterial.fetchMp(), 50, 'Rejected craft must not consume MP');

    const unknownRecipe = session({ learned: false });
    assert.strictEqual(await RecipeCrafting.craftSelf(unknownRecipe, 1, () => 0), false, 'Unlearned recipes must be rejected');
    assert.strictEqual(unknownRecipe.deleted.length, 0, 'Unlearned recipe must not change inventory');

    const rejectedCommit = session();
    Database.craftInventoryItems = () => Promise.reject(new Error('database unavailable'));
    assert.strictEqual(await RecipeCrafting.craftSelf(rejectedCommit, 1, () => 0), false, 'A failed durable exchange must reject the craft');
    assert.strictEqual(rejectedCommit.fetchMp(), 50, 'A failed durable exchange must not consume MP in memory');
    assert.strictEqual(rejectedCommit.actor.backpack.items.length, 2, 'A failed durable exchange must not consume materials in memory');
    Database.craftInventoryItems = (_characterId, exchange) => {
        persisted.push(exchange);
        return Promise.resolve({
            sources: exchange.materials.map((material) => ({ id: material.id, amount: 0 })),
            product: exchange.product ? { id: 1000 + exchange.product.selfId, amount: exchange.product.amount } : null
        });
    };

    const packetSession = session();
    const packet = Buffer.alloc(5);
    packet[0] = 0xaf;
    packet.writeInt32LE(1, 1);
    await recipeItemMakeSelf(packetSession, packet);
    assert.strictEqual(packetSession.packets.at(-1)[0], 0xd7, 'Opcode 0xAF must dispatch self-crafting');

    const infoSession = session();
    const infoPacket = Buffer.alloc(5);
    infoPacket[0] = 0xae;
    infoPacket.writeInt32LE(1, 1);
    recipeItemMakeInfo(infoSession, infoPacket);
    assert.strictEqual(infoSession.packets.at(-1)[0], 0xd7, 'Opcode 0xAE must open the native recipe make-info dialog');
    assert.strictEqual(infoSession.packets.at(-1).readInt32LE(17), -1, 'Recipe make-info must use the native pending status');

    // RecipeBookOpen (0xac) must reject truncated buffers cleanly without RangeError
    const recipeBookOpen = invoke('GameServer/Network/Request/RecipeBookOpen');
    const shortSession = session();
    assert.doesNotThrow(() => recipeBookOpen(shortSession, Buffer.from([0xac])));
    assert.strictEqual(shortSession.packets.at(-1)[0], 0x25, 'Short 0xAC buffer must reply ActionFailed');

    // Human state guards: active trade, active enchant, ephemeral, slot limit, weight limit, MAX_INT32 stack
    const tradeBlocked = session();
    tradeBlocked.activeTrade = { state: 'open' };
    assert.strictEqual(await RecipeCrafting.craftSelf(tradeBlocked, 1, () => 0), false, 'Active trade must block self-craft');
    const enchantBlocked = session();
    enchantBlocked.activeEnchantItem = {};
    assert.strictEqual(await RecipeCrafting.craftSelf(enchantBlocked, 1, () => 0), false, 'Active enchant must block self-craft');
    const ephemeralBlocked = session();
    ephemeralBlocked.persistenceMode = 'ephemeral';
    assert.strictEqual(await RecipeCrafting.craftSelf(ephemeralBlocked, 1, () => 0), false, 'Ephemeral session must block self-craft');

    // Slot capacity: 80/80 non-dwarf cannot add a new product slot when materials stay non-zero,
    // while Dwarf (race 4, 100 slots) succeeds at 80/100.
    const fullItems = [item(10, 1864, 10), item(11, 1869, 10)];
    for (let i = 0; i < 78; i += 1) fullItems.push(item(100 + i, 5000 + i, 1));
    const fullHuman = session({ items: fullItems });
    fullHuman.actor.fetchRace = () => 0;
    assert.strictEqual(await RecipeCrafting.craftSelf(fullHuman, 1, () => 0), false, '80/80 non-dwarf must not exceed inventory slot limit');
    const fullDwarf = session({ items: fullItems.slice() });
    fullDwarf.actor.fetchRace = () => 4;
    assert.strictEqual(await RecipeCrafting.craftSelf(fullDwarf, 1, () => 0), true, 'Dwarf at 80/100 slots must be allowed to craft');

    // Null session and characterLeaving must return false without throwing or leaking packets
    assert.strictEqual(await RecipeCrafting.craftSelf(null, 1, () => 0), false, 'Null session must return false cleanly');
    const leavingSession = session();
    leavingSession.characterLeaving = true;
    assert.strictEqual(await RecipeCrafting.craftSelf(leavingSession, 1, () => 0), false, 'Leaving session must not craft');
    assert.strictEqual(leavingSession.packets.length, 0, 'Leaving session must receive zero packets on craft rejection');

    // Weight limit: product mass read from real DataCache shape (template.mass),
    // and weight-reducing crafts still succeed while overweight.
    const prevProductMass = DataCache.items[0].template.mass;
    try {
        DataCache.items[0].template.mass = 10; // 500 arrows * 10 = 5000 mass
        const heavySession = session();
        heavySession.actor.fetchMaxLoad = () => 100;
        heavySession.actor.backpack.fetchTotalLoad = () => 0;
        assert.strictEqual(await RecipeCrafting.craftSelf(heavySession, 1, () => 0), false, 'Overweight craft must be rejected via template.mass');

        // Weight-reducing craft (materials heavier than 5000 product mass) allowed even when already overweight
        const heavyMat1 = { ...item(10, 1864, 4), fetchMass: () => 2000 };
        const heavyMat2 = { ...item(11, 1869, 2), fetchMass: () => 1000 };
        const reducingSession = session({ items: [heavyMat1, heavyMat2] });
        reducingSession.actor.fetchMaxLoad = () => 100;
        reducingSession.actor.backpack.fetchTotalLoad = () => 10000;
        assert.strictEqual(await RecipeCrafting.craftSelf(reducingSession, 1, () => 0), true, 'Weight-reducing craft must be allowed even while overweight');
    } finally {
        if (prevProductMass === undefined) delete DataCache.items[0].template.mass;
        else DataCache.items[0].template.mass = prevProductMass;
    }

    // ColdWealthCraftService must treat craft_inventory_full as an expected refusal, not an unhandled worker fault
    assert.strictEqual(
        invoke('GameServer/Bot/Economy/ColdWealthCraftService').craftRefused(new Error('craft_inventory_full')),
        true,
        'craft_inventory_full must be classified as a cold craft refusal'
    );

    // MAX_INT32 product stack overflow must be rejected before hitting SQLite
    const overflowItems = [item(10, 1864, 4), item(11, 1869, 2), item(99, 17, 2147483500)];
    const overflowSession = session({ items: overflowItems });
    assert.strictEqual(await RecipeCrafting.craftSelf(overflowSession, 1, () => 0), false, 'MAX_INT32 stack overflow must be rejected');

    // Real SQLite checks: human liveMp/validate during flush, MAX_INT32 cap, slot cap, and common skill 1320
    const fs = require('node:fs');
    const os = require('node:os');
    const path = require('node:path');
    const CharacterWriteQueue = invoke('GameServer/Persistence/CharacterWriteQueue');
    const Item = invoke('GameServer/Item/Item');
    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'l2-recipe-craft-db-'));
    const dbPath = path.join(tmpDir, 'world.sqlite');
    const prevDbPath = options.default.Database.path;
    const prevFlush = CharacterWriteQueue.flushCharacter;
    const prevItems = DataCache.items;
    Database.craftInventoryItems = originalCraftInventoryItems;
    try {
        options.default.Database.path = dbPath;
        DataCache.init({ validate: false });
        Database.init();
        await Database.createAccount('headless_1', 'pw');
        await Database.createCharacter('headless_1', {
            name: 'headless_char1', race: 0, classId: 0, maxHp: 500, maxMp: 500,
            sex: 0, face: 0, hair: 0, hairColor: 0, locX: 0, locY: 0, locZ: 0
        });
        const charId = Number((await Database.fetchCharacterName('headless_char1'))[0].id);

        // SQLite MAX_INT32 cap on craftInventoryItems
        const mat1 = Number((await Database.setItem(charId, { selfId: 1864, name: 'Stem', amount: 20, equipped: false, slot: 0 })).insertId);
        const mat2 = Number((await Database.setItem(charId, { selfId: 1869, name: 'Iron Ore', amount: 20, equipped: false, slot: 0 })).insertId);
        const arrowRow = Number((await Database.setItem(charId, { selfId: 17, name: 'Wooden Arrow', amount: 2147483500, equipped: false, slot: 0 })).insertId);
        await assert.rejects(Database.craftInventoryItems(charId, {
            materials: [{ id: mat1, selfId: 1864, amount: 4 }, { id: mat2, selfId: 1869, amount: 2 }],
            product: { selfId: 17, name: 'Wooden Arrow', amount: 500, stackable: true, slot: 0 },
            mp: 100
        }), /craft_product_overflow/);
        await Database.deleteItem(charId, arrowRow);

        // Human craftSelf: spending MP below recipe cost during flush must reject without refunding MP
        let liveMpVal = 50;
        const bag = {
            items: [
                new Item(mat1, { selfId: 1864, name: 'Stem', amount: 20, stackable: true, equipped: false, slot: 0 }),
                new Item(mat2, { selfId: 1869, name: 'Iron Ore', amount: 20, stackable: true, equipped: false, slot: 0 })
            ],
            fetchItems() { return this.items; },
            fetchDwarvenCraftLevel: () => 1,
            fetchCommonCraftLevel: () => 1,
            fetchRecipeBook: () => [{ recipeId: 1 }]
        };
        const liveSession = {
            accountId: 'headless_1',
            packets: [],
            dataSendToMe(p) { this.packets.push(p); },
            actor: {
                fetchId: () => charId, fetchRace: () => 0, isDead: () => false, fetchIsOnline: () => true,
                fetchPrivateStoreType: () => 0, fetchMp: () => liveMpVal, fetchMaxMp: () => 500,
                setMp: (v) => { liveMpVal = v; }, statusUpdateVitals: () => {}, backpack: bag
            }
        };
        CharacterWriteQueue.flushCharacter = async () => { liveMpVal = 5; };
        assert.strictEqual(await RecipeCrafting.craftSelf(liveSession, 1, () => 0), false, 'MP drop during flush must reject craftSelf');
        assert.strictEqual(liveMpVal, 5, 'Rejected craftSelf must not refund spent MP');

        // Human craftSelf: equipping a planned material mid-flush must abort inside validate()
        liveMpVal = 50;
        const stemItem = bag.items.find((entry) => Number(entry.fetchId()) === mat1);
        CharacterWriteQueue.flushCharacter = async () => { stemItem.setEquipped(true); };
        assert.strictEqual(await RecipeCrafting.craftSelf(liveSession, 1, () => 0), false, 'Material equipped during flush must reject craftSelf');
        stemItem.setEquipped(false);

        // Normal live craftSelf updates MP from liveMp, persists, and rebinds ItemModel
        liveMpVal = 50;
        CharacterWriteQueue.flushCharacter = async () => { liveMpVal = 40; };
        assert.strictEqual(await RecipeCrafting.craftSelf(liveSession, 1, () => 0), true, 'Valid live craftSelf must succeed');
        assert.strictEqual(liveMpVal, 10, 'liveMp inside transaction must deduct from post-flush MP (40 - 30 = 10)');
        const craftedArrow = bag.items.find((entry) => Number(entry.fetchSelfId()) === 17);
        assert(craftedArrow, 'Crafted arrow must exist in memory backpack');
        const revBefore = Number(bag.inventoryRevision || 0);
        craftedArrow.setAmount(craftedArrow.fetchAmount() + 1);
        assert.strictEqual(bag.inventoryRevision, revBefore + 1, 'Craft must rebind backpack items via Item.bindInventory');

        // Real DataCache template.mass weight enforcement in live SQLite craftSelf (Wooden Arrow mass = 6 -> 500 * 6 = 3000)
        liveMpVal = 50;
        CharacterWriteQueue.flushCharacter = async () => {};
        liveSession.actor.fetchMaxLoad = () => 500;
        assert.strictEqual(await RecipeCrafting.craftSelf(liveSession, 1, () => 0), false, 'Real DataCache template.mass must block overweight live craftSelf');
        delete liveSession.actor.fetchMaxLoad;

        // Legacy 0-amount ghost stack must not revive or bypass SQLite 80-slot capacity
        const rawDb = new (require('node:sqlite').DatabaseSync)(dbPath);
        try {
            rawDb.prepare('DELETE FROM items WHERE characterId=? AND selfId=17').run(charId);
            rawDb.prepare("INSERT INTO items(selfId,name,amount,equipped,slot,characterId) VALUES (17,'Wooden Arrow',0,0,0,?)").run(charId);
            const liveCount = rawDb.prepare('SELECT COUNT(*) AS count FROM items WHERE characterId=? AND amount > 0').get(charId).count;
            for (let i = liveCount; i < 80; i += 1) {
                rawDb.prepare("INSERT INTO items(selfId,name,amount,equipped,slot,characterId) VALUES (2,'Long Sword',1,0,0,?)").run(charId);
            }
            await assert.rejects(Database.craftInventoryItems(charId, {
                materials: [{ id: mat1, selfId: 1864, amount: 4 }, { id: mat2, selfId: 1869, amount: 2 }],
                product: { selfId: 17, name: 'Wooden Arrow', amount: 500, stackable: true, slot: 0 },
                mp: 10
            }), /craft_inventory_full/);
        } finally {
            rawDb.close();
        }

        // Economy-committed common recipe must query skill 1320 (Create Common Item), not non-existent 132
        const C4RecipeItems = invoke('GameServer/Items/C4RecipeItems');
        const EconomyCommit = invoke('GameServer/Bot/Economy/EconomyCommit');
        const ItemTemplateIndex = require('../src/GameServer/Item/ItemTemplateIndex');
        let commonRecipe = null;
        let commonProdTpl = null;
        for (let id = 1; id < 900; id += 1) {
            const candidate = C4RecipeItems.resolveByRecipeId(id);
            if (!candidate || candidate.type !== 'common') continue;
            const tpl = ItemTemplateIndex.find(DataCache.items, Number(candidate.productId));
            if (tpl) {
                commonRecipe = candidate;
                commonProdTpl = tpl;
                break;
            }
        }
        assert(commonRecipe && commonProdTpl, 'Need a common recipe with a known DataCache product template');
        await Database.createAccount('bot_common_1', 'pw');
        await Database.createCharacter('bot_common_1', {
            name: 'headless_bot1', race: 0, classId: 0, maxHp: 500, maxMp: 500,
            sex: 0, face: 0, hair: 0, hairColor: 0, locX: 0, locY: 0, locZ: 0
        });
        const botId = Number((await Database.fetchCharacterName('headless_bot1'))[0].id);
        const { DatabaseSync } = require('node:sqlite');
        await Database.close();
        const raw = new DatabaseSync(dbPath);
        raw.prepare("INSERT OR REPLACE INTO skills (characterId, selfId, name, level, passive) VALUES (?, 1320, 'Create Common Item', ?, 1)").run(botId, Math.max(1, commonRecipe.level));
        raw.prepare('INSERT OR REPLACE INTO character_recipes (characterId, recipeId, type) VALUES (?, ?, ?)').run(botId, commonRecipe.recipeId, 'common');
        raw.prepare(`INSERT OR REPLACE INTO bot_life_state
            (characterId, accountName, characterName, level, exp, sp, adena, phase, hp, maxHp, mp, maxMp, simulationRevision, statsJson, updatedAt)
            VALUES (?, 'bot_common_1', 'headless_bot1', 20, 0, 0, 0, 'cold', 500, 500, 500, 500, 0, '{}', ?)`)
            .run(botId, Date.now());
        raw.close();
        Database.init();
        const commonMats = [];
        for (const m of commonRecipe.materials) {
            const id = Number((await Database.setItem(botId, { selfId: m.selfId, name: `Mat ${m.selfId}`, amount: m.amount, equipped: false, slot: 0 })).insertId);
            commonMats.push({ id, selfId: m.selfId, amount: m.amount });
        }
        const admitted = await EconomyCommit.admit({
            characterId: botId, phase: 'cold', simulation: { revision: 0 }, timing: { lastHotAt: 0 }, stats: {}
        }, EconomyCommit.KINDS.craft);
        try {
            const commonRes = await Database.craftInventoryItems(botId, {
                materials: commonMats,
                product: {
                    selfId: commonRecipe.productId,
                    name: commonProdTpl?.template?.name || '',
                    amount: commonRecipe.productCount,
                    stackable: !!commonProdTpl?.etc?.stackable,
                    slot: commonProdTpl?.etc?.slot || 0
                },
                mp: 500 - commonRecipe.mpCost,
                economyCommand: admitted.command,
                recipeId: commonRecipe.recipeId,
                batches: 1,
                random: () => 0
            });
            assert.strictEqual(commonRes.committed, true, 'Economy-committed common craft with skill 1320 must commit');
        } finally {
            EconomyCommit.finish(botId, admitted.command);
        }
    } finally {
        CharacterWriteQueue.flushCharacter = prevFlush;
        DataCache.items = prevItems;
        await Database.close?.().catch(() => {});
        options.default.Database.path = prevDbPath;
        fs.rmSync(tmpDir, { recursive: true, force: true });
    }

    console.log('Recipe crafting checks passed');
}

run().finally(() => {
    Database.craftInventoryItems = originalCraftInventoryItems;
}).catch((error) => {
    process.exitCode = 1;
    throw error;
});

process.on('exit', () => {
    if (Database.craftInventoryItems !== originalCraftInventoryItems) {
        Database.craftInventoryItems = originalCraftInventoryItems;
    }
});
