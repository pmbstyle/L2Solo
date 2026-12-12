const assert = require('assert');
require('../src/Global');
const Database = invoke('Database');
const Trade = invoke('GameServer/Bot/BotTradeService');
const Item = invoke('GameServer/Item/Item');

function item(id, selfId = id, amount = 1, stackable = true) {
    return new Item(id, { selfId, name: `Item ${selfId}`, kind: 'Other.Material', amount, stackable, equipped: false, slot: 0 });
}
function session(id, items, bot = false, { race = 0, expandLevel = 0 } = {}) {
    return {
        accountId: `${bot ? 'bot' : 'player'}_capacity_${id}`, dataSendToMe() {},
        actor: {
            fetchId: () => id, fetchName: () => `Trader ${id}`, fetchIsOnline: () => true,
            fetchLocX: () => 0, fetchLocY: () => 0, fetchLocZ: () => 0, isDead: () => false,
            fetchRace: () => race,
            skillset: { fetchSkill: (skillId) => (skillId === 1372 && expandLevel > 0 ? { fetchLevel: () => expandLevel } : null) },
            backpack: { fetchItems: () => items, fetchItemRaw: (key) => items.find((entry) => entry.fetchId() === Number(key)) }
        }
    };
}
const slots = (count, base) => Array.from({ length: count }, (_, i) => item(base + i));
const original = Database.transferInventoryBetweenCharacters;
let databaseCalls = 0;
// Reaching persistence proves admission; stop there so each fixture stays immutable.
Database.transferInventoryBetweenCharacters = async () => { databaseCalls++; throw new Error('capacity admission probe'); };
async function check(label, playerItems, botItems, playerOffer, botOffer, blocked = null) {
    const player = session(900, playerItems);
    const bot = session(901, botItems, true);
    bot.partyCompanion = true;
    bot.followPlayerSession = player;
    assert(Trade.startBotTrade(bot, player).ok, label);
    for (const [id, count] of playerOffer) assert(Trade.addItem(player, id, count).ok, label);
    for (const [id, count] of botOffer) assert(Trade.offerBotItem(bot, id, count).ok, label);
    const before = databaseCalls;
    const result = await Trade.commit(player);
    assert.strictEqual(result.reason, blocked ? 'inventory_capacity' : 'database_failed', label);
    assert.strictEqual(databaseCalls - before, blocked ? 0 : 1, label);
    if (blocked) assert.deepStrictEqual(result.capacityBlocked, blocked, label);
    Trade.cancel(player);
}
async function weightCheck(label, playerLoad, botLoad, outgoing, incoming, expected = null) {
    const heavy = (id, count, mass) => new Item(id, { selfId: id, name: 'Heavy stack', kind: 'Other.Shot',
        amount: count, mass, stackable: true, equipped: false });
    const player = session(900, [heavy(5100, playerLoad, 1)]);
    const bot = session(901, [heavy(5200, botLoad, 1)], true);
    player.actor.fetchMaxLoad = bot.actor.fetchMaxLoad = () => 100;
    bot.partyCompanion = true; bot.followPlayerSession = player;
    assert(Trade.startBotTrade(bot, player).ok);
    if (outgoing) assert(Trade.addItem(player, 5100, outgoing).ok);
    if (incoming) assert(Trade.offerBotItem(bot, 5200, incoming).ok);
    const before = databaseCalls;
    const result = await Trade.commit(player);
    assert.equal(result.reason, expected ? 'inventory_weight' : 'database_failed', label);
    assert.equal(databaseCalls - before, expected ? 0 : 1, label);
    if (expected) assert.deepEqual(result.weightBlocked, expected, label);
    Trade.cancel(player);
}
(async () => {
    try {
        await check('83-slot sender can give stockings to 15-slot bot', [...slots(82, 1000), item(5000, 471, 1, false)], slots(15, 2000), [[5000, 1]], []);
        await check('full bags can swap whole stacks', slots(80, 1000), slots(80, 2000), [[1000, 1]], [[2000, 1]]);
        await check('partial stack does not free a slot', [item(1000, 1000, 2), ...slots(79, 1001)], slots(80, 2000), [[1000, 1]], [[2000, 1]], { player: true, bot: false });
        await check('new stack needs a slot', [item(1000)], slots(80, 2000), [[1000, 1]], [], { player: false, bot: true });
        await check('existing stack fits full bag', [item(1000, 2000)], slots(80, 2000), [[1000, 1]], []);
        await check('multiple incoming rows share one new stack', [item(1000, 5000), item(1001, 5000)], slots(79, 2000), [[1000, 1], [1001, 1]], []);
        await check('nonstackable needs its own slot', [item(1000, 5000, 1, false)], slots(80, 2000), [[1000, 1]], [], { player: false, bot: true });
        await check('both receivers blocked', [item(1000, 1000, 2), ...slots(79, 1001)], [item(2000, 2000, 2), ...slots(79, 2001)], [[1000, 1]], [[2000, 1]], { player: true, bot: true });
        await weightCheck('one stack cannot overload a bot', 80, 90, 20, 0, { player: false, bot: true });
        await weightCheck('outbound bot gift cannot overload the player', 90, 80, 0, 20, { player: true, bot: false });
        await weightCheck('exact maximum weight fits', 80, 80, 20, 0);
        await weightCheck('outgoing weight frees capacity in the same trade', 100, 100, 20, 20);
        await weightCheck('already overloaded sender can unload', 200, 80, 20, 0);
        await weightCheck('already overloaded receiver cannot get heavier', 80, 200, 20, 0, { player: false, bot: true });
        await weightCheck('already overloaded parties can swap equal weight', 200, 200, 20, 20);

        // Dwarf base capacity (100 slots) and Expand Inventory (1372) must not be capped at 80
        {
            const dwarf = session(910, slots(85, 3000), false, { race: 4 });
            const bot = session(911, [item(4000, 4000, 1, false)], true);
            bot.partyCompanion = true; bot.followPlayerSession = dwarf;
            assert(Trade.startBotTrade(bot, dwarf).ok);
            assert(Trade.offerBotItem(bot, 4000, 1).ok);
            const before = databaseCalls;
            const res = await Trade.commit(dwarf);
            assert.strictEqual(res.reason, 'database_failed', 'Dwarf with 85/100 slots must be allowed to receive 1 item');
            assert.strictEqual(databaseCalls - before, 1);
            Trade.cancel(dwarf);
        }
        {
            const expanded = session(912, slots(85, 3100), false, { race: 0, expandLevel: 2 });
            const bot = session(913, [item(4001, 4001, 1, false)], true);
            bot.partyCompanion = true; bot.followPlayerSession = expanded;
            assert(Trade.startBotTrade(bot, expanded).ok);
            assert(Trade.offerBotItem(bot, 4001, 1).ok);
            const before = databaseCalls;
            const res = await Trade.commit(expanded);
            assert.strictEqual(res.reason, 'database_failed', 'Expand Inventory Lv2 (92 slots) with 85 items must be allowed to receive 1 item');
            assert.strictEqual(databaseCalls - before, 1);
            Trade.cancel(expanded);
        }

        // MAX_INT32 stack overflow must be rejected at commit before hitting SQLite,
        // while matching SQLite's ORDER BY id LIMIT 1 stack selection on out-of-order rows.
        {
            const richPlayer = session(914, [item(5700, 57, 2000000000, true)]);
            const richBot = session(915, [item(5701, 57, 500000000, true)], true);
            richBot.partyCompanion = true; richBot.followPlayerSession = richPlayer;
            assert(Trade.startBotTrade(richBot, richPlayer).ok);
            assert(Trade.addItem(richPlayer, 5700, 1500000000).ok);
            // Giving 1.5B onto 500M = 2.0B <= MAX_INT32 must pass capacity/stack checks and reach DB probe
            const beforeFit = databaseCalls;
            const fitRes = await Trade.commit(richPlayer);
            assert.strictEqual(fitRes.reason, 'database_failed');
            assert.strictEqual(databaseCalls - beforeFit, 1);
            Trade.cancel(richPlayer);

            // Out-of-order duplicate stack rows: lower id (id=20) holds 2B, higher id (id=50) holds 100
            const richPlayer2 = session(916, [item(5702, 57, 600000000, true)]);
            const richBot2 = session(917, [item(50, 57, 100, true), item(20, 57, 2000000000, true)], true);
            richBot2.partyCompanion = true; richBot2.followPlayerSession = richPlayer2;
            assert(Trade.startBotTrade(richBot2, richPlayer2).ok);
            assert(Trade.addItem(richPlayer2, 5702, 500000000).ok);
            const before = databaseCalls;
            const res = await Trade.commit(richPlayer2);
            assert.strictEqual(res.reason, 'inventory_stack_overflow');
            assert.deepStrictEqual(res.stackBlocked, { player: false, bot: true });
            assert.strictEqual(databaseCalls - before, 0);
            Trade.cancel(richPlayer2);
        }

        // In-transaction validate() must re-check slot capacity if bag fills before DB commit
        {
            const playerBag = slots(79, 6000);
            const player = session(918, playerBag);
            const bot = session(919, [item(6900, 6900, 1, false), item(6901, 6901, 1, false)], true);
            bot.partyCompanion = true; bot.followPlayerSession = player;
            assert(Trade.startBotTrade(bot, player).ok);
            assert(Trade.offerBotItem(bot, 6900, 1).ok);
            Database.transferInventoryBetweenCharacters = async (transfers, opts) => {
                assert(Array.isArray(transfers) && transfers.length === 1);
                // Simulate bag filling up before SQLite transaction runs validate()
                playerBag.push(item(6800, 6800, 1, false));
                opts.validate();
                throw new Error('should not reach commit');
            };
            const res = await Trade.commit(player);
            assert.strictEqual(res.reason, 'inventory_capacity', 'in-transaction validate() must reject slot overflow');
            assert.deepStrictEqual(res.capacityBlocked, { player: true, bot: false });
            Trade.cancel(player);
        }

        console.log('Bot trade capacity checks passed');
    } finally { Database.transferInventoryBetweenCharacters = original; }
})().catch((error) => { console.error(error); process.exitCode = 1; });
