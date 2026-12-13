const assert = require('assert');

require('../src/Global');

const Backpack = invoke('GameServer/Actor/Backpack');
const Item = invoke('GameServer/Item/Item');
const Database = invoke('Database');
const Enchant = invoke('GameServer/Enchant');
const EnchantLimits = invoke('GameServer/EnchantLimits');
const EnchantRules = invoke('GameServer/Items/C4EnchantRules');
const Opcodes = invoke('GameServer/Network/Opcodes');
const ServerResponse = invoke('GameServer/Network/Response');
const WireH = invoke('Packet/WireH');

function item(id, data) {
    return new Item(id, {
        selfId: data.selfId,
        name: data.name || `Item ${data.selfId}`,
        kind: data.kind || 'Other.Material',
        amount: data.amount ?? 1,
        stackable: data.stackable ?? false,
        rank: data.rank || 'none',
        slot: data.slot ?? 0,
        equipped: data.equipped ?? false,
        enchant: data.enchant ?? 0,
        cristals: data.cristals ?? 0,
        pAtk: data.pAtk ?? 0,
        mAtk: data.mAtk ?? 0,
        pDef: data.pDef ?? 0,
        mDef: data.mDef ?? 0
    });
}

function sessionFor(backpack) {
    const packets = [];
    const actor = {
        backpack,
        fetchId: () => 900001,
        fetchName: () => 'EnchantTester',
        fetchPrivateStoreType: () => 0,
        isDead: () => false,
        isSpellcaster: () => 0,
        fetchRace: () => 0,
        fetchSex: () => 0,
        fetchLocX: () => 0,
        fetchLocY: () => 0,
        fetchLocZ: () => 0,
        fetchLevel: () => 10,
        fetchExp: () => 0,
        fetchSp: () => 0,
        fetchClassId: () => 0,
        fetchStr: () => 40,
        fetchDex: () => 30,
        fetchCon: () => 43,
        fetchInt: () => 21,
        fetchWit: () => 11,
        fetchMen: () => 25,
        fetchHp: () => 100,
        fetchMaxHp: () => 100,
        setMaxHp() {},
        setHp() {},
        fetchMp: () => 100,
        fetchMaxMp: () => 100,
        setMaxMp() {},
        setMp() {},
        fetchCp: () => 0,
        fetchMaxCp: () => 0,
        setMaxCp() {},
        setCp() {},
        fetchMaxLoad: () => 1000,
        setMaxLoad() {},
        setLoad() {},
        fetchPAtk: () => 1,
        fetchMAtk: () => 1,
        fetchPDef: () => 1,
        fetchMDef: () => 1,
        fetchAccur: () => 1,
        fetchEvasion: () => 1,
        fetchCritical: () => 1,
        fetchAtkSpd: () => 1,
        fetchCastSpd: () => 1,
        fetchWalkSpd: () => 1,
        fetchRunSpd: () => 1,
        fetchCollectivePAtk: () => 1,
        fetchCollectiveAtkSpd: () => 1,
        fetchCollectivePDef: () => 1,
        fetchCollectiveEvasion: () => 1,
        fetchCollectiveAccur: () => 1,
        fetchCollectiveCritical: () => 1,
        fetchCollectiveMAtk: () => 1,
        fetchCollectiveCastSpd: () => 1,
        fetchCollectiveMDef: () => 1,
        fetchCollectiveRunSpd: () => 1,
        fetchCollectiveWalkSpd: () => 1,
        setCollectivePAtk() {},
        setCollectiveAtkSpd() {},
        setCollectivePDef() {},
        setCollectiveEvasion() {},
        setCollectiveAccur() {},
        setCollectiveCritical() {},
        setCollectiveMAtk() {},
        setCollectiveCastSpd() {},
        setCollectiveMDef() {},
        setCollectiveRunSpd() {},
        setCollectiveWalkSpd() {},
        fetchPvpFlag: () => 0,
        fetchKarma: () => 0,
        fetchSwim: () => 0,
        fetchAtkSpdMultiplier: () => 1,
        fetchRadius: () => 1,
        fetchSize: () => 1,
        fetchHair: () => 0,
        fetchHairColor: () => 0,
        fetchFace: () => 0,
        fetchIsGM: () => 0,
        fetchTitle: () => '',
        fetchIsCrafter: () => 0,
        fetchPk: () => 0,
        fetchPvp: () => 0,
        fetchRecRemain: () => 0,
        fetchEvalScore: () => 0,
        fetchMountNpcId: () => 0,
        fetchMounted: () => false,
        mounted: false,
        cubics: new Map(),
        state: {
            fetchCasts: () => false,
            fetchHits: () => false,
            fetchSeated: () => false,
            fetchWalkin: () => false,
            fetchCombats: () => false,
            fetchDead: () => false
        },
        statusUpdateVitals() {}
    };
    return {
        actor,
        packets,
        dataSendToMe(packet) { packets.push(packet); },
        dataSendToOthers(packet) { packets.push(packet); },
        dataSendToMeAndOthers(packet) { packets.push(packet); }
    };
}

