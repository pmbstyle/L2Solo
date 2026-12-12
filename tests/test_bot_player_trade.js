const assert = require('assert');

require('../src/Global');

const Database = invoke('Database');
const Item = invoke('GameServer/Item/Item');
const BotTradeService = invoke('GameServer/Bot/BotTradeService');
const BotSocialMemory = invoke('GameServer/Bot/AI/BotSocialMemory');
const BotLootEtiquette = invoke('GameServer/Bot/AI/BotLootEtiquette');
const BotEquipmentUpgrade = invoke('GameServer/Bot/AI/BotEquipmentUpgrade');
const BotEventJournal = invoke('GameServer/Bot/AI/BotEventJournal');
const BotManager = invoke('GameServer/Bot/BotManager');
const tradeRequest = invoke('GameServer/Network/Request/TradeRequest');
const addTradeItem = invoke('GameServer/Network/Request/AddTradeItem');
const tradeDone = invoke('GameServer/Network/Request/TradeDone');

function item(id, selfId, amount, name, enchant = 0) {
    return new Item(id, {
        selfId,
        name,
        kind: 'Other.Material',
        amount,
        stackable: true,
        equipped: false,
        slot: 0,
        enchant
    });
}

function backpack(items) {
    return {
        items,
        fetchItems() { return this.items; },
        fetchItemRaw(id) { return this.items.find((entry) => Number(entry.fetchId()) === Number(id)); },
        fetchItemFromSelfId(selfId) { return this.items.find((entry) => Number(entry.fetchSelfId()) === Number(selfId)); },
        insertItem(id, selfId, data) {
            this.items.push(item(id, selfId, data.amount, data.name, data.enchant));
        }
    };
}

function actor(id, name, bag) {
    return {
        fetchId: () => id,
        fetchName: () => name,
        fetchLocX: () => 0,
        fetchLocY: () => 0,
        fetchLocZ: () => 0,
        fetchIsOnline: () => true,
        isDead: () => false,
        backpack: bag
    };
}

const playerPackets = [];
const playerItem = item(101, 1001, 2, 'Player Token', 7);
const player = {
    accountId: 'player_native_trade',
    dataSendToMe: (packet) => playerPackets.push(packet),
    actor: actor(100, 'NativeTrader', backpack([playerItem]))
};
const bot = {
    accountId: 'bot_native_trade',
    partyCompanion: true,
    followPlayerSession: player,
    actor: actor(200, 'TradeCompanion', backpack([]))
};

const original = {
    transfer: Database.transferInventoryBetweenCharacters,
    recordEvent: BotSocialMemory.recordEvent,
    resolveTrade: BotLootEtiquette.resolveTrade,
    applyBestUpgrades: BotEquipmentUpgrade.applyBestUpgrades,
    recordJournal: BotEventJournal.record,
    botTell: BotManager.botTell,
    findSessionById: BotManager.findSessionById
};
const botTellCalls = [];

