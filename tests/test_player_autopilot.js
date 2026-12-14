const assert = require('node:assert/strict');
const http = require('node:http');
const { EventEmitter, once } = require('node:events');
const { setTimeout: delay } = require('node:timers/promises');
const fs = require('node:fs');
const fixture = require('./helpers/isolatedSocialDatabase')('player-autopilot');
require('../src/Global');
const Database = invoke('Database');
const Data = invoke('GameServer/DataCache');
const World = invoke('GameServer/World/World');
const Pilot = invoke('GameServer/PlayerAutopilot/Runtime');
const Observer = invoke('WorldObserver/WorldObserverServer');
const GameLogin = invoke('GameServer/Network/Request/AuthLogin');
const Session = invoke('GameServer/Session');
const Inventory = require('../src/GameServer/Inventory/InventoryMutationQueue');

function signInToGame(password) {
    const block = Buffer.alloc(128, 32);
    block.write('pIlOt', 0x62);
    block.write(password, 0x70);
    const encrypted = Buffer.from(require('rsa-raw').encipher(block.toString('latin1')), 'latin1');
    return new Promise(resolve => {
        const login = { socket: new EventEmitter(), key1: 1, key2: 2,
            setAccountId(account) { this.accountId = account; }, dataSend(packet) { resolve(packet[0]); } };
        invoke('AuthenticationServer/Network/Request/AuthLogin')(login, Buffer.concat([Buffer.alloc(1), encrypted, Buffer.alloc(4)]));
    });
}

async function until(check, message, timeoutMs = 18000) {
    const until = Date.now() + timeoutMs;
    while (Date.now() < until) {
        const result = await check();
        if (result) return result;
        await delay(100);
    }
    assert.fail(message);
}