function backpackWith(...items) {
    const backpack = new Backpack({ paperdoll: Array.from({ length: 16 }, () => ({})), items: [] });
    backpack.items = items;
    return backpack;
}

assert.strictEqual(EnchantRules.statBonus(item(1, { selfId: 1, kind: 'Weapon.Sword', rank: 'a', enchant: 4 }), 'pAtk'), 20, 'A-grade weapon +4 should add 20 P.Atk');
assert.strictEqual(EnchantRules.statBonus(item(2, { selfId: 2, kind: 'Armor.Chain', rank: 'c', enchant: 4 }), 'pDef'), 6, 'C-grade armor +4 should add the C4 over-enchant P.Def bonus');
assert.strictEqual(EnchantRules.crystalCount(item(3, { selfId: 3, kind: 'Armor.Chain', rank: 'c', cristals: 10, enchant: 1 }), 1), 16, 'C-grade armor +1 should use enchanted crystal count');
assert.strictEqual(EnchantLimits.MAX_ENCHANT_LEVEL, 32767, 'MAX_ENCHANT_LEVEL should match signed C4 Int16LE ceiling (32767)');
assert.strictEqual(EnchantLimits.maxFor('weapon', { maxWeapon: 0 }), 32767, 'maxWeapon=0 should return C4 Int16LE wire ceiling (32767)');
assert.strictEqual(EnchantLimits.maxFor('armor', { maxArmor: -5 }), 32767, 'negative maxArmor should return C4 Int16LE wire ceiling');
assert.strictEqual(EnchantLimits.maxFor('accessory', { maxAccessory: 0.5 }), 32767, 'sub-1 maxAccessory should return C4 Int16LE wire ceiling, never 0');
assert.strictEqual(EnchantLimits.maxFor('weapon', { maxWeapon: Number.NaN }), 32767, 'NaN maxWeapon should return C4 Int16LE wire ceiling');
assert.strictEqual(EnchantLimits.maxFor('weapon', { maxWeapon: Infinity }), 32767, 'Infinity maxWeapon should return C4 Int16LE wire ceiling');
assert.strictEqual(EnchantLimits.maxFor('weapon', {}), 32767, 'omitted maxWeapon should return C4 Int16LE wire ceiling');
assert.strictEqual(EnchantLimits.maxFor('weapon'), 32767, 'omitted config should return C4 Int16LE wire ceiling');
assert.strictEqual(EnchantLimits.maxFor('weapon', { maxWeapon: 50000 }), 32767, 'configured maxWeapon above 32767 should clamp to Int16LE wire ceiling');
assert.strictEqual(EnchantLimits.maxFor('weapon', { maxWeapon: 16 }), 16, 'configured maxWeapon <= 32767 should be preserved');
assert.strictEqual(EnchantLimits.maxFor('weapon', { maxWeapon: 16.9 }), 16, 'fractional maxWeapon should floor to integer');
assert.strictEqual(EnchantLimits.maxFor('weapon', { maxWeapon: '16' }), 16, 'numeric string maxWeapon should parse cleanly');
assert.strictEqual(EnchantLimits.maxFor('weapon', { maxWeapon: 16n }), 16, 'BigInt maxWeapon should parse cleanly');
assert.strictEqual(EnchantLimits.maxFor('weapon', { maxWeapon: true }), 32767, 'boolean true maxWeapon should not coerce to 1');
assert.strictEqual(EnchantLimits.maxFor('weapon', { maxWeapon: '' }), 32767, 'blank string maxWeapon should return wire ceiling');
assert.strictEqual(EnchantLimits.maxFor('toString', { maxWeapon: 5 }), 32767, 'prototype key category should return wire ceiling');
assert.strictEqual(EnchantLimits.clampLevel(-5), 0, 'clampLevel should clamp negatives to 0');
assert.strictEqual(EnchantLimits.clampLevel(40000), 32767, 'clampLevel should saturate above 32767');
assert.strictEqual(EnchantLimits.clampLevel(Infinity), 0, 'clampLevel should clamp Infinity to 0');
assert.strictEqual(EnchantLimits.clampLevel(4.9), 4, 'clampLevel should floor floats');
assert.strictEqual(EnchantLimits.levelOf({ enchant: -5 }), 0, 'levelOf should clamp negative values to 0');
assert.strictEqual(EnchantLimits.levelOf({ fetchEnchantLevel: () => -32768 }), 0, 'levelOf should clamp negative fetcher values to 0');
assert.strictEqual(EnchantLimits.levelOf({ enchant: Number.NaN }), 0, 'levelOf should clamp NaN to 0');
assert.strictEqual(EnchantLimits.levelOf({ enchant: Infinity }), 0, 'levelOf should clamp Infinity to 0');
assert.strictEqual(EnchantLimits.levelOf({ enchant: 4.9 }), 4, 'levelOf should floor fractional enchant values');
assert.strictEqual(EnchantLimits.levelOf({ enchant: 10n }), 10, 'levelOf should coerce BigInt enchant values');
assert.strictEqual(EnchantLimits.levelOf({ enchant: 40000 }), 32767, 'levelOf should clamp legacy values above 32767');
assert.strictEqual(EnchantRules.enchantLevelOf({ enchant: -5 }), 0, 'C4EnchantRules.enchantLevelOf should clamp negative values to 0');
assert.strictEqual(EnchantRules.enchantLevelOf({ fetchEnchantLevel: () => -32768 }), 0, 'C4EnchantRules.enchantLevelOf should clamp Int16LE min to 0');
assert.strictEqual(item(4, { selfId: 1, enchant: -5 }).fetchEnchantLevel(), 0, 'Item.fetchEnchantLevel should clamp negative values to 0');
assert.strictEqual(item(5, { selfId: 1, enchant: Infinity }).fetchEnchantLevel(), 0, 'Item.fetchEnchantLevel should clamp Infinity to 0');
assert.strictEqual(item(6, { selfId: 1, enchant: 4.9 }).fetchEnchantLevel(), 4, 'Item.fetchEnchantLevel should floor floats');
{
    const mutable = item(7, { selfId: 1, enchant: 3 });
    mutable.setEnchantLevel(-5);
    assert.strictEqual(mutable.fetchEnchantLevel(), 0, 'Item.setEnchantLevel should clamp negative values to 0');
    mutable.setEnchantLevel(Infinity);
    assert.strictEqual(mutable.fetchEnchantLevel(), 0, 'Item.setEnchantLevel should clamp Infinity to 0');
    mutable.setEnchantLevel(4.9);
    assert.strictEqual(mutable.fetchEnchantLevel(), 4, 'Item.setEnchantLevel should floor floats');
}
assert.strictEqual(WireH.bounded(32768), 32767, 'WireH.bounded should saturate values above 32767');
assert.strictEqual(WireH.bounded(99999), 32767, 'WireH.bounded should saturate large values to 32767');
assert.strictEqual(WireH.bounded(-5), 0, 'WireH.bounded should clamp negative values to 0');
assert.strictEqual(WireH.bounded(-32768), 0, 'WireH.bounded should clamp Int16LE min to 0');
assert.strictEqual(WireH.bounded(Number.NaN), 0, 'WireH.bounded should clamp NaN to 0');
assert.strictEqual(WireH.bounded(Infinity), 0, 'WireH.bounded should clamp Infinity to 0');
assert.strictEqual(WireH.bounded(4.9), 4, 'WireH.bounded should floor floats');
assert.strictEqual(WireH.bounded(50000n), 32767, 'WireH.bounded should clamp oversized BigInt to 32767');
assert.strictEqual(WireH.bounded(10n ** 400n), 32767, 'WireH.bounded should clamp huge BigInt past Number.MAX_VALUE to 32767');
assert.strictEqual(WireH.bounded(-5n), 0, 'WireH.bounded should clamp negative BigInt to 0');
assert.strictEqual(WireH.bounded(-(10n ** 400n)), 0, 'WireH.bounded should clamp huge negative BigInt to 0');
assert.strictEqual(WireH.isRepresentable(0), true, 'WireH.isRepresentable should accept 0');
assert.strictEqual(WireH.isRepresentable(32767), true, 'WireH.isRepresentable should accept 32767');
assert.strictEqual(WireH.isRepresentable(32767n), true, 'WireH.isRepresentable should accept 32767n');
assert.strictEqual(WireH.isRepresentable(32768), false, 'WireH.isRepresentable should reject 32768');
assert.strictEqual(WireH.isRepresentable(10n ** 400n), false, 'WireH.isRepresentable should reject huge BigInt');
assert.strictEqual(WireH.isRepresentable(-1), false, 'WireH.isRepresentable should reject negative values');
assert.strictEqual(WireH.isRepresentable(4.5), false, 'WireH.isRepresentable should reject non-integers');
for (const nonNumeric of [null, undefined, '', '5', true, false, []]) {
    assert.strictEqual(WireH.isRepresentable(nonNumeric), false, `WireH.isRepresentable should reject non-numeric ${JSON.stringify(nonNumeric)}`);
}
assert.strictEqual(typeof Opcodes.table[0x58], 'function', 'C4 RequestEnchantItem opcode 0x58 should be routed');
assert.strictEqual(ServerResponse.enchantResult(1)[0], 0x81, 'C4 EnchantResult should use opcode 0x81');