(async () => {
    try {
        Database.transferInventoryBetweenCharacters = async (entries) => entries.map((entry) => ({
            ...entry,
            targetItemId: 201,
            remaining: entry.fromCharacterId === 100 ? 1 : 0
        }));
        BotSocialMemory.recordEvent = () => Promise.resolve();
        BotLootEtiquette.resolveTrade = () => null;
        BotEquipmentUpgrade.applyBestUpgrades = () => [];
        BotEventJournal.record = () => Promise.resolve();
        BotManager.botTell = (source, target, text) => botTellCalls.push({ source, target, text });
        BotManager.findSessionById = (id) => Number(id) === 200 ? bot : null;

        const requestPacket = Buffer.from([0x15, 200, 0, 0, 0]);
        tradeRequest(player, requestPacket);
        const openedTrade = player.activeTrade;
        assert(openedTrade, 'TradeRequest must attach an active trade');
        assert.strictEqual(openedTrade.botConfirmed, true, 'the virtual bot must confirm its side server-side');
        assert(playerPackets.some((packet) => packet[0] === 0x1e), 'TradeRequest must open the native trade window');

        addTradeItem(player, Buffer.from([0x16, 0, 0, 0, 0, 101, 0, 0, 0, 1, 0, 0, 0]));
        const ownTradePacket = playerPackets.find((packet) => packet[0] === 0x20);
        assert(ownTradePacket, 'AddTradeItem must echo the own trade line');
        assert.strictEqual(ownTradePacket.readUInt16LE(25), 7, 'own trade line must expose the offered item enchant level');

        tradeRequest(player, requestPacket);
        assert.strictEqual(player.activeTrade, openedTrade, 'repeated native trade requests must not discard the open trade');
        assert.strictEqual(player.activeTrade.playerItems.get(101).count, 1);

        await tradeDone(player, Buffer.from([0x17, 1, 0, 0, 0]));

        assert.strictEqual(playerItem.fetchAmount(), 1, 'confirmed trade must deduct the player item');
        assert.strictEqual(player.actor.backpack.fetchItemFromSelfId(1001).fetchAmount(), 1);
        assert.strictEqual(bot.actor.backpack.fetchItemFromSelfId(1001).fetchEnchantLevel(), 7, 'confirmed trade must preserve enchant in the bot live inventory');
        assert(playerPackets.some((packet) => packet[0] === 0x22 && packet[1] === 1), 'client must receive successful TradeDone');

        bot.actor.backpack.items = Array.from({ length: 81 }, (_, index) => item(1000 + index, 2000 + index, 1, `Full Slot ${index + 1}`));
        const capacityTrade = tradeRequest(player, requestPacket);
        assert.strictEqual(capacityTrade, undefined, 'TradeRequest handler should keep its packet-handler contract');
        addTradeItem(player, Buffer.from([0x16, 0, 0, 0, 0, 101, 0, 0, 0, 1, 0, 0, 0]));
        const tellsBeforeCapacityFailure = botTellCalls.length;
        await tradeDone(player, Buffer.from([0x17, 1, 0, 0, 0]));
        assert.strictEqual(botTellCalls.length, tellsBeforeCapacityFailure + 1, 'capacity failure should notify the player in chat');
        assert.strictEqual(botTellCalls.at(-1).target, player, 'capacity notice should target the trading player');
        assert.strictEqual(botTellCalls.at(-1).text, 'I need more inventory space to receive these items.');

        player.actor.backpack.items = Array.from({ length: 80 }, (_, index) => item(3000 + index, 4000 + index, 1, `Player Slot ${index}`));
        assert.strictEqual(BotTradeService.startBotTrade(bot, player).ok, true);
        assert.strictEqual(BotTradeService.offerBotItem(bot, 1000, 1).ok, true);
        await tradeDone(player, Buffer.from([0x17, 1, 0, 0, 0]));
        assert.strictEqual(botTellCalls.at(-1).text, 'You need more inventory space to receive these items.');
        const heavy = new Item(9901, { selfId: 1835, name: 'Soulshots', kind: 'Other.Shot',
            amount: 20, mass: 4, stackable: true, equipped: false });
        player.actor.backpack.items = [heavy];
        bot.actor.backpack.items = [];
        bot.actor.fetchMaxLoad = () => 79;
        assert(BotTradeService.startPlayerTrade(player, bot).ok);
        assert(BotTradeService.addItem(player, 9901, 20).ok);
        await tradeDone(player, Buffer.from([0x17, 1, 0, 0, 0]));
        assert.strictEqual(botTellCalls.at(-1).text, 'These items would overload me. Reduce the trade amounts.');
        assert.strictEqual(heavy.fetchAmount(), 20, 'weight refusal keeps the sender items');
        assert.strictEqual(bot.actor.backpack.items.length, 0, 'weight refusal awards nothing');

        const playerAdena = item(9902, 57, 3000000, 'Adena');
        player.actor.backpack.items = [playerAdena];
        Database.transferInventoryBetweenCharacters = async (entries) => {
            assert.strictEqual(entries.length, 1);
            assert.strictEqual(entries[0].amount, 1000000, 'the transfer must persist the full offered Adena amount');
            return entries.map(entry => ({ ...entry, targetItemId: 9903,
                remaining: playerAdena.fetchAmount() - entry.amount }));
        };
        const offerAdena = (amount) => {
            const packet = Buffer.alloc(13);
            packet[0] = 0x16;
            packet.writeInt32LE(playerAdena.fetchId(), 5);
            packet.writeInt32LE(amount, 9);
            addTradeItem(player, packet);
            return playerPackets.at(-1);
        };
        assert(BotTradeService.startPlayerTrade(player, bot).ok);
        const millionPacket = offerAdena(1000000);
        assert.strictEqual(millionPacket[0], 0x20);
        assert.strictEqual(millionPacket.readInt32LE(13), 1000000, 'the trade window must display one million Adena');
        assert.strictEqual(player.activeTrade.playerItems.get(9902).count, 1000000);
        assert.strictEqual(playerAdena.fetchAmount(), 3000000, 'offering Adena must not deduct it before confirmation');
        await tradeDone(player, Buffer.from([0x17, 1, 0, 0, 0]));
        assert.strictEqual(playerAdena.fetchAmount(), 2000000);
        assert.strictEqual(bot.actor.backpack.fetchItemFromSelfId(57).fetchAmount(), 1000000);

        assert(BotTradeService.startPlayerTrade(player, bot).ok);
        offerAdena(750000);
        assert.strictEqual(offerAdena(250000).readInt32LE(13), 1000000,
            'repeated Adena additions must accumulate above the ordinary item cap');
        BotTradeService.cancel(player, 'test_cancel', false);
        assert.strictEqual(playerAdena.fetchAmount(), 2000000, 'cancelling must keep the offered Adena');

        playerAdena.setAmount(2147483647);
        assert(BotTradeService.startPlayerTrade(player, bot).ok);
        assert.strictEqual(offerAdena(2147482647).readInt32LE(13), 2147482647,
            'large Adena offers must fit the signed 32-bit client count');
        assert.deepStrictEqual(BotTradeService.addItem(player, 9902, 1), { ok: false, reason: 'insufficient_item' },
            'large offers must still respect the minimum retained Adena');
        BotTradeService.cancel(player, 'test_cleanup', false);

        assert(BotTradeService.startBuffTrade(player, bot, { playerId: 100, providerId: 200, price: 15000 }).ok);
        assert.strictEqual(offerAdena(30000).readInt32LE(13), 15000,
            'buff payments must still be capped at the quoted price');
        BotTradeService.cancel(player, 'test_cleanup', false);

        const material = item(9904, 1864, 40000, 'Stem');
        player.actor.backpack.items = [material];
        assert(BotTradeService.startPlayerTrade(player, bot).ok);
        assert.strictEqual(BotTradeService.addItem(player, 9904, 20000).line.count, 10000,
            'the ordinary item cap must remain unchanged');
        // Reject <=0, NaN, and duplicate capped/non-stackable AddTradeItem requests
        assert.deepStrictEqual(BotTradeService.addItem(player, 9904, 0), { ok: false, reason: 'invalid_amount' });
        assert.deepStrictEqual(BotTradeService.addItem(player, 9904, -5), { ok: false, reason: 'invalid_amount' });
        assert.deepStrictEqual(BotTradeService.addItem(player, 9904, Number.NaN), { ok: false, reason: 'invalid_amount' });
        assert.deepStrictEqual(BotTradeService.addItem(player, 9904, 1), { ok: false, reason: 'insufficient_item' },
            'adding past the per-item limit must not emit a duplicate TradeOwnAdd');
        const sword = new Item(9905, { selfId: 1, name: 'Short Sword', kind: 'Weapon.Sword', amount: 1, stackable: false, equipped: false, slot: 7 });
        player.actor.backpack.items = [material, sword];
        assert.deepStrictEqual(BotTradeService.addItem(player, 9905, 2), { ok: false, reason: 'insufficient_item' });
        assert(BotTradeService.addItem(player, 9905, 1).ok);
        assert.deepStrictEqual(BotTradeService.addItem(player, 9905, 1), { ok: false, reason: 'insufficient_item' },
            're-adding an already-offered non-stackable must fail instead of echoing duplicate TradeOwnAdd');

        // Cross-player trade hijack must be rejected while bot has an open trade with player 1
        const intruder = {
            accountId: 'headless_intruder',
            dataSendToMe() {},
            actor: actor(102, 'HeadlessIntruder', backpack([]))
        };
        assert.deepStrictEqual(BotTradeService.startPlayerTrade(intruder, bot), { ok: false, reason: 'trade_active' });
        assert.deepStrictEqual(BotTradeService.startBuffTrade(intruder, bot, { playerId: 102, providerId: 200, price: 1000 }),
            { ok: false, reason: 'trade_active' });
        assert.strictEqual(player.activeTrade.state, 'open', 'original player trade must stay open');

        // PrivateStore.open must reject while an active trade is open, but succeed once expired
        const PrivateStore = invoke('GameServer/PrivateStore');
        assert.strictEqual(PrivateStore.open(player, 1), false);
        player.activeTrade.expiresAt = Date.now() - 1000;
        const origAfkFind = invoke('GameServer/AfkTrade/AfkTradeService').findOwnerProjection;
        invoke('GameServer/AfkTrade/AfkTradeService').findOwnerProjection = () => null;
        const origUserInfo = invoke('GameServer/Network/Response').userInfo;
        const origCharInfo = invoke('GameServer/Network/Response').charInfo;
        const origExMax = invoke('GameServer/Network/Response').exStorageMaxCount;
        const origManageSell = invoke('GameServer/Network/Response').privateStoreManageListSell;
        invoke('GameServer/Network/Response').userInfo = () => Buffer.alloc(0);
        invoke('GameServer/Network/Response').charInfo = () => Buffer.alloc(0);
        invoke('GameServer/Network/Response').exStorageMaxCount = () => Buffer.alloc(0);
        invoke('GameServer/Network/Response').privateStoreManageListSell = () => Buffer.alloc(0);
        let currentStore = null;
        player.actor.setPrivateStoreType = () => {};
        player.actor.fetchPrivateStore = () => currentStore;
        player.actor.setPrivateStore = (v) => { currentStore = v; };
        player.actor.state = { fetchSeated: () => false, setSeated: () => {}, fetchCasts: () => false, fetchHits: () => false };
        try {
            assert.strictEqual(PrivateStore.open(player, 1), true, 'expired trade must not block PrivateStore.open');
            assert.strictEqual(player.activeTrade, null, 'expired trade must be detached when opening PrivateStore');
        } finally {
            invoke('GameServer/AfkTrade/AfkTradeService').findOwnerProjection = origAfkFind;
            invoke('GameServer/Network/Response').userInfo = origUserInfo;
            invoke('GameServer/Network/Response').charInfo = origCharInfo;
            invoke('GameServer/Network/Response').exStorageMaxCount = origExMax;
            invoke('GameServer/Network/Response').privateStoreManageListSell = origManageSell;
        }

        // Player death via Die.js must cancel an open trade cleanly without touching BotTradeService when idle
        const fs = require('fs');
        const vm = require('vm');
        const { createRequire } = require('node:module');
        const dieFilename = require.resolve('../src/GameServer/Actor/Generics/Die.js');
        let botTradeLookups = 0;
        const dieDeps = {
            'GameServer/Network/Response': { die: () => Buffer.from([0x06]) },
            'GameServer/Effects/EffectStore': { prune() {} },
            'GameServer/Effects/EffectTicker': { clearAll() {}, refreshEffects() {} },
            'GameServer/Actor/Generics/CalculateStats': () => {},
            'GameServer/Skills/ChargeLifecycle': { clear() {} },
            'GameServer/Bot/Economy/EconomyContext': { basics: () => ({ deathHours: 1 }) },
            'GameServer/Bot/Economy/EconomicValuation': { progressStats: () => ({}), liveDeathHours: (hours) => hours },
            'GameServer/Clan/ClanAllianceService': { onDeath() {} },
            'GameServer/World/ArenaDuelService': { duelForActor: () => null, onPlayerDeath: () => false },
            'GameServer/Bot/BotTradeService': BotTradeService
        };
        const dieBox = { exports: {} };
        vm.runInNewContext(fs.readFileSync(dieFilename, 'utf8'), {
            module: dieBox,
            require: createRequire(dieFilename),
            invoke: (name) => {
                if (name === 'GameServer/Bot/BotTradeService') botTradeLookups += 1;
                return dieDeps[name] || {};
            },
            Buffer
        });
        let deadFlag = false;
        const deathPackets = [];
        const dyingActor = {
            ...actor(105, 'DyingTrader', backpack([item(1051, 1001, 1, 'Death Token', 0)])),
            isDead: () => deadFlag,
            destructor: () => {},
            fetchMounted: () => false,
            isFlying: () => false,
            effects: {},
            activeBuffs: {},
            supportReservations: {},
            state: { destructor: () => {}, setDead: (v) => { deadFlag = v; }, fetchDead: () => deadFlag }
        };
        const dyingSession = {
            accountId: 'headless_dying',
            actor: dyingActor,
            dataSendToMe: (pkt) => deathPackets.push(pkt),
            dataSendToMeAndOthers: () => {}
        };
        dyingActor.session = dyingSession;
        // Idle death must not invoke BotTradeService at all
        dieBox.exports(dyingSession, dyingActor);
        assert.strictEqual(botTradeLookups, 0, 'Die.js must skip BotTradeService lookup when no trade/negotiation is active');
        // Active trade death must cancel trade and notify player with TradeDone(false)
        deadFlag = false;
        assert(BotTradeService.startPlayerTrade(dyingSession, bot).ok);
        dieBox.exports(dyingSession, dyingActor);
        assert.strictEqual(botTradeLookups, 1, 'Die.js must invoke BotTradeService.cleanup when activeTrade is open');
        assert.strictEqual(dyingSession.activeTrade, null, 'Die.js must cancel active trade on player death');
        assert.strictEqual(bot.activeTrade, null, 'Die.js must detach partner bot trade on player death');
        assert(deathPackets.some((p) => p[0] === 0x22 && p[1] === 0), 'Die.js must send TradeDone(false) to dying player');

        // Mocked null/empty targetAmount and enchant in DB response must not coerce to 0
        {
            const pBag = backpack([item(9910, 1864, 5, 'Stem', 0), new Item(9911, { selfId: 1, name: 'Short Sword', kind: 'Weapon.Sword', amount: 1, stackable: false, equipped: false, slot: 7, enchant: 6 })]);
            const bBag = backpack([item(9920, 1864, 10, 'Stem', 0)]);
            player.actor.backpack = pBag;
            bot.actor.backpack = bBag;
            Database.transferInventoryBetweenCharacters = async (entries) => entries.map((entry, idx) => ({
                ...entry,
                targetItemId: 9950 + idx,
                targetAmount: null,
                enchant: null,
                remaining: entry.sourceItemId === 9910 ? 3 : 0
            }));
            assert(BotTradeService.startPlayerTrade(player, bot).ok);
            assert(BotTradeService.addItem(player, 9910, 2).ok);
            assert(BotTradeService.addItem(player, 9911, 1).ok);
            assert((await BotTradeService.commit(player)).ok);
            assert.strictEqual(bBag.fetchItemFromSelfId(1864).fetchAmount(), 12, 'null targetAmount must fall back to existing + transferred');
            assert.strictEqual(bBag.fetchItemFromSelfId(1).fetchEnchantLevel(), 6, 'null enchant must preserve line enchant');
            player.actor.backpack = backpack([material]);
            bot.actor.backpack = backpack([]);
        }

        // Dead player, dead bot, and PrivateStore active player must be blocked from starting trades
        player.actor.isDead = () => true;
        assert.deepStrictEqual(BotTradeService.startPlayerTrade(player, bot), { ok: false, reason: 'actor_dead' });
        player.actor.isDead = () => false;
        bot.actor.isDead = () => true;
        assert.deepStrictEqual(BotTradeService.startPlayerTrade(player, bot), { ok: false, reason: 'actor_dead' });
        bot.actor.isDead = () => false;
        player.actor.fetchPrivateStoreType = () => 1;
        assert.deepStrictEqual(BotTradeService.startPlayerTrade(player, bot), { ok: false, reason: 'private_store_active' });
        player.actor.fetchPrivateStoreType = () => 0;

        // Player death or bot opening a private store during an open trade must invalidate it via tradeIsOpen
        assert(BotTradeService.startPlayerTrade(player, bot).ok);
        player.actor.isDead = () => true;
        assert.deepStrictEqual(BotTradeService.addItem(player, 9904, 1), { ok: false, reason: 'no_active_trade' });
        assert.strictEqual(player.activeTrade, null);
        player.actor.isDead = () => false;

        assert(BotTradeService.startPlayerTrade(player, bot).ok);
        bot.actor.fetchPrivateStoreType = () => 1;
        assert.deepStrictEqual(BotTradeService.addItem(player, 9904, 1), { ok: false, reason: 'no_active_trade' });
        assert.strictEqual(player.activeTrade, null);
        bot.actor.fetchPrivateStoreType = () => 0;

        // DB-level inventory_stack_overflow rejection must map to inventory_stack_overflow and inform the player via botTell
        {
            const stackItem = item(9960, 57, 5000, 'Adena', 0);
            player.actor.backpack = backpack([stackItem]);
            bot.actor.backpack = backpack([item(9961, 57, 5000, 'Adena', 0)]);
            const tellsBefore = botTellCalls.length;
            Database.transferInventoryBetweenCharacters = async () => {
                throw new Error('inventory_stack_overflow');
            };
            assert(BotTradeService.startPlayerTrade(player, bot).ok);
            assert(BotTradeService.addItem(player, 9960, 50).ok);
            await tradeDone(player, Buffer.from([0x17, 1, 0, 0, 0]));
            assert.strictEqual(player.activeTrade, null, 'stack overflow commit failure must cancel trade');
            assert(botTellCalls.slice(tellsBefore).some((entry) => /maximum stack limit/i.test(entry.text)),
                'TradeDone must notify player when DB reports inventory_stack_overflow');
            player.actor.backpack = backpack([material]);
            bot.actor.backpack = backpack([]);
        }

        console.log('Bot player trade packet checks passed');
    } finally {
        Database.transferInventoryBetweenCharacters = original.transfer;
        BotSocialMemory.recordEvent = original.recordEvent;
        BotLootEtiquette.resolveTrade = original.resolveTrade;
        BotEquipmentUpgrade.applyBestUpgrades = original.applyBestUpgrades;
        BotEventJournal.record = original.recordJournal;
        BotManager.botTell = original.botTell;
        BotManager.findSessionById = original.findSessionById;
    }
})().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