async function checkLootForm(origin) {
    const [html, script] = await Promise.all(['autopilot', 'autopilot.js'].map(async name =>
        (await fetch(origin + '/observer/' + name)).text()));
    const element = () => ({ children: [], dataset: {}, append(...nodes) { this.children.push(...nodes); },
        replaceChildren(...nodes) { this.children = nodes; } });
    const controls = Object.fromEntries([...html.matchAll(/\bid="([^"]+)"/g)].map(([, id]) => [id, element()]));
    assert.doesNotMatch(html, /type="password"|id="login"|id="logout"/);
    const characters = [];
    let posted, stopped, poll;
    require('node:vm').runInNewContext(script, {
        WorldObserverI18n: require('../src/WorldObserver/public/i18n'),
        observerText: require('../src/WorldObserver/public/i18n').text,
        document: { createElement: element, getElementById: id => controls[id] },
        window: { WorldObserverShell: { connection() {} } }, clearTimeout, setTimeout,
        Option: class { constructor(text, value) { Object.assign(this, { text, value }); } },
        setInterval(callback) { poll = callback; },
        async fetch(url, args) {
            if (url.includes('/knowledge/items?')) return { ok: true, json: async () => ({
                items: [{ id: 1887, name: 'Varnish of Purity' }, { id: 1865, name: 'Varnish' }] }) };
            if (url.endsWith('/start')) posted = JSON.parse(args.body);
            if (url.endsWith('/stop')) stopped = JSON.parse(args.body);
            return { ok: true, json: async () => ({ characters, maxLevel: 80, freeProgression: true, botLoot: true }) };
        }
    });
    await delay(0);
    assert(controls.farm.hidden && !controls.rosterMessage.hidden);
    characters.push({ id: 1, name: 'New', level: 4, accountOnline: true },
        { id: 2, name: 'Saved', level: 5, clanLeader: true, goal: { kind: 'level', amount: 7, warehouse: true } });
    poll();
    await delay(0);
    assert.equal(controls.roster.children.length, 2);
    assert(controls.rosterMessage.hidden);
    assert.equal(controls.status.textContent, 'Account in game');
    assert.equal(controls.start.disabled, true);
    assert.equal(controls.lootPolicy.value, 'unload');
    assert.equal(controls.unloadHelp.hidden, false);
    const radio = controls.roster.children[1].children[0];
    radio.onchange();
    assert(radio.checked);
    assert.equal(controls.profile.href, '/observer/actors/player/2');
    assert.equal(controls.start.disabled, false);
    assert.equal(controls.lootPolicy.value, 'warehouse');
    assert.equal(controls.unloadHelp.hidden, true);
    controls.lootPolicy.value = 'unload';
    controls.lootPolicy.onchange();
    assert.equal(controls.unloadHelp.hidden, false);
    poll();
    await delay(0);
    assert.equal(controls.lootPolicy.value, 'unload', 'polling preserves drafts');
    assert.equal(controls.roster.children[1].children[0], radio, 'polling preserves keyboard focus');
    controls.farm.onsubmit({ preventDefault() {} });
    await delay(0);
    assert.equal(posted.characterId, 2);
    assert.equal(posted.goal.lootPolicy, 'unload');
    controls.kind.value = 'progression';
    controls.kind.onchange();
    assert(!controls.recruitClanField.hidden && !controls.recruitClan.disabled && !controls.recruitClan.checked);
    assert(controls.amountField.hidden && !controls.permissions.hidden && !controls.progressionOption.disabled);
    assert(!controls.joinClan.checked && !controls.joinParty.checked && controls.changeEquipment.checked && controls.marketTrade.checked);
    controls.marketTrade.checked = false;
    controls.joinParty.checked = true;
    controls.recruitClan.checked = true;
    controls.farm.onsubmit({ preventDefault() {} });
    await delay(0);
    assert.deepEqual(posted.goal, { kind: 'progression', lootPolicy: 'bot',
        permissions: { changeEquipment: true, joinClan: false, joinParty: true, marketTrade: false, recruitClan: true } });
    controls.kind.value = 'item';
    controls.kind.onchange();
    assert(controls.botLootOption.disabled && controls.permissions.hidden && !controls.amountField.hidden && !controls.amount.disabled);
    controls.item.value = 'varnish';
    controls.amount.value = '100';
    controls.farm.onsubmit({ preventDefault() {} });
    await delay(0);
    assert.deepEqual(posted.goal, { kind: 'item', lootPolicy: 'unload', itemId: 1865, amount: 100 });
    characters[0].goal = { kind: 'progression', permissions: { recruitClan: true } };
    characters[0].accountOnline = false;
    controls.roster.children[0].children[0].onchange();
    assert(controls.recruitClanField.hidden && controls.recruitClan.disabled);
    controls.farm.onsubmit({ preventDefault() {} });
    await delay(0);
    assert.equal(posted.goal.permissions.recruitClan, false);
    radio.onchange();
    Object.assign(characters[1], { active: true, activity: 'Collecting loot', collected: 4,
        goal: { kind: 'item', itemName: 'Stem', itemId: 1864, amount: 12, lootPolicy: 'keep' } });
    poll();
    await delay(0);
    assert.equal(controls.status.textContent, 'On autopilot');
    assert.equal(controls.goalName.textContent, 'Stem');
    assert.equal(controls.itemProgress.value, 4);
    assert.equal(controls.itemProgress.max, 12);
    assert(controls.settings.hidden && controls.settings.disabled && !controls.stop.hidden);
    controls.stop.onclick();
    await delay(0);
    assert.equal(stopped.characterId, 2);
    Object.assign(characters[1], { active: false, accountOnline: true, activity: 'Player signed in' });
    poll();
    await delay(0);
    assert.equal(controls.activity.textContent, 'Player signed in');
    assert(controls.start.disabled && controls.stop.hidden && !controls.settings.hidden);
    assert.equal(controls.item.value, '1864 · Stem');
    Object.assign(characters[1], { accountOnline: false, activity: 'Character died',
        goal: { kind: 'level', amount: 6, lootPolicy: 'warehouse' } });
    poll();
    await delay(0);
    assert.equal(controls.goalProgress.textContent, '1 level to go');
    assert(controls.itemProgress.hidden);
    assert.equal(controls.activity.dataset.result, 'failure');
}

async function checkUnloadReturn() {
    const Hunt = invoke('GameServer/PlayerAutopilot/Hunt');
    const UnloadTrip = invoke('GameServer/PlayerAutopilot/UnloadTrip');
    const GroundItems = invoke('GameServer/World/GroundItems');
    const origin = { locX: 5000, locY: 5000, locZ: 0 };
    const dropAt = { locX: 3000, locY: 1000, locZ: 0 };
    let position = { locX: 0, locY: 0, locZ: 0 };
    const moves = [];
    const actor = { fetchLevel: () => 40, fetchId: () => 77, isBlocked: () => false,
        fetchLocX: () => position.locX, fetchLocY: () => position.locY, fetchLocZ: () => position.locZ,
        backpack: { fetchItems: () => [] }, state: { inMotion: () => false }, moveTo: move => moves.push(move) };
    const session = { actor };
    actor.automation = { abortAll() { session.moveTimer = null; session.activeMoveGoal = null; } };
    const start = (kind, lootPolicy) => {
        session.plan = 'shopping';
        return { id: 77, session, goal: { kind, lootPolicy }, collected: 3, nextSearch: Infinity,
            nextReview: Infinity, trip: { plan: 'hunting', stops: [], origin } };
    };
    for (const [kind, policy] of [['progression', 'unload'], ['progression', 'bot'], ['level', 'unload'], ['item', 'unload']]) {
        const run = start(kind, policy);
        assert.equal(await UnloadTrip.tick(run), undefined);
        assert.equal(run.trip, null, kind + '/' + policy + ' should resume from town without a waiting drop');
        assert.equal(session.plan, 'hunting');
        assert.equal(moves.length, 0);
        if (kind === 'progression') assert.equal(run.nextReview, 0);
        else assert.equal(run.nextSearch, 0);
    }

    const drop = { partyLootLeaderId: 77, fetchId: () => 99, fetchSelfId: () => 1865, fetchAmount: () => 1,
        fetchLocX: () => dropAt.locX, fetchLocY: () => dropAt.locY, fetchLocZ: () => dropAt.locZ };
    const partyDrop = { ...drop, partyLootLeaderId: 78, fetchId: () => 100 };
    const realNow = Date.now;
    let now = realNow();
    try {
        Date.now = () => now;
        GroundItems.put(World.items, drop);
        const run = start('item', 'unload');
        run.refusedLoot = drop;
        session.activeMoveGoal = { ...origin };
        await UnloadTrip.tick(run);
        assert.deepEqual(moves.at(-1)?.to, dropAt, 'an orphaned goal must not prevent a walk to the real item');
        session.moveTimer = {};
        for (let i = 0; i < 5; ++i) {
            now += 10000;
            position = { ...position, locX: position.locX - 120 };
            await UnloadTrip.tick(run);
            assert(run.trip, 'a moving detour is still progress');
        }
        assert.equal(moves.length, 1, 'do not replace a working route around an obstacle');
        for (let i = 0; i < 12 && run.trip; ++i) {
            now += 10000;
            assert.equal(await UnloadTrip.tick(run), undefined, 'a failed return is not a stop reason');
        }
        assert(moves.length > 1, 'replan an actually stalled walk before giving up on the item');
        assert.equal(run.trip, null, 'an unreachable drop must release the hunter');
        assert.equal(run.collected, 3);
        assert(GroundItems.ownedBy(World.items, 77).has(drop));
        const expired = start('progression', 'unload');
        expired.trip.queuedDrop = drop;
        await UnloadTrip.tick(expired);
        assert(expired.trip);
        GroundItems.take(World.items, World.items.spawns.indexOf(drop));
        assert.equal(await UnloadTrip.tick(expired), undefined);
        assert.equal(expired.trip, null, 'stop walking when the drop disappears');
        assert.equal(expired.collected, 3);

        // The member has left to unload, but the party's drop still has the same owner and weight.
        GroundItems.put(World.items, partyDrop);
        actor.isDead = () => false;
        actor.isBlocked = () => true;
        actor.fetchHp = () => 100;
        actor.fetchMaxLoad = () => 1;
        const failed = start('level', 'unload');
        failed.goal.amount = 41;
        failed.cargo = new Map();
        failed.refusedLoot = partyDrop;
        failed.trip.problem = 'Warehouse unreachable.';
        await UnloadTrip.tick(failed);
        assert.equal(Hunt.tick(failed), 'Warehouse unreachable. Weight limit reached. The drop is on the ground.');
        assert(GroundItems.ownedBy(World.items, partyDrop.partyLootLeaderId).has(partyDrop));
    } finally {
        Date.now = realNow;
        if (World.items.spawns.includes(drop)) GroundItems.take(World.items, World.items.spawns.indexOf(drop));
        if (World.items.spawns.includes(partyDrop)) GroundItems.take(World.items, World.items.spawns.indexOf(partyDrop));
    }
}

async function checkPayoutRetry(farmer) {
    const Trip = invoke('GameServer/PlayerAutopilot/UnloadTrip');
    const Cargo = invoke('GameServer/PlayerAutopilot/Cargo');
    const potion = farmer.actor.backpack.fetchItems().find(item => item.fetchSelfId() === 1060);
    const items = Array.from({ length: 79 }, (_, i) => ({ fetchId: () => -1 - i, fetchSelfId: () => 1 }));
    items.push(potion);
    const actor = { fetchLocX: () => farmer.actor.fetchLocX(), fetchLocY: () => farmer.actor.fetchLocY(),
        fetchLocZ: () => farmer.actor.fetchLocZ(), backpack: { fetchItems: () => items } };
    const run = { session: { actor }, account: farmer.accountId, id: farmer.actor.fetchId(), goal: { lootPolicy: 'unload' },
        cargo: new Map([[potion.fetchId(), { amount: 1, keep: potion.fetchAmount() - 1 }]]) };
    const retry = { from: invoke('GameServer/PlayerAutopilot/Hunt').loc(actor) };
    assert.equal(await Cargo.unload(run, 'merchant'), 'No room for the Adena payout.');
    await Trip.checkRetry(run, retry);
    await Trip.checkRetry(run, retry);
    assert.equal(retry.ready, false);
    // An existing Adena stack can take the payout even with the same cargo and all 80 slots occupied.
    items[0] = { fetchId: () => -1, fetchSelfId: () => 57 };
    await Trip.checkRetry(run, retry);
    assert.equal(retry.ready, true, 'a newly possible payout must wake the waiting farmer');
}

async function checkTownUnloading({ begin, api, initialStemCount }) {
    // Take a real load of mixed drops to the local NPCs. Two stacks
    // contain player-owned units, and the farming target is normally junk.
    const buffs = invoke('GameServer/Bot/AI/BotBuffs');
    const guide = buffs.GUIDES.find(row => row.name === 'Elven Village');
    const place = { locX: guide.locX + 350, locY: guide.locY, locZ: guide.locZ };
    await Database.updateCharacterLocation(3, place);
    const town = require('../src/GameServer/World/TownRespawn').getClosestTown(place.locX, place.locY, place.locZ);
    const catalog = require('../src/GameServer/Bot/Economy/TownServiceCatalog');
    const navigation = require('../src/GameServer/Bot/AI/CompanionNavigationRecovery');
    const services = [];
    const npcFor = (role, dx, index = 0) => {
        const row = catalog.candidates(role, town.name, { from: place })[index];
        assert(row, 'fixture town should have a ' + role);
        const coords = { ...place, locX: place.locX + dx };
        coords.locZ = invoke('GameServer/Geodata/GeodataEngine').getHeight(coords.locX, coords.locY, place.locZ);
        services.push({ selfId: row.npcSelfId, coords: [coords] });
        return World.spawnQuestNpc({ selfId: row.npcSelfId, ...coords });
    };
    const keeper = npcFor(catalog.ROLES.WAREHOUSE, 205);
    const blockedKeeper = npcFor(catalog.ROLES.WAREHOUSE, -175, 1);
    const merchant = npcFor(catalog.ROLES.GENERIC_MERCHANT, 15);
    Data.npcSpawns = [{ spawns: services }];
    const arrows = { selfId: 17, name: 'Wooden Arrow', min: 1, max: 1, chance: 100 };
    Data.npcRewards = [{ ...Data.npcRewards[0], rewards: [{ overall: 100, items: [arrows] }] }];
    const sort = { kind: 'item', itemId: 17, amount: 5, lootPolicy: 'unload' };
    assert.equal((await begin({ ...sort, lootPolicy: 'unknown' }, 3)).status, 400);
    await Database.setItemInstances(3, { selfId: 1060, name: 'Lesser Healing Potion', amount: 4, equipped: false, slot: 0 });
    await Database.setItemInstances(3, { selfId: 1864, name: 'Stem', amount: 6, equipped: false, slot: 0 });
    options.default.GameServer.playerWarehouseSlots = 2;
    assert.equal((await begin(sort, 3)).status, 200);
    const farmer = World.user.sessions[0], bag = farmer.actor.backpack;
    const drop = (session, selfId, amount) => {
        World.spawnItem(session, selfId, amount, { ...place, partyLootLeaderId: 3 });
        return World.items.spawns.at(-1);
    };
    for (const [id, count] of [[1060, 3], [1864, 2], [17, 1], [1865, 1]]) {
        assert(World.pickupItem(farmer, farmer.actor, drop(farmer, id, count)));
        await Inventory.flushCharacter(3);
    }
    await checkPayoutRetry(farmer);
    const price = require('../src/GameServer/Items/NpcSellRules').npcBuyPrice(
        bag.fetchItems().find(item => item.fetchSelfId() === 1060).fetchPrice());
    const limit = bag.fetchTotalLoad();
    farmer.actor.fetchMaxLoad = () => limit;
    const waiting = drop(farmer, 17, 4);
    assert.equal(World.pickupItem(farmer, farmer.actor, waiting), false);
    const guideNpc = World.spawnQuestNpc({ selfId: guide.npcSelfId, ...guide });
    const third = async () => (await api('status')).data.characters.find(row => row.id === 3);
    const move = navigation.move;
    const warehouseTargets = new Set();
    navigation.move = (session, actor, target, kind, opts) => {
        if (kind === 'autopilot_warehouse') {
            const x = target.npcSelfId === blockedKeeper.fetchSelfId() ? blockedKeeper.fetchLocX()
                : target.npcSelfId === keeper.fetchSelfId() ? keeper.fetchLocX() : target.locX;
            warehouseTargets.add(x);
            if (x === blockedKeeper.fetchLocX()) return { status: 'exhausted' };
        }
        return move(session, actor, target, kind, opts);
    };
    try {
        await until(async () => !(await third()).active, 'farmer did not unload, visit the guide and resume the refused pickup', 40000);
    } finally {
        navigation.move = move;
    }
    assert.deepEqual([...warehouseTargets], [blockedKeeper.fetchLocX(), keeper.fetchLocX()]);
    assert.equal((await third()).activity, 'Goal reached');
    assert.equal((await third()).collected, 5);
    const [saved] = await Database.execute(['SELECT effects FROM characters WHERE id = ?', [3]]);
    const effects = JSON.parse(saved.effects || '[]');
    const activeIds = new Set(effects.filter(effect => effect.expiresAt > Date.now()).map(effect => effect.id));
    assert(Object.values(buffs.NEWBIE_BUFFS).every(buff => activeIds.has(buff.id)),
        'visit the nearby guide after unloading before returning for the drop');
    World.despawnQuestNpc(guideNpc);
    assert(!World.items.spawns.includes(waiting));
    const contents = await Database.fetchItems(3), store = await Database.fetchPlayerWarehouseItems(3, 'Pilot');
    const qty = (rows, id) => rows.filter(row => row.selfId === id).reduce((n, row) => n + row.amount, 0);
    assert.equal(qty(contents, 57), price * 3);
    assert.equal(qty(contents, 1060), 4);
    assert.equal(qty(contents, 1864), 6);
    assert.equal(qty(store, 1864), initialStemCount + 2);
    assert(qty(store, 17) > 0);
    assert.equal(qty(store, 17) + qty(contents, 17), 5);
    assert.equal(qty(contents, 1865), 1, 'a valuable with no warehouse slot must stay in the backpack');

    World.despawnQuestNpc(keeper);
    World.despawnQuestNpc(blockedKeeper);
    World.despawnQuestNpc(merchant);
    assert.equal((await begin(sort, 3)).status, 200);
    const stranded = World.user.sessions[0];
    assert(World.pickupItem(stranded, stranded.actor, drop(stranded, 1060, 2)));
    await Inventory.flushCharacter(3);
    stranded.actor.fetchMaxLoad = () => 0;
    assert.equal(World.pickupItem(stranded, stranded.actor, drop(stranded, 17, 1)), false);
    await until(async () => /Merchant unavailable.*Weight limit.*retry/.test((await third()).activity),
        'missing merchant should pause a blocked pickup');
    assert((await third()).active);
    await Pilot.stop('Pilot', 3);
    assert.equal(qty(await Database.fetchItems(3), 1060), 6);
    assert.equal(qty(await Database.fetchItems(3), 57), price * 3);

    // The first weight penalty alone starts a visit. Signing in during
    // an uncommitted sale leaves the picked-up potions with the player.
    World.spawnQuestNpc({ selfId: merchant.fetchSelfId(), ...place });
    await Database.updateCharacterLocation(2, place);
    await Pilot.start('Other', 2, { kind: 'level', amount: 5, lootPolicy: 'unload' });
    const visiting = World.user.sessions[0];
    World.spawnItem(visiting, 1060, 3, { ...place, partyLootLeaderId: 2 });
    assert(World.pickupItem(visiting, visiting.actor, World.items.spawns.at(-1)));
    await Inventory.flushCharacter(2);
    const softLimit = 2 * visiting.actor.backpack.fetchTotalLoad();
    visiting.actor.fetchMaxLoad = () => softLimit;
    const gateSale = Promise.withResolvers(), originalSale = Database.sellItemsToNpc;
    let saleStarted = false;
    Database.sellItemsToNpc = async function(...args) {
        saleStarted = true;
        await gateSale.promise;
        return originalSale.apply(this, args);
    };
    let login;
    try {
        await until(() => saleStarted, 'a soft weight penalty did not trigger a merchant visit');
        login = Pilot.onAuthenticated('Other', { socket: new EventEmitter(), key1: 31, key2: 42 });
    } finally {
        Database.sellItemsToNpc = originalSale;
        gateSale.resolve();
    }
    await login;
    Pilot.enterGame({ username: 'Other', key1: 31, key2: 42 }, () => {});
    const handedBack = await Database.fetchItems(2);
    assert.equal(qty(handedBack, 1060), 3);
    assert.equal(qty(handedBack, 57), 0);
}

async function checkFullInventory() {
    const guide = invoke('GameServer/Bot/AI/BotBuffs').GUIDES.find(row => row.name === 'Elven Village');
    const catalog = require('../src/GameServer/Bot/Economy/TownServiceCatalog');
    const navigation = require('../src/GameServer/Bot/AI/CompanionNavigationRecovery');
    const [row] = catalog.candidates(catalog.ROLES.GENERIC_MERCHANT, guide.name, { from: guide });
    const merchant = World.spawnQuestNpc({ selfId: row.npcSelfId, locX: row.locX, locY: row.locY, locZ: row.locZ });
    const place = { locX: row.locX + 200, locY: row.locY, locZ: row.locZ };
    const move = navigation.move;
    let attempts = 0, retry, keeper;
    const hunt = invoke('GameServer/PlayerAutopilot/Hunt'), tick = hunt.tick;
    hunt.tick = run => {
        if (run.id === id && run.unloadRetry) retry = run.unloadRetry;
        return tick(run);
    };
    navigation.move = (session, actor, target, kind, opts) => {
        if (kind !== 'autopilot_merchant') return move(session, actor, target, kind, opts);
        attempts++;
        return { status: 'exhausted' };
    };
    const id = 6;
    const bot = { kind: 'progression', lootPolicy: 'bot', permissions: { marketTrade: false, changeEquipment: false } };
    const result = () => until(async () => {
        const row = (await Pilot.overview()).characters.find(character => character.id === id);
        return !row.active && row.activity;
    }, 'a full inventory should stop farming');
    try {
        await Database.execute([`INSERT INTO characters(id, username, name, classId, race, maxHp, hp, maxMp, mp,
            sex, face, hair, hairColor, locX, locY, locZ) VALUES(?, 'Pilot', 'FullFarmer', 0, 0, 100, 100, 50, 50,
            0, 0, 0, 0, ?, ?, ?)`, [id, place.locX, place.locY, place.locZ]]);
        await Database.setItemInstances(id, { selfId: 1, name: 'Short Sword', amount: 79 });
        await Pilot.start('Pilot', id, bot);
        const session = World.user.sessions[0];
        session.actor.fetchMaxLoad = () => 100000000;
        World.spawnItem(session, 1661, 1, { ...place, partyLootLeaderId: id });
        assert(World.pickupItem(session, session.actor, World.items.spawns.at(-1)));
        await Inventory.flushCharacter(id);
        // All slots are occupied, but no pickup has been refused yet.
        session.actor.state.setSeated(true);
        await until(() => retry, 'merchant failure should schedule another attempt');
        assert(!session.actor.state.fetchSeated(), 'a resting farmer must stand before walking to the merchant');
        assert.match(retry.activity, /Merchant unreachable.*Inventory full.*retry/);
        assert(retry.at > Date.now() + 50000);
        assert.equal(attempts, 1);
        assert.equal((await Database.fetchItems(id)).length, 80);
        retry.at = 0;
        await until(() => /conditions to change/.test(retry.activity), 'a second failed trip should park the farmer');
        assert.equal(attempts, 2);
        const checkWithoutTrip = async () => {
            const before = attempts, parked = retry;
            parked.at = 0;
            await until(() => parked.at > Date.now(), 'the waiting farmer did not check conditions');
            assert.equal(parked.ready, false);
            assert.equal(attempts, before);
            assert.equal(retry, parked);
        };
        for (let check = 0; check < 3; check++) await checkWithoutTrip();
        assert.equal(attempts, 2, 'unchanged NPCs must not send the farmer back to the merchant');

        const [warehouse] = catalog.candidates(catalog.ROLES.WAREHOUSE, guide.name, { from: place });
        const slots = options.default.GameServer.playerWarehouseSlots;
        keeper = World.spawnQuestNpc({ ...warehouse, selfId: warehouse.npcSelfId });
        session.actor.setLocXYZ(warehouse);
        retry.at = 0;
        await until(() => /Warehouse full.*conditions to change/.test(retry.activity) && retry.at > Date.now(),
            'the full warehouse should preserve the sale lot for the next retry');
        await checkWithoutTrip();
        assert.equal((await Database.fetchItems(id)).length, 80);
        options.default.GameServer.playerWarehouseSlots = slots + 1;
        retry.at = 0;
        try {
            await until(async () => (await Database.fetchPlayerWarehouseItems(id, 'Pilot')).some(i => i.selfId === 1661),
                'the same run should store unsold loot at the keeper');
        } finally {
            options.default.GameServer.playerWarehouseSlots = slots;
        }
        assert.equal((await Database.fetchItems(id)).length, 79);
        await until(async () => {
            const row = (await Pilot.overview()).characters.find(c => c.id === id);
            return row.active && /monster|hunting|travelling|resting/i.test(row.activity);
        }, 'farmer should resume after storage frees a slot');
        await Pilot.stop('Pilot', id);
        const [worn, spare] = await Database.fetchItems(id);
        await Database.execute(['UPDATE items SET equipped = 1, slot = 7 WHERE id = ?', [worn.id]]);
        await Database.execute(["UPDATE items SET selfId = 1060, name = 'Lesser Healing Potion', amount = 3 WHERE id = ?", [spare.id]]);
        await Database.setItemInstances(id, { selfId: 1661, name: 'Thief Key', amount: 1 });
        // Ordinary unloading still only considers loot collected since starting.
        await Pilot.start('Pilot', id, { kind: 'level', amount: 5, lootPolicy: 'unload' });
        assert.equal(await result(), 'Inventory full.');
        await Database.updateCharacterLocation(id, row);
        navigation.move = move;
        await Pilot.start('Pilot', id, bot);
        await until(async () => (await Database.fetchItems(id)).length < 80, 'full starting bag should unload existing surplus');
        const remaining = await Database.fetchItems(id);
        assert(remaining.some(item => item.id === worn.id && item.equipped));
        assert(remaining.some(item => item.id === spare.id && item.amount === 3));
        assert(remaining.some(item => item.selfId === 57 && item.amount > 0), 'the merchant paid for old surplus');
        await until(async () => {
            const character = (await Pilot.overview()).characters.find(c => c.id === id);
            return character.active && /monster|hunting|travelling|resting/i.test(character.activity);
        }, 'full starting bag should resume farming after the trip');
        await Pilot.stop('Pilot', id);
    } finally {
        hunt.tick = tick;
        navigation.move = move;
        if (keeper) World.despawnQuestNpc(keeper);
        World.despawnQuestNpc(merchant);
    }
}

async function checkUnloadEscape() {
    const id = 26, account = 'EscapeFarmer';
    const field = { locX: -3450, locY: -106245, locZ: -2752 };
    const Hunt = invoke('GameServer/PlayerAutopilot/Hunt');
    const Navigation = invoke('GameServer/Bot/AI/CompanionNavigationRecovery');
    const Payment = invoke('GameServer/Bot/Travel/TripPayment');
    const [shop] = invoke('GameServer/Bot/Economy/MarketOpportunity').npcOffers(736, 'Orc Village');
    const seller = World.spawnQuestNpc({ ...shop, selfId: shop.sourceId });
    const tick = Hunt.tick, move = Navigation.move;
    let run;
    Hunt.tick = current => { clearInterval(current.timer); run = current; };
    Navigation.move = (session, actor, target) => {
        if (!actor.teleportSequence) return { status: 'exhausted' };
        actor.setLocXYZ(target);
        return { status: 'moving' };
    };
    try {
        await Database.createAccount(account, 'fixture');
        await Database.execute([`INSERT INTO characters(id, username, name, classId, race, level, maxHp, hp, maxMp, mp,
            sex, face, hair, hairColor, locX, locY, locZ) VALUES(?, ?, 'EscapeFarmer', 0, 0, 31, 100, 100, 50, 50,
            0, 0, 0, 0, ?, ?, ?)`, [id, account, field.locX, field.locY, field.locZ]]);
        await Database.setItemInstances(id, { selfId: 1, name: 'Short Sword', amount: 79 });
        await Database.setItem(id, { selfId: 736, name: 'Scroll of Escape', amount: 2 });
        for (const interrupt of [true, false]) {
            run = null;
            await Pilot.start(account, id, { kind: 'progression', lootPolicy: 'bot', permissions: { marketTrade: false } });
            await until(() => run, 'autopilot did not start');
            const actor = run.session.actor;
            let finishCast;
            actor.attack.queueTimer = (callback, ms) => {
                assert.equal(ms, Payment.SCROLL_CAST_MS);
                assert(!finishCast, 'each failed unloading incident can spend only one scroll');
                finishCast = callback;
            };
            if (!interrupt) {
                const canUseSkill = actor.canUseSkill;
                actor.canUseSkill = () => false;
                try {
                    for (let i = 0; i < 30 && !run.unloadRetry; ++i) await tick(run);
                    assert(run.unloadRetry && !finishCast && Payment.hasActorScroll(actor),
                        'a refused cast must keep the last scroll');
                    for (let i = 0; i < 30 && !/conditions to change/.test(run.activity); ++i) {
                        if (run.unloadRetry) run.unloadRetry.at = 0;
                        await tick(run);
                    }
                    assert.match(run.activity, /conditions to change/);
                } finally { actor.canUseSkill = canUseSkill; }
                run.unloadRetry.at = 0;
            }
            for (let i = 0; i < 30 && !finishCast; ++i) await tick(run);
            assert(finishCast, 'failed field routes should trigger the native scroll cast');
            assert.equal(Payment.hasActorScroll(actor), interrupt);
            await tick(run);
            assert(run.trip.castingEscape, 'the trip must wait for the cast to land');
            if (interrupt) actor.state.setCasts(false);
            finishCast();
            if (interrupt) {
                for (let i = 0; i < 40; ++i) {
                    if (run.unloadRetry) run.unloadRetry.at = 0;
                    await tick(run);
                }
                assert.match(run.activity, /Waiting for unloading conditions to change/);
                assert.deepEqual(Hunt.loc(actor), field);
            } else {
                await until(() => !run.session.pendingActorTeleport, 'recall did not land');
                let walletBeforeRestock;
                for (let i = 0; i < 100 && run.trip; ++i) {
                    const wallet = Payment.actorAdena(actor);
                    const buying = wallet > 0 && !run.trip.stops.length && !Payment.hasActorScroll(actor);
                    if (buying) {
                        // A valid shop counter can be wider than the range of a private stall.
                        const counter = invoke('GameServer/Bot/AI/TownNpcApproach');
                        const target = counter.npcTarget(seller);
                        const point = [0, Math.PI / 2, Math.PI, -Math.PI / 2].map(angle => ({
                            locX: target.locX + Math.round(165 * Math.cos(angle)),
                            locY: target.locY + Math.round(165 * Math.sin(angle)), locZ: target.locZ
                        })).find(point => counter.canInteract(point, target));
                        assert(point, 'the seller should have a visible counter position in range');
                        actor.setLocXYZ(point);
                    }
                    await tick(run);
                    if (buying) assert(run.marketTrade, 'buy from the counter without another walk');
                    if (run.marketTrade) { walletBeforeRestock = wallet; await run.marketTrade; }
                }
                assert.equal(run.trip, null, 'the merchant visit should finish from town');
                const bag = await Database.fetchItems(id);
                assert(bag.length < 79, 'consuming a scroll alone must not finish unloading');
                assert.equal(bag.find(row => row.selfId === 736)?.amount, 1, 'buy exactly one replacement at the local seller');
                assert.equal(bag.find(row => row.selfId === 57).amount, walletBeforeRestock - shop.price);
            }
            await Pilot.stop(account, id);
        }
    } finally {
        Hunt.tick = tick;
        Navigation.move = move;
        World.despawnQuestNpc(seller);
        if (run && !run.reason) await Pilot.stop(account, id);
    }
}

async function checkOverweightUnloading({ begin, api }) {
    const id = 20, account = 'OverweightFarmer';
    const guide = invoke('GameServer/Bot/AI/BotBuffs').GUIDES.find(row => row.name === 'Elven Village');
    const Catalog = require('../src/GameServer/Bot/Economy/TownServiceCatalog');
    const [first] = Catalog.candidates(Catalog.ROLES.GENERIC_MERCHANT, guide.name, { from: guide });
    const place = { locX: first.locX + 200, locY: first.locY, locZ: first.locZ };
    const [blocked, reachable] = Catalog.candidates(Catalog.ROLES.GENERIC_MERCHANT, guide.name, { from: place });
    const merchant = World.spawnQuestNpc({ ...blocked, selfId: blocked.npcSelfId });
    const [otherTown] = Catalog.rowsForTown('Oren', Catalog.ROLES.GENERIC_MERCHANT);
    const Navigation = require('../src/GameServer/Bot/AI/CompanionNavigationRecovery');
    const Hunt = require('../src/GameServer/PlayerAutopilot/Hunt');
    const Progression = require('../src/GameServer/PlayerAutopilot/Progression');
    const move = Navigation.move, tick = Hunt.tick, progress = Progression.tick;
    // The route fixture controls where this character can walk between service checks.
    Progression.tick = run => {
        if (run.id !== id) return progress(run);
    };
    const targets = [];
    let reviews = 0, alternative, otherMerchant;
    Navigation.move = (session, actor, target, kind, options) => {
        if (kind !== 'autopilot_merchant' || actor.fetchId() !== id) return move(session, actor, target, kind, options);
        const npc = target.npcSelfId && [merchant, alternative, otherMerchant]
            .find(candidate => candidate?.fetchSelfId() === target.npcSelfId);
        const x = npc?.fetchLocX() ?? target.locX;
        targets.push(x);
        if (x !== reachable.locX) return { status: 'exhausted' };
        actor.setLocXYZ(reachable);
        return { status: 'started' };
    };
    Hunt.tick = run => {
        // Run several loot reviews after the failed trip without waiting 30 seconds each time.
        if (run.id === id && run.lastUnload && !run.trip && !run.unloadResult) {
            run.nextLootReview = 0;
            reviews++;
        }
        return tick(run);
    };
    try {
        await Database.createAccount(account, 'fixture');
        await Database.execute([`INSERT INTO characters(id, username, name, classId, race, level, maxHp, hp, maxMp, mp,
            sex, face, hair, hairColor, locX, locY, locZ) VALUES(?,?,?,0,0,31,100,100,50,50,0,0,0,0,?,?,?)`,
            [id, account, account, place.locX, place.locY, place.locZ]]);
        const goal = { kind: 'progression', lootPolicy: 'bot', permissions: { marketTrade: false, changeEquipment: false } };
        assert.equal((await begin(goal, id)).status, 200);
        const session = World.user.sessions.find(row => row.actor?.fetchId() === id);
        const actor = session.actor;
        const relocate = point => {
            actor.automation.abortAll(actor);
            actor.setLocXYZ(point);
        };
        const reviewLoot = () => {
            const nextReview = reviews + 3;
            return until(() => reviews >= nextReview, 'hunter did not review its cargo');
        };
        actor.setHp(actor.fetchMaxHp());
        actor.setMp(actor.fetchMaxMp());
        actor.setCp(actor.fetchMaxCp());
        const award = async amount => {
            World.spawnItem(session, 1661, amount, { ...place, partyLootLeaderId: id });
            assert(World.pickupItem(session, actor, World.items.spawns.at(-1)));
            await Inventory.flushCharacter(id);
        };
        const keys = () => actor.backpack.fetchItemFromSelfId(1661)?.fetchAmount() || 0;
        await award(10);
        const limit = actor.backpack.fetchTotalLoad() * 2;
        actor.fetchMaxLoad = () => limit;
        const bagMarks = require('../src/GameServer/Bot/Population/SurvivalFloor').bagMarks;
        assert.deepEqual(bagMarks(actor), { weight: 1, full: 0 });
        await until(() => reviews >= 3, 'overweight hunter did not return from the failed errand');
        assert.deepEqual(targets, [blocked.locX], 'the same cargo must not send the hunter back to an unreachable merchant');
        assert((await api('status')).data.characters.find(row => row.id === id).active);
        assert.equal(keys(), 10);

        await award(1);
        await reviewLoot();
        assert.deepEqual(targets, [blocked.locX], 'new loot cannot fix the failed route');
        assert.equal(keys(), 11);

        otherMerchant = World.spawnQuestNpc({ ...otherTown, selfId: otherTown.npcSelfId });
        relocate({ ...otherTown, locX: otherTown.locX + 250 });
        await until(() => targets.includes(otherTown.locX), 'a different town should offer a new route');
        await reviewLoot();
        relocate(place);
        await reviewLoot();
        assert.deepEqual(targets, [blocked.locX, otherTown.locX], 'returning to town should remember the failed route');

        relocate(place);
        alternative = World.spawnQuestNpc({ ...reachable, selfId: reachable.npcSelfId });
        await until(() => keys() === 0, 'cargo did not reach the alternate merchant');
        assert.deepEqual(targets, [blocked.locX, otherTown.locX, reachable.locX]);
        assert((await Database.fetchItems(id)).some(item => item.selfId === 57 && item.amount > 0));
    } finally {
        Hunt.tick = tick;
        Progression.tick = progress;
        Navigation.move = move;
        await Pilot.stop(account, id);
        World.despawnQuestNpc(merchant);
        if (alternative) World.despawnQuestNpc(alternative);
        if (otherMerchant) World.despawnQuestNpc(otherMerchant);
    }
}

async function checkDeathRecovery({ begin, api }) {
    const id = 21, account = 'DeathRecovery';
    const corpse = { locX: 10000, locY: 10000, locZ: -2000 };
    const town = require('../src/GameServer/World/TownRespawn').getRespawnCoords(corpse.locX, corpse.locY, corpse.locZ);
    const { loc } = require('../src/GameServer/PlayerAutopilot/Hunt');
    const Generics = invoke(path.actor);
    const state = async () => (await api('status')).data.characters.find(row => row.id === id);
    const session = () => World.user.sessions.find(row => row.actor?.fetchId() === id);
    const saved = async () => (await Database.execute(['SELECT hp, locX, locY, locZ FROM characters WHERE id = ?', [id]]))[0];
    const level = { kind: 'level', amount: 5, lootPolicy: 'keep' };
    const progression = { kind: 'progression', lootPolicy: 'keep', permissions: { marketTrade: false } };
    const setSavedCorpse = () => Database.execute(['UPDATE characters SET hp = 0, locX = ?, locY = ?, locZ = ? WHERE id = ?',
        [corpse.locX, corpse.locY, corpse.locZ, id]]);
    const checkRevived = actor => {
        assert.equal(actor.state.fetchDead(), false);
        assert(actor.fetchHp() > 0);
        assert.deepEqual(loc(actor), town);
    };
    let client;
    try {
        await Database.createAccount(account, 'fixture');
        await Database.execute([`INSERT INTO characters(id, username, name, classId, race, maxHp, hp, maxMp, mp,
            sex, face, hair, hairColor, locX, locY, locZ) VALUES(?,?,?,0,0,100,100,50,50,0,0,0,0,?,?,?)`,
            [id, account, account, corpse.locX, corpse.locY, corpse.locZ]]);
        const item = { kind: 'item', itemId: 1864, amount: 5, lootPolicy: 'keep' };
        for (const goal of [level, item, progression]) {
            await Database.updateCharacterLocation(id, corpse);
            assert.equal((await begin(goal, id)).status, 200);
            const dying = session();
            if (goal === item) {
                World.spawnItem(dying, item.itemId, 2, { ...corpse, partyLootLeaderId: id });
                assert(World.pickupItem(dying, dying.actor, World.items.spawns.at(-1)));
                await Inventory.flushCharacter(id);
            }
            dying.actor.setHp(0);
            if (goal !== progression) Generics.die(dying, dying.actor);
            await until(() => dying.deathTimerStart, 'hunting death should enter recovery');
            dying.deathTimerStart = Date.now() - 13000;
            await until(() => !dying.actor.isDead() && dying.actor.fetchHp() > 0, 'town recovery timed out');
            checkRevived(dying.actor);
            const row = await state();
            assert(row.active && row.goal.kind === goal.kind);
            if (goal === item) {
                assert.equal(row.collected, 2);
                World.spawnItem(dying, item.itemId, 3, { ...town, partyLootLeaderId: id });
                assert(World.pickupItem(dying, dying.actor, World.items.spawns.at(-1)));
                await until(async () => (await state()).activity === 'Goal reached', 'the original item goal should finish');
                assert.equal((await state()).collected, 5);
            } else {
                await until(async () => {
                    const recovered = await state();
                    return recovered.active && recovered.activity !== 'Waiting to restart in town';
                }, 'the same run should take a farming turn after the town restart');
            }
            await Pilot.stop(account, id);
        }

        await setSavedCorpse();
        for (const goal of [level, progression]) {
            assert.equal((await begin(goal, id)).status, 200);
            assert((await state()).active);
            checkRevived(session().actor);
            assert.equal(session().pendingActorTeleport, undefined);
            await Pilot.stop(account, id);
            const { hp, ...position } = await saved();
            assert(hp > 0);
            assert.deepEqual(position, town, 'an immediate handoff must keep the town restart');
            await setSavedCorpse();
        }

        const sent = [];
        client = new Session({ write() {}, destroyed: false });
        client.setAccountId(account);
        client.dataSendToMe = packet => sent.push(packet);
        await invoke('GameServer/Network/Request/CharSelected')(client, Buffer.alloc(5));
        await invoke('GameServer/Network/Request/EnterWorld')(client);
        assert.equal(client.actor.fetchHp(), 0);
        assert.equal(client.actor.state.fetchDead(), true);
        const deathPacket = invoke('GameServer/Network/Response').die(id);
        assert(sent.some(packet => Buffer.isBuffer(packet) && packet.equals(deathPacket)), 'the C4 client must receive the restart menu');
        invoke('GameServer/Network/Request/RestartPoint')(client, Buffer.alloc(5));
        await until(() => !client.pendingActorTeleport, 'client town restart did not arrive');
        checkRevived(client.actor);
        assert(client.actor.canReplenishVitals());
    } finally {
        if (client) client.error();
        await Pilot.stop(account, id);
        await invoke('GameServer/Persistence/CharacterWriteQueue').flushCharacter(id);
    }
}

async function checkDwarfSpoil({ begin, api }) {
    const SpoilSweep = invoke('GameServer/Npc/SpoilSweep');
    const PendingSweep = invoke('GameServer/Bot/AI/PendingSweep');
    const Formulas = invoke('GameServer/Formulas');
    const originals = { npcs: Data.npcs, rewards: Data.npcRewards, lands: Formulas.calcSpoilSuccess,
        canStartSweep: PendingSweep.canStart };
    const account = 'Spoiler', id = 7;
    const place = { locX: 10000, locY: 10000, locZ: -2000 };
    const varnish = { selfId: 1865, min: 2, max: 2, chance: 100 };
    const spoil = items => [{ selfId: 1, rewards: [], spoils: [{ overall: 100, items }] }];
    Data.npcs = Data.npcs.map(row => row.selfId === 1 ? { ...row, template: { ...row.template, level: 40 } } : row);
    Data.npcRewards = spoil([varnish]);
    Formulas.calcSpoilSuccess = () => true;
    const spawn = (at = place) => {
        const npc = World.spawnQuestNpc({ selfId: 1, ...at, locX: at.locX + 12 });
        npc.setHp(1);
        return npc;
    };
    const status = async () => (await api('status')).data.characters.find(row => row.id === id);
    const amount = (rows, selfId = 1865) => rows.filter(row => row.selfId === selfId)
        .reduce((total, row) => total + row.amount, 0);
    const level = { kind: 'level', amount: 41, lootPolicy: 'keep' };
    const item = { kind: 'item', itemId: 1865, amount: 2, lootPolicy: 'warehouse' };
    let keeper;
    try {
        await Database.createAccount(account, 'fixture');
        await Database.execute([`INSERT INTO characters(id, username, name, classId, race, level, maxHp, hp, maxMp, mp,
            sex, face, hair, hairColor, locX, locY, locZ) VALUES(?, ?, 'DwarfFarmer', 55, 4, 40, 1000, 1000, 300, 300, 0, 0, 0, 0, ?, ?, ?)`,
            [id, account, place.locX, place.locY, place.locZ]]);
        const untrained = await begin(item, id);
        assert.equal(untrained.status, 400);
        assert.match(untrained.data.error, /requires a character with Spoil and Sweeper/);
        await Database.setSkill({ selfId: 254, name: 'Spoil', level: 5 }, id);
        await Database.setSkill({ selfId: 42, name: 'Sweeper', level: 1 }, id);

        // Force the death notification to defer so the level hunt must dispatch the queued Sweep itself.
        const levelMob = spawn();
        PendingSweep.canStart = () => false;
        assert.equal((await begin(level, id)).status, 200);
        await until(() => levelMob.model.spoil?.swept, 'level hunt did not sweep the spoiled monster');
        await Pilot.stop(account, id);
        PendingSweep.canStart = originals.canStartSweep;
        assert.equal(amount(await Database.fetchItems(id)), 2);

        const itemMob = spawn();
        assert.equal((await begin(item, id)).status, 200);
        await until(async () => !(await status()).active, 'spoil-only item order did not finish');
        assert.equal((await status()).activity, 'Goal reached');
        assert.equal((await status()).collected, 2);
        assert(itemMob.model.spoil?.swept);
        assert.equal(amount(await Database.fetchItems(id)), 2, 'pre-existing items stay in the bag');
        assert.equal(amount(await Database.fetchPlayerWarehouseItems(id, account)), 2);

        const catalog = invoke('GameServer/Bot/Economy/TownServiceCatalog');
        const station = catalog.candidates(catalog.ROLES.WAREHOUSE, 'Elven Village').find(row => row.npcSelfId !== 8225);
        keeper = World.spawnQuestNpc({ selfId: station.npcSelfId, ...station });
        await Database.updateCharacterLocation(id, { ...station, locX: station.locX + 70 });
        const progression = { kind: 'progression', lootPolicy: 'unload', permissions: { marketTrade: false } };
        assert.equal((await begin(progression, id)).status, 200);
        const session = World.user.sessions[0];
        const bag = session.actor.backpack;
        const weightAtFour = bag.fetchTotalLoad() + 2 * bag.fetchItemFromSelfId(1865).fetchMass();
        session.actor.fetchMaxLoad = () => 2 * weightAtFour;
        const corpse = spawn(invoke('GameServer/PlayerAutopilot/Hunt').loc(session.actor));
        assert(SpoilSweep.markSpoiled(session, session.actor, corpse, session.actor.skillset.fetchSkill(254)));
        corpse.setHp(0);
        corpse.state.setDead(true);
        invoke('GameServer/Actor/Generics/NpcDied')(session, session.actor, corpse);
        await until(async () => amount(await Database.fetchPlayerWarehouseItems(id, account)) === 4,
            'free progression did not sweep and unload the spoil with the warehouse keeper');
        assert(corpse.model.spoil.swept);
        await Pilot.stop(account, id);
        assert.equal(amount(await Database.fetchItems(id)), 2);

        Data.npcRewards = spoil([varnish, { selfId: 1864, min: 3, max: 3, chance: 100 }]);
        await Database.updateCharacterLocation(id, place);
        await Database.setItemInstances(id, { selfId: 1, name: 'Short Sword', amount: 99 });
        for (const [goal, reason] of [[level, 'Inventory full. The spoil is on the corpse.'],
            [{ ...item, lootPolicy: 'keep' }, 'Goal reached']]) {
            const fullMob = spawn();
            assert.equal((await begin(goal, id)).status, 200);
            World.user.sessions[0].actor.fetchMaxLoad = () => 100000000;
            require('../src/GameServer/Items/C4WeightPenalty').sync(World.user.sessions[0].actor);
            await until(async () => !(await status()).active, 'full spoiler did not stop');
            assert.equal((await status()).activity, reason);
            if (goal.kind === 'item') assert.equal((await status()).collected, goal.amount);
            assert(SpoilSweep.isUnswept(fullMob));
            assert.deepEqual(fullMob.model.spoil.remainingAwards.map(row => [row.selfId, row.amount]), [[1864, 3]]);
        }
        const contents = await Database.fetchItems(id);
        assert.equal(contents.length, 100);
        assert.equal(amount(contents), 6);
        assert.equal(amount(contents, 1864), 0);
    } finally {
        if (keeper) World.despawnQuestNpc(keeper);
        PendingSweep.canStart = originals.canStartSweep;
        Formulas.calcSpoilSuccess = originals.lands;
        Data.npcRewards = originals.rewards;
        Data.npcs = originals.npcs;
    }
}

async function checkAutopilotParty({ begin, api }) {
    const Parties = invoke('GameServer/Bot/Population/BackgroundPartyState');
    const Life = invoke('GameServer/Bot/Population/BotLifeState');
    const Goals = invoke('GameServer/Bot/Population/PartyGoalCalculation');
    const Lifecycle = invoke('GameServer/Bot/Population/HotPartyLifecycle');
    const Hot = invoke('GameServer/Bot/AI/HotBackgroundParty');
    const Shared = invoke('GameServer/Network/Shared');
    const BotSession = invoke('GameServer/Bot/BotSession');
    const members = [];
    const account = 'PartyPilot', id = 8;
    const place = { locX: 15000, locY: 15000, locZ: -2000 };
    const partyId = 'autopilot-party-test', botIds = [9, 10];
    const original = { coldNear: Life.coldNear, cachedState: Life.cachedState, activate: Lifecycle.activate, recruit: Goals.recruitCheck };
    const publish = status => Parties.acceptRow({ partyId, status, leaderId: botIds[0], memberIdsJson: JSON.stringify(botIds), statsJson: '{}' });
    const status = async () => (await api('status')).data.characters.find(row => row.id === id);
    const free = { kind: 'progression', lootPolicy: 'keep', permissions: { marketTrade: false, changeEquipment: false } };
    const group = { ...free, permissions: { ...free.permissions, joinParty: true } };
    let checks = 0, willing = false;
    Goals.recruitCheck = (party, roster) => {
        assert.equal(party.partyId, partyId);
        assert.deepEqual(roster.map(state => state.characterId), [...botIds, id]);
        checks++;
        return willing ? {} : null;
    };
    try {
        for (const [characterId, name] of [[id, account], ...botIds.map(botId => [botId, 'bot_fixture' + botId])]) {
            await Database.createAccount(name, 'fixture');
            await Database.execute([`INSERT INTO characters(id, username, name, classId, race, maxHp, hp, maxMp, mp,
                sex, face, hair, hairColor, locX, locY, locZ) VALUES(?, ?, ?, 0, 0, 100, 100, 50, 50, 0, 0, 0, 0, ?, ?, ?)`,
                [characterId, name, name, place.locX, place.locY, place.locZ]]);
            if (characterId === id) continue;
            const bot = new BotSession(name);
            const [character] = await Shared.fetchCharacters(name);
            bot.setActor({ ...character, ...utils.crushOb(await Shared.fetchClassInformation(character.classId)) });
            bot.hotBackgroundPartyId = partyId;
            World.insertUser(bot);
            await bot.actor.enterWorld();
            members.push(bot);
        }
        const [leader] = members;
        publish('hot');
        assert.equal((await begin({ ...free, permissions: { joinParty: 'true' } }, id)).status, 400);
        assert.equal((await begin(free, id)).status, 200);
        await until(() => World.user.sessions.find(row => row.playerAutopilot)?.botStatus, 'default autopilot did not tick');
        assert.deepEqual(Hot.roster(leader), members);
        assert.equal(checks, 0);
        await Pilot.stop(account, id);

        assert.equal((await begin(group, id)).status, 200);
        await until(() => checks > 0, 'autopilot did not consult the usual recruitment policy');
        assert.deepEqual(Hot.roster(leader), members);
        await Pilot.stop(account, id);
        willing = true;
        assert.equal((await begin(group, id)).status, 200);
        await until(async () => /^In party with /.test((await status()).activity), 'autopilot did not join the hot party');
        const pilot = World.user.sessions.find(row => row.playerAutopilot);
        assert.deepEqual(Hot.roster(leader), [...members, pilot]);
        assert.deepEqual(Parties.find(partyId).memberIds, botIds);
        const limit = Math.min(5, invoke('GameServer/Bot/Population/PopulationConfig').partyMaxSize);
        const recruits = Array.from({ length: limit - members.length }, (_, index) => ({
            actor: { fetchId: () => 100 + index, fetchLevel: () => pilot.actor.fetchLevel() }
        }));
        const result = await invoke('GameServer/Bot/AI/HotCompetitionParty').form([
            { party: Parties.find(partyId), sessions: members }, { sessions: recruits }
        ], { at: Date.now() }, () => false);
        assert.deepEqual(result, { ok: false, reason: 'party_unavailable' }, 'the guest occupies a recruitment slot');
        assert(World.pvpPartyMembershipKeys(pilot).includes('party:' + partyId));
        assert.equal(invoke('GameServer/Bot/AI/HotActorLodPolicy').evaluate(leader, []).tier, 'full');
        World.spawnItem(leader, 57, 30, { ...place, partyLootLeaderId: botIds[0] });
        assert(World.pickupItem(leader, leader.actor, World.items.spawns.at(-1)));
        await Inventory.flushCharacter(id);
        assert.equal((await Database.fetchItems(id)).find(item => item.selfId === 57).amount, 10);

        const before = pilot.actor.fetchExp(), leaderBefore = leader.actor.fetchExp();
        const mob = World.spawnQuestNpc({ selfId: 1, ...place, locX: place.locX + 12 });
        mob.setHp(1);
        leader.backgroundHuntTarget = mob;
        await until(() => mob.isDead() && pilot.actor.fetchExp() > before && leader.actor.fetchExp() > leaderBefore,
            'the autopilot did not fight and share experience with the party');
        const revival = invoke('GameServer/Bot/AI/PartyRevivalService'), shouldRestart = revival.shouldTownRespawn;
        let rescueChecks = 0;
        revival.shouldTownRespawn = () => { rescueChecks++; return false; };
        try {
            pilot.actor.setHp(0);
            invoke(path.actor).die(pilot, pilot.actor);
            await until(() => pilot.deathTimerStart, 'party member did not enter recovery');
            pilot.deathTimerStart = Date.now() - 20000;
            await until(() => rescueChecks > 0, 'party rescue did not get its opportunity');
            assert(pilot.actor.isDead());
            pilot.deathTimerStart = Date.now() - 91000;
            await until(() => !pilot.actor.isDead(), 'endless party combat should fall back to town');
            assert(pilot.actor.fetchHp() > 0 && (await status()).active);
        } finally {
            revival.shouldTownRespawn = shouldRestart;
        }
        await Pilot.stop(account, id);
        assert.deepEqual(Hot.roster(leader), members);
        assert.equal(pilot.hotBackgroundPartyId, null);

        await Database.updateCharacterLocation(id, place);
        publish('active');
        const cold = botIds.map(characterId => ({ characterId, phase: 'cold', level: 1, loc: place,
            party: { partyId }, vitals: { hp: 100 } }));
        Life.cachedState = characterId => cold.find(state => state.characterId === characterId) || original.cachedState.call(Life, characterId);
        Life.coldNear = async () => cold;
        let activated = false;
        Lifecycle.activate = async (found, reason, options) => {
            assert.equal(found, partyId);
            assert.equal(reason, 'near_player');
            assert(options.playerLoc && options.raidFanout === false);
            activated = true;
            return { ok: true, party: publish('hot') };
        };
        assert.equal((await begin(group, id)).status, 200);
        await until(async () => /^In party with /.test((await status()).activity), 'autopilot did not activate and join its nearby party');
        assert(activated && checks >= 2);
        await Pilot.onAuthenticated(account);
        assert.equal((await status()).activity, 'Player signed in');
        assert.deepEqual(Hot.roster(leader), members);
        assert.deepEqual(await Database.execute(['SELECT characterId FROM bot_life_state WHERE characterId = ?', [id]]), []);
    } finally {
        Life.coldNear = original.coldNear;
        Life.cachedState = original.cachedState;
        Lifecycle.activate = original.activate;
        Goals.recruitCheck = original.recruit;
        await Pilot.stop(account, id);
        publish('dissolved');
        for (const member of members) {
            World.retireUserActor(member, member.actor);
            World.removeUser(member);
            member.actor.destructor();
        }
    }
}

async function checkClanRecruitment({ begin, api }) {
    const Clan = invoke('GameServer/Clan/ClanService');
    const Rules = invoke('GameServer/Clan/ClanRules');
    const Memory = invoke('GameServer/Social/InteractionMemoryRuntime');
    const Shared = invoke('GameServer/Network/Shared');
    const BotSession = invoke('GameServer/Bot/BotSession');
    const leaderId = 11, officerId = 12, familiarId = 13, trustOnlyId = 14, huntOnlyId = 15;
    const bots = [];
    const accounts = ['RecruitLeader', 'RecruitOfficer', 'bot_pop_familiar', 'bot_pop_trust', 'bot_pop_hunt'];
    const solo = { kind: 'progression', lootPolicy: 'keep', permissions: { marketTrade: false, changeEquipment: false } };
    const automatic = { ...solo, permissions: { ...solo.permissions, recruitClan: true } };
    const status = async id => (await api('status')).data.characters.find(row => row.id === id);
    const current = id => World.user.sessions.find(row => row.playerAutopilot && row.actor?.fetchId() === id);

    try {
        for (const [offset, account] of accounts.entries()) {
            const id = leaderId + offset;
            await Database.createAccount(account, 'fixture');
            await Database.execute([`INSERT INTO characters(id, username, name, classId, race, maxHp, hp, maxMp, mp,
                sex, face, hair, hairColor, locX, locY, locZ) VALUES(?, ?, ?, 0, 0, 100, 100, 50, 50, 0, 0, 0, 0, 15000, 15000, -2000)`,
                [id, account, account]]);
            if (id <= officerId) continue;
            const session = new BotSession(account);
            const [row] = await Shared.fetchCharacters(account);
            session.setActor({ ...row, ...utils.crushOb(await Shared.fetchClassInformation(row.classId)) });
            World.insertUser(session);
            await session.actor.enterWorld();
            bots.push(session);
        }
        const clanId = (await Database.createClan({ name: 'FellowHunters', leaderId })).insertId;
        await Database.updateCharacterClan(leaderId, clanId, Rules.CP_ALL, 0, 0);
        await Database.updateCharacterClan(officerId, clanId, Rules.CP_CL_JOIN_CLAN, 0, 0);
        await Clan.reload();
        assert.equal((await status(leaderId)).clanLeader, true);
        assert.equal((await status(officerId)).clanLeader, false);

        const at = Date.now();
        const learn = (sourceId, targetId, types) => Memory.recordBatch(types.map((type, i) => ({
            key: `recruit-fixture:${sourceId}:${targetId}:${type}:${i}`, sourceId, targetId, type, at
        })));
        assert((await learn(familiarId, leaderId, ['gift', 'gift', 'gift'])).ok);
        assert((await learn(trustOnlyId, leaderId, ['gift', 'gift', 'gift', 'gift'])).ok);
        assert((await learn(huntOnlyId, leaderId, ['hunted_together'])).ok);
        assert((await learn(familiarId, officerId, ['hunted_together', 'gift', 'gift', 'gift'])).ok);

        assert.equal((await begin(automatic, officerId)).status, 200);
        await until(() => current(officerId)?.botStatus, 'the officer autopilot did not tick');
        await Pilot.stop(accounts[1], officerId);
        assert(bots.every(bot => !bot.actor.fetchClanId()), 'only the clan leader may recruit automatically');

        assert.equal((await begin(automatic, leaderId)).status, 200);
        await until(() => current(leaderId)?.botStatus, 'the clan leader autopilot did not tick');
        await Pilot.stop(accounts[0], leaderId);
        assert(bots.every(bot => !bot.actor.fetchClanId()), 'both trust and a shared hunt are required');

        assert((await learn(familiarId, leaderId, ['hunted_together'])).ok);
        assert.equal((await begin(solo, leaderId)).status, 200);
        assert.equal((await status(leaderId)).goal.permissions.recruitClan, false);
        await until(() => current(leaderId)?.botStatus, 'the default clan leader autopilot did not tick');
        await Pilot.stop(accounts[0], leaderId);
        assert(bots.every(bot => !bot.actor.fetchClanId()), 'recruitment is disabled by default');

        assert.equal((await begin(automatic, leaderId)).status, 200);
        await until(() => bots[0].actor.fetchClanId() === clanId, 'the leader did not recruit the trusted hunting partner');
        await Pilot.stop(accounts[0], leaderId);
        assert.equal((await status(leaderId)).goal.permissions.recruitClan, true);
        assert.deepEqual(Clan.findById(clanId).members.map(member => member.id).sort((a, b) => a - b),
            [leaderId, officerId, familiarId]);
        assert.equal((await Database.fetchClanSimulationClans()).find(row => row.clanId === clanId).mode, 'player_managed');
        assert(bots.slice(1).every(bot => !bot.actor.fetchClanId()));

        const invite = () => Database.updateCharacterClan(trustOnlyId, clanId, 0, 0, 0, { inviterId: leaderId, requireLeader: true });
        const invites = await Promise.all([invite(), invite()]);
        assert.equal(invites.filter(result => result.affectedRows === 1).length, 1);
        assert.equal(invites.find(result => result.ok === false).code, 'target_has_clan');
    } finally {
        await Pilot.stop(accounts[0], leaderId).catch(() => {});
        await Pilot.stop(accounts[1], officerId).catch(() => {});
        for (const bot of bots) {
            World.retireUserActor(bot, bot.actor);
            World.removeUser(bot);
            bot.actor.destructor();
        }
    }
}

async function checkFreePlay() {
    const free = { kind: 'progression', lootPolicy: 'keep', permissions: { marketTrade: false, changeEquipment: false } };
    const buffs = invoke('GameServer/Bot/AI/BotBuffs');
    const guide = buffs.GUIDES.find(row => row.name === 'Elven Village');
    await Database.updateCharacterLocation(2, guide);
    const npc = World.spawnQuestNpc({ selfId: guide.npcSelfId, ...guide });
    await Database.setSkill({ selfId: 1068, name: 'Might', level: 1 }, 2);
    await Pilot.start('Other', 2, free);
    const visitor = World.user.sessions[0], effects = invoke('GameServer/Effects/EffectStore');
    const buffTick = invoke('GameServer/PlayerAutopilot/Buffs').tick;
    for (const errand of ['walk', 'market']) {
        // Catch a passing hunter before the next movement segment carries it out of town.
        const run = { session: visitor, marketVisit: errand === 'market' ? {} : null };
        visitor.spotRelocation = errand === 'walk' ? { method: 'walk', spotId: 'test-spot' } : undefined;
        let cancelled = false;
        visitor.pendingPathRequest = { cancel() { cancelled = true; } };
        visitor.actor.setLocXYZ({ ...guide, locX: guide.locX + buffs.GUIDE_TOWN_RADIUS + 1 });
        assert.equal(buffTick(run), false, 'a distant guide leaves the route intact');
        visitor.actor.setLocXYZ({ ...guide, locX: guide.locX + 6000 });
        visitor.actor.state.setCombats(true);
        assert.equal(buffTick(run), false, 'combat takes priority over the guide');
        visitor.actor.state.setCombats(false);
        assert(!cancelled);
        assert(buffTick(run), 'a reachable guide takes priority over ' + errand);
        assert.equal(visitor.plan, 'getting_buffed');
        assert.equal(visitor.resumeAfterBuff.newbieGuide, guide);
        assert(cancelled && !visitor.pendingPathRequest && !visitor.spotRelocation && !run.marketVisit);
        if (errand === 'walk') invoke('GameServer/Bot/AI/States/GettingBuffedState').endCompanionVisit(visitor, visitor.actor);
    }
    assert(buffs.needsNewbieRefresh(visitor.actor, 0), 'starting the trip does not grant remote buffs');
    visitor.actor.setLocXYZ({ ...guide, locX: guide.locX + 350 });
    await until(() => !buffs.needsNewbieRefresh(visitor.actor, 0), 'the guide should bless the visitor');
    assert(Math.hypot(visitor.actor.fetchLocX() - guide.locX, visitor.actor.fetchLocY() - guide.locY) <=
        invoke('GameServer/Bot/AI/TownNpcApproach').OPEN_INTERACTION_READY_RADIUS);
    await until(() => effects.list(visitor.actor).some(effect => Number(effect.id) === 1068), 'learned Might should land on its caster');
    await Pilot.stop('Other', 2);
    World.despawnQuestNpc(npc);

    const place = { locX: 83400, locY: 148000, locZ: -3400 };
    for (const id of [2, 3]) await Database.updateCharacterLocation(id, place);
    const [{ insertId }] = await Database.setItemInstances(3, { selfId: 1865, name: 'Varnish', amount: 3 });
    await Pilot.start('Other', 2, free);
    await Pilot.start('Pilot', 3, { kind: 'level', amount: 10, lootPolicy: 'keep' });
    const [buyer, seller] = World.user.sessions;
    await World.purchaseItem(buyer, 57, 1000000);
    await World.purchaseItem(seller, 57, 100000);
    const stall = { kind: 'player', storeType: 1, ownerId: 3, revision: 1,
        items: [{ objectId: Number(insertId), selfId: 1865, price: 150, count: 3 }] };
    seller.actor.setPrivateStore(stall);
    seller.actor.setPrivateStoreType(1);
    const market = invoke('GameServer/PlayerAutopilot/Market');
    const run = { id: 2, session: buyer, goal: { kind: 'progression', lootPolicy: 'bot', permissions: buyer.autopilotPermissions },
        account: 'Other', cargo: new Map(),
        wish: { activity: 'shopping', itemId: 1865, amount: 2, unitPrice: 150, town: 'Giran' } };
    assert.equal(market.tick(run), false, 'market gate blocks the native order');
    buyer.autopilotPermissions.marketTrade = true;
    assert(market.tick(run), 'the buyer should take the nearby live offer');
    await run.marketTrade;
    assert.equal(stall.items[0].count, 1);
    assert.equal((await Database.fetchItems(2)).find(row => row.selfId === 1865).amount, 2);
    seller.actor.setPrivateStore({ kind: 'player', storeType: 3, ownerId: 3, revision: 2,
        items: [{ selfId: 1865, price: 10000, count: 1 }] });
    seller.actor.setPrivateStoreType(3);
    const cargo = invoke('GameServer/PlayerAutopilot/Cargo');
    const varnish = buyer.actor.backpack.fetchItemFromSelfId(1865);
    cargo.record(run, [{ id: varnish.fetchId(), amount: 1 }]);
    run.nextMarketCheck = 0;
    assert(market.tick(run), 'surplus should be offered to the nearby buy shop');
    await run.marketTrade;
    assert.equal((await Database.fetchItems(2)).find(row => row.selfId === 1865).amount, 1);
    assert(!run.cargo.has(varnish.fetchId()), 'the sold drop must not count against a later purchase');
    await World.purchaseItem(buyer, 1, 1);
    const gear = invoke('GameServer/Bot/AI/BotEquipmentUpgrade');
    const sword = buyer.actor.backpack.fetchItemFromSelfId(1);
    assert(!gear.applyCandidate(buyer, sword.fetchId(), { force: true }).applied, 'forced upgrades also respect the gate');
    buyer.autopilotPermissions.changeEquipment = true;
    assert(gear.applyCandidate(buyer, sword.fetchId(), { force: true }).applied);
    const potions = 1060;
    const quote = invoke('GameServer/Bot/Economy/MarketOpportunity').npcOffers(potions, 'Giran')[0];
    assert(quote, 'Giran merchant sells healing potions');
    const merchant = World.spawnQuestNpc({ selfId: quote.sourceId, locX: quote.locX, locY: quote.locY, locZ: quote.locZ });
    buyer.actor.setLocXYZ(quote);
    run.wish = { activity: 'shopping', itemId: potions, amount: 1, unitPrice: quote.price, town: 'Giran' };
    run.nextMarketCheck = 0;
    const oldPotions = buyer.actor.backpack.fetchItemFromSelfId(potions)?.fetchAmount() || 0;
    assert(market.tick(run));
    await run.marketTrade;
    assert.equal(buyer.actor.backpack.fetchItemFromSelfId(potions).fetchAmount(), oldPotions + 1);
    // The native policy keeps usable supplies and sells spare keys. Only the
    // newly gathered part of a player's stack can enter the NPC transaction.
    await World.purchaseItem(buyer, 1661, 7);
    const keys = buyer.actor.backpack.fetchItemFromSelfId(1661);
    const potion = buyer.actor.backpack.fetchItemFromSelfId(potions);
    cargo.record(run, [{ id: keys.fetchId(), amount: 2 }, { id: potion.fetchId(), amount: 1 }]);
    const loads = cargo.townLoads(run);
    assert.equal(loads.merchant.find(line => line.selfId === 1661)?.amount, 2);
    assert(![...loads.merchant, ...loads.warehouse].some(line => line.selfId === potions));
    await Inventory.run(buyer.actor.backpack, () => cargo.unload(run, 'merchant', () => {}));
    assert.equal((await Database.fetchItems(2)).find(row => row.selfId === 1661).amount, 5);
    await World.purchaseItem(buyer, 1865, 4);
    const material = buyer.actor.backpack.fetchItemFromSelfId(1865);
    cargo.record(run, [{ id: material.fetchId(), amount: 4 }]);
    const policy = invoke('GameServer/Bot/Economy/MarketListingPolicy');
    const evaluate = policy.evaluate, maxLoad = buyer.actor.fetchMaxLoad;
    try {
        // Hold a repeatable bid for two of the four new units while the character's bag is full.
        policy.evaluate = () => ({ warehouse: [], npc: [], listings: [],
            answers: [{ item: { selfId: 1865, count: 2, kind: material.fetchKind() } }] });
        buyer.actor.fetchMaxLoad = () => 1;
        assert(!cargo.townLoads(run).warehouse.length, 'an allowed buyer keeps its lot in hand');
        buyer.autopilotPermissions.marketTrade = false;
        buyer.actor.fetchMaxLoad = () => 100000000;
        assert(!cargo.townLoads(run).warehouse.length, 'goods can wait for the market during an ordinary hunt');
        run.trip = { required: true };
        assert.equal(cargo.townLoads(run).warehouse.find(line => line.selfId === 1865)?.amount, 2,
            'freeing a slot with the last escape scroll must preserve a required warehouse stop');
        await Inventory.run(buyer.actor.backpack, () => cargo.unload(run, 'warehouse', () => {}));
        assert.equal(material.fetchAmount(), 3);
        assert.equal(run.cargo.get(material.fetchId()).amount, 2);
        assert((await Database.fetchPlayerWarehouseItems(2, 'Other')).some(row => row.selfId === 1865 && row.amount >= 2));
    } finally {
        delete run.trip;
        policy.evaluate = evaluate;
        buyer.actor.fetchMaxLoad = maxLoad;
        buyer.autopilotPermissions.marketTrade = true;
    }
    World.despawnQuestNpc(merchant);
    assert.deepEqual(await Database.execute(['SELECT characterId FROM bot_life_state WHERE characterId IN (2,3)', []]), []);
    await Pilot.stop('Pilot', 3);
    await Pilot.stop('Other', 2);
    assert.equal(Number((await Database.fetchItems(2)).find(row => row.selfId === 1).equipped), 1);
}

async function checkSummonCooldownHandoff() {
    const account = 'BoxerPilot', id = 27, boxer = 1226;
    await Database.createAccount(account, 'fixture');
    await Database.execute([`INSERT INTO characters(id, username, name, classId, race, level, maxHp, hp, maxMp, mp,
        sex, face, hair, hairColor, locX, locY, locZ) VALUES(?, ?, ?, 26, 1, 30, 1000, 1000, 1000, 1000,
        0, 0, 0, 0, 44883, 46952, -2981)`, [id, account, account]]);
    await Database.setSkill({ selfId: boxer, name: 'Summon Unicorn Boxer', level: 3 }, id);
    await Database.setItem(id, { selfId: 1458, name: 'Crystal: D-Grade', amount: 12 });
    const manual = { id: 1078, level: 1, duration: 600000, until: Date.now() + 600000 };
    await Database.execute(['UPDATE characters SET skillCooldowns = ? WHERE id = ?', [JSON.stringify([manual]), id]]);
    const tactics = invoke('GameServer/Bot/AI/SummonerTactics');
    for (const exit of ['stop', 'login']) {
        await Pilot.start(account, id, { kind: 'progression' });
        const session = World.user.sessions.find(s => s.actor?.fetchId() === id);
        const actor = session.actor, skill = actor.skillset.fetchSkill(boxer);
        assert(actor.canUseSkill(skill));
        assert(tactics.raisePet(session, actor, invoke(path.actor)));
        assert(!actor.canUseSkill(skill), 'the pilot still pays normal reuse during the hunt');
        assert.equal(actor.skillReuseUntil.get(manual.id), manual.until);
        if (exit === 'stop') await Pilot.stop(account, id);
        else await Pilot.onAuthenticated(account);
        const [saved] = await Database.fetchCharacters(account);
        assert.deepEqual(JSON.parse(saved.skillCooldowns), [manual], 'only the original player cooldown may survive');
    }
    const client = new Session({ write() {}, destroyed: false });
    await Pilot.enterGame({ username: account }, name => client.setAccountId(name));
    try {
        await invoke('GameServer/Network/Request/CharSelected')(client, Buffer.alloc(5));
        await invoke('GameServer/Network/Request/EnterWorld')(client, Buffer.from([3]));
        const packet = Buffer.alloc(10);
        packet[0] = 0x2f;
        packet.writeInt32LE(boxer, 1);
        invoke('GameServer/Network/Request/SkillUse')(client, packet);
        await until(() => client.actor.summon?.fetchSelfId() === 12065, 'player could not summon Boxer after handoff');
        assert(!client.actor.canUseSkill(client.actor.skillset.fetchSkill(boxer)), 'manual cast starts its normal reuse');
    } finally { client.error(); }
    await until(async () => {
        const [saved] = await Database.fetchCharacters(account);
        return JSON.parse(saved.skillCooldowns).some(row => row.id === boxer && row.until > Date.now());
    }, 'disconnect should persist the manual summon cooldown');
}

async function main() {
    fixture.assertConfigured(options.default);
    Data.init({ validate: false });
    const nativeSpawns = Data.npcSpawns, nativeRewards = Data.npcRewards;
    Database.init();
    World.user = { sessions: [], revision: 0 };
    World.npc = { spawns: [], grid: {}, nextId: 1000000 };
    World.items = { spawns: [], nextId: 5000000 };
    await checkUnloadReturn();
    await Database.createAccount('Pilot', 'fixture');
    await Database.createAccount('Other', 'fixture');
    await Database.createAccount('BOT_hidden', 'fixture');
    for (const [id, account] of [[1, 'Pilot'], [2, 'Other'], [3, 'Pilot'], [4, 'BOT_hidden'], [5, 'Other']]) {
        await Database.execute([`INSERT INTO characters(id, username, name, classId, race, maxHp, hp, maxMp, mp,
            sex, face, hair, hairColor, locX, locY, locZ) VALUES(?,?,?,0,0,100,100,50,50,0,0,0,0,10000,10000,-2000)`,
            [id, account, 'Farmer' + id]]);
    }
    await Database.execute(["INSERT INTO bot_life_state(characterId, accountName) VALUES (5, 'Other')", []]);
    await Database.setItemInstances(1, { selfId: 1864, name: 'Stem', amount: 11, equipped: false, slot: 0 });
    const source = 1;
    Data.npcRewards = [{ selfId: source, template: { name: 'Gremlin' },
        rewards: [{ overall: 100, items: [{ selfId: 1864, name: 'Stem', min: 3, max: 3, chance: 100 }] }] }];
    const server = http.createServer(Observer.route);
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    const origin = 'http://127.0.0.1:' + server.address().port;
    async function api(op, body) {
        const response = await fetch(origin + '/observer/api/autopilot/' + op, {
            method: body === undefined ? 'GET' : 'POST', headers: { 'Content-Type': 'application/json' },
            body: body === undefined ? undefined : JSON.stringify(body)
        });
        assert.equal(response.headers.has('set-cookie'), false);
        return { status: response.status, data: await response.json() };
    }
    const level = { kind: 'level', amount: 2, warehouse: false };
    const item = { kind: 'item', itemId: 1864, amount: 1, warehouse: true };
    const begin = (goal, characterId = 1) => api('start', { characterId, goal });
    async function character() { return (await api('status')).data.characters[0]; }
    try {
        await checkLootForm(origin);
        const roster = await api('status');
        assert.equal(roster.status, 200);
        assert.deepEqual(roster.data.characters.map(row => row.id), [1, 2, 3]);
        // A player on autopilot has a character on the map, but no observing client.
        assert.equal((await begin(level, 2)).status, 200);
        const pilot = World.user.sessions[0], at = pilot.actor;
        assert.equal(World.actorPresenceCount(), 0);
        assert.equal(invoke('GameServer/Bot/AI/HotActorLodPolicy').isRealPlayerSession(pilot), false);
        const worldRead = async route => {
            const response = await fetch(origin + '/observer/api/' + route);
            assert.equal(response.status, 200, route);
            return response.json();
        };
        const bootstrap = await worldRead('world/bootstrap');
        const { players, bots } = require('../src/WorldObserver/public/worldState').decodeBootstrap(bootstrap);
        assert.deepEqual(players.map(row => [row.id, row.intent, row.online]), [[2, 'autopilot', true]]);
        assert.equal(players[0].loc.locX, at.fetchLocX());
        assert(!bots.some(row => row.id === 2));
        const search = await worldRead('characters/search?q=Farmer2');
        assert.equal(search.characters.find(row => row.id === 2).online, true);
        assert.equal((await worldRead('actor/player/2')).intent, 'autopilot');
        at.setLocX(at.fetchLocX() + 128);
        const changes = await worldRead('world/changes?since=' + bootstrap.revision);
        assert(changes.upserts.some(row => row.id === 2 && row.kind === 'player' && row.loc.locX === at.fetchLocX()));
        await api('stop', { characterId: 2 });
        const stopped = await worldRead('world/changes?since=' + changes.revision);
        assert(stopped.removals.some(row => row.id === 2 && row.kind === 'player'));
        const free = { kind: 'progression' };
        assert.equal((await begin({ ...free, permissions: { marketTrade: 'false' } }, 2)).status, 400);
        const automatic = await begin(free, 2);
        assert.equal(automatic.status, 200);
        assert.equal(automatic.data.characters.find(row => row.id === 2).goal.lootPolicy, 'bot');
        const solo = World.user.sessions[0];
        assert.deepEqual(solo.autopilotPermissions, { joinClan: false, joinParty: false, recruitClan: false, changeEquipment: true, marketTrade: true });
        await until(() => solo.botStatus, 'an unseen solo player should take ordinary BotAI turns');
        assert.equal(solo.hotActorLod.tier, 'full');
        assert.equal(solo.stateFault, undefined, solo.stateFault?.message);
        assert((await api('status')).data.characters.find(row => row.id === 2).active);
        solo.actor.state.setDead(true);
        solo.actor.setHp(0);
        await until(() => solo.deathTimerStart, 'the native death handler should start');
        solo.deathTimerStart = Date.now() - 13000;
        await until(() => !solo.actor.isDead() && !solo.pendingActorTeleport, 'the solo bot should restart in town');
        assert((await api('status')).data.characters.find(row => row.id === 2).active);
        await api('stop', { characterId: 2 });
        assert.deepEqual((await api('status')).data.characters.find(row => row.id === 2).goal.permissions, solo.autopilotPermissions);
        for (const id of [4, 5, 999]) {
            assert.equal((await begin(level, id)).status, 404);
            assert.equal((await api('stop', { characterId: id })).status, 404);
        }
        assert.equal((await begin({ ...level, amount: 1 })).status, 400);
        assert.equal((await begin({ ...item, itemId: -1 })).status, 400);
        const privateMob = World.spawnQuestNpc({ selfId: source, locX: 10001, locY: 10000, locZ: -2000, ownerId: 2, questId: 340 });
        privateMob.setHp(1);
        const gremlin = World.spawnQuestNpc({ selfId: source, locX: 10008, locY: 10000, locZ: -2000 });
        gremlin.setHp(1);
        const started = await begin(item);
        assert.equal(started.status, 200, JSON.stringify(started.data));
        assert.equal((await begin(level, 3)).status, 409);
        await until(async () => !(await character()).active, 'the real hunt did not stop after collecting the drop');
        const done = await character();
        assert.equal(done.activity, 'Goal reached');
        assert(done.collected >= 3);
        assert(!privateMob.isDead(), 'solo farming must leave another character’s quest spawn alone');
        assert(gremlin.isDead());
        const stored = await Database.fetchPlayerWarehouseItems(3, 'Pilot');
        assert.equal(stored.find(row => row.selfId === 1864).amount, done.collected);
        assert.equal((await Database.fetchItems(1)).find(row => row.selfId === 1864).amount, 11);

        // A new stack which cannot fit in the shared warehouse stays with its owner.
        options.default.GameServer.playerWarehouseSlots = 1;
        assert.equal((await begin({ ...level, amount: 5, warehouse: true })).status, 200);
        const full = World.user.sessions[0];
        World.spawnItem(full, 1865, 2, { locX: 10000, locY: 10000, locZ: -2000, partyLootLeaderId: 1 });
        assert(World.pickupItem(full, full.actor, World.items.spawns.at(-1)));
        await until(async () => !(await character()).active, 'full warehouse did not stop the hunt');
        assert.match((await character()).activity, /Warehouse full/);
        assert.equal((await Database.fetchItems(1)).find(row => row.selfId === 1865).amount, 2);
        assert.equal((await Database.fetchPlayerWarehouseItems(1, 'Pilot')).length, 1);
        const varnish = { kind: 'item', lootPolicy: 'keep', itemId: 1865, amount: 100 };
        const fixtureRewards = Data.npcRewards;
        Data.npcRewards = nativeRewards;
        assert.equal((await begin({ ...varnish, lootPolicy: 'bot' })).status, 400);
        assert.equal((await begin(varnish)).status, 200);
        const gatherer = World.user.sessions[0];
        for (const count of [99, 1]) {
            World.spawnItem(gatherer, 1865, count, { ...invoke('GameServer/PlayerAutopilot/Hunt').loc(gatherer.actor), partyLootLeaderId: 1 });
            assert(World.pickupItem(gatherer, gatherer.actor, World.items.spawns.at(-1)));
            await Inventory.flushCharacter(1);
            if (count === 99) {
                await delay(1100);
                const progress = await character();
                assert(progress.active && progress.collected === 99, 'an existing stack must not count toward the order');
            }
        }
        await until(async () => !(await character()).active, '100 Varnish should finish the order');
        assert.equal((await character()).activity, 'Goal reached');
        assert.equal((await character()).collected, 100);
        assert.equal((await Database.fetchItems(1)).find(row => row.selfId === 1865).amount, 102);
        Data.npcRewards = fixtureRewards;

        assert.equal((await begin({ ...level, amount: 5 })).status, 200);
        const concurrent = await begin(level, 2);
        assert.equal(concurrent.status, 200);
        assert.deepEqual(concurrent.data.characters.filter(row => row.active).map(row => row.id), [1, 2]);
        assert.equal(concurrent.data.characters.find(row => row.id === 3).otherActive, true);
        assert.equal((await api('stop', { characterId: 2 })).status, 200);
        assert.equal((await character()).active, true);
        assert.equal((await api('stop', { characterId: 1 })).status, 200);
        assert.equal((await character()).activity, 'Stopped');

        // Use the real experience writer, then allow the hunt loop to observe its level goal.
        const nextLevel = (await character()).level + 1;
        assert.equal((await begin({ ...level, amount: nextLevel })).status, 200);
        let bot = World.user.sessions[0];
        invoke(path.actor).experienceReward(bot, bot.actor, Data.experience[nextLevel - 1], 1);
        await until(async () => !(await character()).active, 'level goal did not stop');
        assert.equal((await character()).activity, 'Goal reached');

        assert.equal((await begin({ ...level, amount: nextLevel + 2 })).status, 200);
        bot = World.user.sessions[0];
        assert.equal(await signInToGame('wrong'), 1);
        assert.equal((await character()).active, true);
        // A pickup is already claimed when login begins. It must finish in the
        // original bag before the character list / player actor are constructed.
        World.spawnItem(bot, 1864, 2, { locX: 10000, locY: 10000, locZ: -2000, partyLootLeaderId: 1 });
        assert(World.pickupItem(bot, bot.actor, World.items.spawns.at(-1)));
        assert.equal(await signInToGame('fixture'), 3);
        assert.deepEqual((await api('status')).data.characters.map(row => row.accountOnline), [true, false, true]);
        assert.equal((await begin(level, 3)).status, 409);
        assert.throws(() => Pilot.enterGame({ username: 'Pilot', key1: 7, key2: 8 }, assert.fail), { statusCode: 403 });
        const client = new Session({ write() {}, destroyed: false });
        const gameKeys = Buffer.alloc(8);
        gameKeys.writeInt32LE(2, 0);
        gameKeys.writeInt32LE(1, 4);
        GameLogin(client, Buffer.concat([Buffer.from([8]), Buffer.from('pIlOt\0', 'ucs2'), gameKeys]));
        await until(() => client.characterHall, 'game login did not return control');
        assert.equal(client.accountId, 'Pilot');
        const select = Buffer.alloc(5);
        await invoke('GameServer/Network/Request/CharSelected')(client, select);
        assert.equal(client.actor.fetchId(), 1);
        assert.equal(client.actor.backpack.fetchItems().find(i => i.fetchSelfId() === 1864).fetchAmount(), 13);
        assert.equal(client.actor.fetchLevel(), nextLevel);
        assert.deepEqual(World.user.sessions, [client]);
        assert.equal((await character()).activity, 'Player signed in');
        // Reverse handoff: an award claimed by a player can still be waiting
        // behind another inventory operation when the player disconnects.
        const gate = Promise.withResolvers();
        Inventory.run(client.actor.backpack, () => gate.promise);
        const award = World.purchaseItem(client, 1864, 4);
        client.error();
        const starting = Pilot.start('Pilot', 1, { ...level, amount: nextLevel + 2 });
        try {
            const published = await Promise.race([starting.then(() => true), delay(150, false)]);
            assert.equal(published, false, 'autopilot must wait for the previous backpack');
        } finally { gate.resolve(); }
        await Promise.all([award, starting]);
        assert.equal(World.user.sessions[0].actor.backpack.fetchItems().find(i => i.fetchSelfId() === 1864).fetchAmount(), 17);
        await Pilot.stop('Pilot', 1);

        await Pilot.start('Pilot', 1, item);
        const overloaded = World.user.sessions[0];
        overloaded.actor.fetchMaxLoad = () => 0;
        World.spawnItem(overloaded, 1864, 2, { locX: 10000, locY: 10000, locZ: -2000, partyLootLeaderId: 1 });
        const refused = World.items.spawns.at(-1);
        assert.equal(World.pickupItem(overloaded, overloaded.actor, refused), false);
        await until(async () => !(await character()).active, 'uncollectable goal should stop the hunt');
        assert.match((await character()).activity, /Weight limit/);
        assert.equal((await character()).collected, 0);
        assert(World.items.spawns.includes(refused));

        await checkTownUnloading({ begin, api, initialStemCount: done.collected });
        Data.npcSpawns = nativeSpawns;
        Data.npcRewards = nativeRewards;
        await checkFreePlay();
        // These recovery fixtures model towns with no usable mapped detour.
        // The Gludin navigation fixture walks the actual mapped alternatives.
        const ways = invoke('GameServer/Bot/Travel/TownWays'), serviceRoute = ways.serviceRoute;
        ways.serviceRoute = () => null;
        try {
            await checkFullInventory();
            await checkUnloadEscape();
        } finally { ways.serviceRoute = serviceRoute; }
        await checkDwarfSpoil({ begin, api });
        await checkAutopilotParty({ begin, api });
        await checkClanRecruitment({ begin, api });
        ways.serviceRoute = () => null;
        try { await checkOverweightUnloading({ begin, api }); } finally { ways.serviceRoute = serviceRoute; }
        await checkDeathRecovery({ begin, api });
        await checkSummonCooldownHandoff();
        // An authenticated login also wins a race with the very first character read.
        const opening = Pilot.start('Pilot', 1, { ...level, amount: nextLevel + 2 });
        await Promise.all([opening, Pilot.onAuthenticated('PiLoT')]);
        assert.equal(World.user.sessions.length, 0);
        assert.equal((await character()).active, false);
        const shutdown = Pilot.shutdown();
        await assert.rejects(Pilot.start('Other', 2, level), { statusCode: 503 });
        await shutdown;
        console.log('Player autopilot goals, free progression, buffs, recovery, market trades, equipment, warehouse and account handoff passed');
    } finally {
        await Pilot.shutdown();
        server.closeAllConnections();
        await new Promise(resolve => server.close(resolve));
        await Database.close();
    }
}

main().then(() => {
    fs.rmSync(fixture.directory, { recursive: true, force: true });
    process.exit(0);
}, err => { console.error(err); process.exit(1); });