const originalEnchant = Database.enchantInventoryItem;

async function run() {
    try {
        {
            const scroll = item(101, { selfId: 729, amount: 2, stackable: true });
            const weapon = item(102, { selfId: 1001, kind: 'Weapon.Sword', rank: 'a', pAtk: 100 });
            const backpack = backpackWith(scroll, weapon);
            const session = sessionFor(backpack);
            session.activeEnchantItem = { itemId: 101, selfId: 729, enchantScroll: { grade: 'A', target: 'weapon', scrollType: 'normal' } };
            Database.enchantInventoryItem = async () => ({ result: 'success', scrollAmount: 1, targetId: 102, enchant: 1 });

            const result = await Enchant.enchant(session, 102, { rng: () => 0 });
            assert.strictEqual(result.result, 'success', 'successful enchant should report success');
            assert.strictEqual(weapon.fetchEnchantLevel(), 1, 'successful enchant should increment item enchant');
            assert.strictEqual(scroll.fetchAmount(), 1, 'successful enchant should consume exactly one scroll');
            assert.strictEqual(session.activeEnchantItem, null, 'successful enchant should clear active scroll');
            assert.strictEqual(session.packets.some((packet) => packet[0] === 0x81 && packet.readInt32LE(1) === 0), true, 'success should send EnchantResult(0)');
            assert.strictEqual(session.packets.some((packet) => packet[0] === 0x03), true, 'success should refresh CharInfo for visible observers');
        }

        {
            const scroll = item(201, { selfId: 6570, amount: 1, stackable: true });
            const armor = item(202, { selfId: 1002, kind: 'Armor.Chain', rank: 'a', pDef: 100, enchant: 3 });
            const backpack = backpackWith(scroll, armor);
            const session = sessionFor(backpack);
            session.activeEnchantItem = { itemId: 201, selfId: 6570, enchantScroll: { grade: 'A', target: 'armor', scrollType: 'blessed' } };
            Database.enchantInventoryItem = async () => ({ result: 'blessed-fail', scrollAmount: 0, targetId: 202, enchant: 0 });

            const result = await Enchant.enchant(session, 202, { rng: () => 0.99 });
            assert.strictEqual(result.result, 'blessed-fail', 'blessed failure should preserve the item');
            assert.strictEqual(armor.fetchEnchantLevel(), 0, 'blessed failure should reset enchant to zero');
            assert.strictEqual(backpack.fetchItemRaw(201), undefined, 'blessed failure should consume the scroll');
            assert.strictEqual(backpack.fetchItemRaw(202), armor, 'blessed failure should not destroy the item');
        }

        {
            const scroll = item(301, { selfId: 954, amount: 1, stackable: true });
            const armor = item(302, { selfId: 1003, kind: 'Armor.Chain', rank: 'c', pDef: 100, cristals: 10, enchant: 3, equipped: true, slot: 10 });
            const crystals = item(303, { selfId: 1459, amount: 100, stackable: true });
            const backpack = backpackWith(scroll, armor, crystals);
            backpack.paperdoll[10] = { id: 302, selfId: 1003 };
            const session = sessionFor(backpack);
            session.activeEnchantItem = { itemId: 301, selfId: 954, enchantScroll: { grade: 'C', target: 'armor', scrollType: 'crystal' } };
            Database.enchantInventoryItem = async () => ({
                result: 'break', scrollAmount: 0, targetId: 302, crystalId: 1459,
                crystalItemId: 303, crystalAmount: 23, crystalTotal: 123
            });

            const result = await Enchant.enchant(session, 302, { rng: () => 0.99, safeMax: 0, safeMaxFull: 0 });
            assert.strictEqual(result.result, 'break', 'failed normal enchant should break the item');
            assert.strictEqual(backpack.fetchItemRaw(302), undefined, 'broken item should leave inventory');
            assert.strictEqual(backpack.fetchItemRaw(301), undefined, 'break should consume the scroll');
            assert.strictEqual(crystals.fetchAmount(), 123, 'break should award the C4 crystal return');
            assert.strictEqual(backpack.paperdoll[10].id, undefined, 'broken equipped item should be unequipped');
            assert.strictEqual(session.packets.some((packet) => packet[0] === 0x81 && packet.readInt32LE(1) === 1), true, 'break should send EnchantResult(1)');
        }

        for (const startEnchant of [32767, 40000]) {
            const scroll = item(401, { selfId: 955, amount: 2, stackable: true });
            const weapon = item(402, { selfId: 2499, kind: 'Weapon.Sword', rank: 'd', pAtk: 79, enchant: startEnchant });
            const backpack = backpackWith(scroll, weapon);
            const session = sessionFor(backpack);
            session.activeEnchantItem = { itemId: 401, selfId: 955, enchantScroll: { grade: 'D', target: 'weapon', scrollType: 'normal' } };
            let dbCalled = false;
            Database.enchantInventoryItem = async () => {
                dbCalled = true;
                throw new Error('should not be called at or above wire ceiling');
            };

            const result = await Enchant.enchant(session, 402, { maxWeapon: 0, rng: () => 0 });
            assert.strictEqual(result.ok, false, `enchanting at ${startEnchant} should be rejected before persisting`);
            assert.strictEqual(result.result, 'invalid', `rejection at ${startEnchant} should report invalid`);
            assert.strictEqual(dbCalled, false, `Database.enchantInventoryItem must not run at ${startEnchant}`);
            assert.strictEqual(weapon.fetchEnchantLevel(), startEnchant, `item enchant must remain ${startEnchant}`);
            assert.strictEqual(scroll.fetchAmount(), 2, 'scroll must not be consumed on rejection');
            assert.strictEqual(session.packets.some((packet) => packet[0] === 0x81 && packet.readInt32LE(1) === 2), true, 'rejection should send EnchantResult(2)');
        }

        // Trade guards in Enchant.runEnchant and BotTradeService.startPlayerTrade (TON14/L2Solo#98).
        const BotTradeService = invoke('GameServer/Bot/BotTradeService');
        for (const tradeKey of ['activeTrade', 'trade', 'botTrade']) {
            const scroll = item(501, { selfId: 955, amount: 1, stackable: true });
            const weapon = item(502, { selfId: 2499, kind: 'Weapon.Sword', rank: 'd', pAtk: 79, enchant: 0 });
            const backpack = backpackWith(scroll, weapon);
            const session = sessionFor(backpack);
            session.activeEnchantItem = { itemId: 501, selfId: 955, enchantScroll: { grade: 'D', target: 'weapon', scrollType: 'normal' } };
            session[tradeKey] = { state: 'open' };
            let dbCalled = false;
            Database.enchantInventoryItem = async () => { dbCalled = true; return { result: 'success', scrollAmount: 0, targetId: 502, enchant: 1 }; };

            const blocked = await Enchant.enchant(session, 502, { rng: () => 0 });
            assert.strictEqual(blocked.ok, false, `Enchant must be blocked during ${tradeKey}`);
            assert.strictEqual(dbCalled, false, `Enchant must not persist during ${tradeKey}`);
            assert.strictEqual(session.activeEnchantItem, null, `blocked Enchant during ${tradeKey} must clear activeEnchantItem`);

            // Positive control on the same fixture once trade ends.
            session[tradeKey] = null;
            session.activeEnchantItem = { itemId: 501, selfId: 955, enchantScroll: { grade: 'D', target: 'weapon', scrollType: 'normal' } };
            const allowed = await Enchant.enchant(session, 502, { rng: () => 0 });
            assert.strictEqual(allowed.ok, true, `positive control: Enchant succeeds once ${tradeKey} ends`);
            assert.strictEqual(dbCalled, true);
        }

        // Starting a player-to-bot trade must clear any open activeEnchantItem.
        const playerBag = backpackWith(item(601, { selfId: 955, amount: 1, stackable: true }));
        const playerSession = sessionFor(playerBag);
        playerSession.accountId = 'headless-account-enchant-trade';
        playerSession.activeEnchantItem = { itemId: 601, selfId: 955 };
        playerSession.actor.fetchIsOnline = () => true;
        const botSession = {
            accountId: 'bot_trade_enchant_guard',
            botSession: true,
            actor: {
                fetchId: () => 900002,
                fetchName: () => 'headless-char-bot-trade',
                fetchIsOnline: () => true,
                isDead: () => false,
                fetchPrivateStoreType: () => 0,
                fetchLocX: () => 10,
                fetchLocY: () => 10,
                fetchLocZ: () => 0,
                automation: { abortAll() {} }
            },
            dataSendToMe() {}
        };
        const started = BotTradeService.startPlayerTrade(playerSession, botSession);
        assert.strictEqual(started.ok, true, 'starting a bot trade should succeed');
        assert.strictEqual(playerSession.activeEnchantItem, null, 'BotTradeService.startPlayerTrade must clear activeEnchantItem');
        BotTradeService.cancel(playerSession, 'test_cleanup', false);
    } finally {
        Database.enchantInventoryItem = originalEnchant;
    }
}

run().then(() => console.log('Enchant runtime checks passed'));
