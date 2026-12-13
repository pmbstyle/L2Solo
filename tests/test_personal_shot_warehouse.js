'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');

process.env.L2NODE_PROGRESSION_RATE = 'x50';
require('./helpers/databaseIsolation');
const fixture = require('./helpers/isolatedSocialDatabase')('personal-shot-warehouse');
require('../src/Global');
fixture.assertConfigured(options.default);

const Database = invoke('Database');
const Life = invoke('GameServer/Bot/Population/BotLifeState');
const Market = invoke('GameServer/Bot/Economy/ColdMarketService');
const Listing = invoke('GameServer/Bot/Economy/ColdMarketListingService');
const Disposition = invoke('GameServer/Bot/Economy/ItemDisposition');
const Economy = invoke('GameServer/Bot/Economy/EconomyContext');
const Packet = invoke('GameServer/Bot/Economy/StatsPacket');
const Npc = invoke('GameServer/Bot/Economy/NpcRestockPlan');
const Errands = invoke('GameServer/Bot/Population/CombinedErrandPolicy');
const Load = invoke('GameServer/Bot/Economy/TownShotLoad');
const World = invoke('GameServer/World/World');
World.user = World.user || { sessions: [], revision: 0 };

const SHOT = 1835, ADENA = 3000000, TOWN = 'Dion';
const location = invoke('GameServer/Bot/Economy/MarketTownPolicy').marketTown(TOWN).center;
const units = (rows, selfId) => rows.filter(row => Number(row.selfId) === selfId).reduce((total, row) => total + Number(row.amount), 0);
let serial = 0;

async function seed(shots = 0) {
    const accountName = `bot_personal_shots_${++serial}`, name = `PersonalShots${serial}`;
    await Database.createAccount(accountName, 'fixture');
    const characterId = Number((await Database.createCharacter(accountName, { name, race: 0, classId: 0,
        maxHp: 3000, maxMp: 1200, sex: 0, face: 0, hair: 0, hairColor: 0, ...location })).insertId);
    await Database.setItem(characterId, { selfId: 57, name: 'Adena', amount: ADENA });
    await Database.setItem(characterId, { selfId: 1, amount: 1, equipped: true, slot: 7 });
    if (shots) await Database.setItem(characterId, { selfId: SHOT, amount: shots });
    return Life.upsertState({ characterId, accountName, name, level: 25, phase: 'cold', activity: 'shopping', currentRegion: TOWN,
        spotId: null, adena: ADENA, loc: location, timing: {}, vitals: { hp: 3000, maxHp: 3000, mp: 1200, maxMp: 1200 },
        inventory: Life.inventorySummaryFromItems(await Database.fetchItems(characterId)),
        stats: { classId: 0, generatedCold: true, earning: { shotsPerHour: 1000, potionsPerHour: 0 },
            money: Packet.money({ hourAdena: 100000, moneyPrice: 0.00001, refillReserve: 0, firstUnfundedPrice: 0 }),
            kitRates: Packet.kitRates({ shotId: SHOT, potionId: 1060, shotsPay: true, shotsCanRestock: true, bagHours: 1, scrollHours: 0 }) }
    }, 'personal_shot_fixture');
}

async function stock(state, amount, selfId = SHOT) {
    await Database.setWarehouseItem(state.characterId, { selfId, amount });
}

async function facts(state) {
    const id = state.characterId;
    const [[row], bag, warehouse] = await Promise.all([
        Database.execute(['SELECT inventorySummary, statsJson FROM bot_life_state WHERE characterId=?', [id]]),
        Database.fetchItems(id), Database.fetchWarehouseItems(id)
    ]);
    return { bag, wallet: units(bag, 57), shots: units(bag, SHOT), stored: units(warehouse, SHOT),
        otherGrade: units(warehouse, 1463), projected: Number(JSON.parse(row.inventorySummary)[SHOT]?.amount || 0),
        errands: Errands.pending({ stats: JSON.parse(row.statsJson) }) };
}

async function unloadAndRefill() {
    const state = await seed(50000);
    const desired = Economy.keptTargets(state).shots.target;
    assert(Load.carryRoom(state) < 0 && desired > 0 && desired < 50000);
    const retry = await Life.upsertState({ ...state, stats: { ...state.stats, marketSellSeen: Disposition.saleSeen(state) } }, 'personal_shots_sale_retry');
    const unloaded = await Listing.open(retry, { forcedCleanup: { cleanupReason: 'overweight' } });
    const after = await facts(state);
    assert.equal(after.shots, desired, 'keep a combat kit when unloading');
    assert.equal(after.stored, 50000 - desired, 'the warehouse retains the entire surplus');
    assert(Load.carryRoom(unloaded.state) >= 0);

    await Database.updateItemAmount(state.characterId, after.bag.find(item => Number(item.selfId) === SHOT).id, 1);
    await stock(state, 80, 1463);
    const nextVisit = await Life.syncExternalInventory(state.characterId, 'personal_shots_spent');
    const refilled = await Market.finishTownErrands(nextVisit);
    const refill = await facts(state);
    assert.deepEqual([refill.shots, refill.stored, refill.wallet, refill.otherGrade],
        [desired, 50000 - desired - (desired - 1), after.wallet, 80]);
    assert(Load.carryRoom(refilled) >= 0);
}

async function npcBasket() {
    const itemId = 1785; // Soul Ore and Soulshots share a seller in Dion.
    const offer = Npc.quoteFor(itemId, TOWN);
    const shotOffer = Npc.quoteFor(SHOT, TOWN, null, offer);
    assert(offer && shotOffer);
    for (const parked of [10000, 200]) {
        const state = await seed();
        const desired = Economy.keptTargets(state).shots.target;
        assert(desired > 200 && desired < 10000);
        await stock(state, parked);
        const result = await Market.buyHere(state, { selfId: itemId, amount: 1, town: TOWN, npcPrice: offer.price,
            lines: [], money: ADENA, r: 1, purpose: 'craft_input' }, { basket: true });
        assert.equal(result.units, 1);
        const after = await facts(state);
        assert.equal(units(after.bag, itemId), 1);
        assert.equal(after.shots, desired);
        assert.equal(after.stored, Math.max(0, parked - desired));
        assert.equal(after.wallet, ADENA - offer.price - Math.max(0, desired - parked) * shotOffer.price);
    }
    const state = await seed();
    await stock(state, 1500);
    const completed = await Life.upsertState({ ...state, stats: { ...state.stats,
        townVisit: { town: TOWN, startedAt: Date.now() - 5000, completed: true } } }, 'personal_shot_completed_visit');
    await Market.finishTownErrands(completed);
    const after = await facts(state);
    assert.deepEqual([after.shots, after.stored, after.wallet], [1100, 400, ADENA]);
}

async function interruptedErrand() {
    const state = await seed(1000);
    await stock(state, 40);
    await stock(state, 60);
    await stock(state, 500);
    const errand = { purpose: 'shots', selfId: SHOT, amount: 100, town: TOWN, at: Date.now(), money: 5000 };
    const other = { purpose: 'craft_input', selfId: 1785, amount: 1, town: TOWN, at: errand.at };
    const ordered = await Life.upsertState(Errands.withPending(state, [errand, other]), 'personal_shot_order');
    await Database.execute([`CREATE TRIGGER fail_shot_errand BEFORE UPDATE OF statsJson ON bot_life_state
        WHEN NEW.characterId=${state.characterId} AND json_extract(OLD.statsJson, '$.marketErrand.amount') = 60
            AND NEW.inventorySummary != OLD.inventorySummary
        BEGIN SELECT RAISE(ABORT,'fail_shot_errand'); END`]);
    await assert.rejects(Market.tryPurchase(ordered, null), /fail_shot_errand/);
    const interrupted = await facts(state);
    assert.deepEqual([interrupted.shots, interrupted.projected, interrupted.stored, interrupted.wallet], [1040, 1040, 560, ADENA]);
    assert.deepEqual(interrupted.errands, [{ ...errand, amount: 60 }, other]);
    const retry = Life.cachedState(state.characterId);
    assert.deepEqual(Errands.pending(retry), interrupted.errands);
    await Database.execute(['DROP TRIGGER fail_shot_errand']);

    const supplied = await Market.tryPurchase(retry, null);
    assert.equal(supplied.units, 60, 'retry issues only the uncommitted balance');
    const after = await facts(state);
    assert.deepEqual([after.shots, after.projected, after.stored, after.wallet], [1100, 1100, 500, ADENA]);
    assert.deepEqual(after.errands, [other]);
    assert.deepEqual(Errands.pending(supplied.state), [other]);
    await Market.tryPurchase(retry, null); // A caller still holding the old command cannot execute it again.
    assert.deepEqual(await facts(state), after);
}

async function crafterPersonalShotExcess() {
    const DataCache = invoke('GameServer/DataCache');
    const Backpack = invoke('GameServer/Actor/Backpack');
    const Item = invoke('GameServer/Item/Item');
    const Warehouse = invoke('GameServer/Bot/Economy/BotWarehouseService');

    const cWeaponTpl = DataCache.items.find((i) => i.selfId === 89); // Big Hammer (C-grade blunt)
    const cShotTpl = DataCache.items.find((i) => i.selfId === 1464); // Soulshot: C-grade
    const dShotTpl = DataCache.items.find((i) => i.selfId === 1463); // Soulshot: D-grade
    assert.ok(cWeaponTpl && cShotTpl && dShotTpl, 'C-weapon and C/D soulshot templates exist');

    const makeActorAndState = ({ classId, cShotCount, dShotCount }) => {
        const weapon = new Item(9900631, { ...utils.crushOb(cWeaponTpl), equipped: true, amount: 1 });
        const cShots = new Item(9900632, { ...utils.crushOb(cShotTpl), equipped: false, amount: cShotCount });
        const dShots = new Item(9900633, { ...utils.crushOb(dShotTpl), equipped: false, amount: dShotCount });
        const items = [weapon, cShots, ...(dShotCount > 0 ? [dShots] : [])];
        const backpack = new Backpack({ items: [], paperdoll: { 7: weapon.fetchId() } });
        backpack.items = items;
        const actor = {
            fetchId: () => 2000063 + classId,
            fetchClassId: () => classId,
            fetchLevel: () => 52,
            fetchRace: () => ([53, 54, 55, 56, 57, 117, 118].includes(classId) ? 4 : 0),
            fetchMaxLoad: () => 80000,
            backpack
        };
        const state = {
            characterId: actor.fetchId(),
            level: 52,
            phase: 'hot',
            activity: 'shopping',
            stats: { classId, role: [56, 57, 118].includes(classId) ? 'crafter' : 'dps' },
            inventory: {}
        };
        return { actor, state };
    };

    // Positive control 1: non-crafter fighter with 25,000 C-grade personal soulshots has deposit candidates.
    const fighter = makeActorAndState({ classId: 2, cShotCount: 25000, dShotCount: 0 });
    assert.strictEqual(
        Warehouse.hasActorDepositCandidates(fighter.actor, fighter.state),
        true,
        'positive control: non-crafter unloads excess personal C soulshots (1464)'
    );

    // Positive control 2: Warsmith carrying working personal C shots + excess non-personal D shots unloads D shots.
    const warsmithWithD = makeActorAndState({ classId: 57, cShotCount: 500, dShotCount: 15000 });
    assert.strictEqual(
        Warehouse.hasActorDepositCandidates(warsmithWithD.actor, warsmithWithD.state),
        true,
        'positive control: Warsmith unloads non-personal D soulshots (1463)'
    );

    // Positive control 3: Warsmith within weight room keeps its working personal C shots untouched.
    const warsmithLight = makeActorAndState({ classId: 57, cShotCount: 500, dShotCount: 0 });
    assert.strictEqual(
        Warehouse.hasActorDepositCandidates(warsmithLight.actor, warsmithLight.state),
        false,
        'positive control: Warsmith within carry room retains its working personal C soulshots'
    );

    // Crafter (Warsmith, classId 57) carrying 25,000 excess personal-grade C soulshots (1464) must unload excess.
    const warsmithPersonalOnly = makeActorAndState({ classId: 57, cShotCount: 25000, dShotCount: 0 });
    assert.strictEqual(
        Warehouse.hasActorDepositCandidates(warsmithPersonalOnly.actor, warsmithPersonalOnly.state),
        true,
        'Warsmith carrying 25,000 excess personal-grade C soulshots (1464) must have warehouse deposit candidates'
    );

    // Dwarven spoiler (Bounty Hunter, classId 55) also learns Create Item Lv 1 (so isServiceCrafter is true
    // while CrafterStock.isCrafter is false) and MUST still unload excess personal-grade C soulshots (1464).
    const bountyHunter = makeActorAndState({ classId: 55, cShotCount: 25000, dShotCount: 0 });
    assert.strictEqual(
        Warehouse.hasActorDepositCandidates(bountyHunter.actor, bountyHunter.state),
        true,
        'Bounty Hunter (classId 55) carrying 25,000 excess personal-grade C soulshots (1464) must have deposit candidates'
    );

    // Combined craft-stock (D shots 1463) + excess personal shots (C shots 1464) on a Warsmith must unload
    // craft stock first and then only the remaining personal excess without double-counting either stack.
    const combinedActor = makeActorAndState({ classId: 57, cShotCount: 20000, dShotCount: 10000 });
    const combinedRows = Warehouse.storableActorItems(combinedActor.actor, combinedActor.state);
    const dDeposit = combinedRows.filter((row) => row.item.selfId === 1463).reduce((sum, row) => sum + row.storable, 0);
    const cDeposit = combinedRows.filter((row) => row.item.selfId === 1464).reduce((sum, row) => sum + row.storable, 0);
    assert(dDeposit > 0 && dDeposit <= 10000, `combined Warsmith unloads craft-stock D shots without exceeding bag count (${dDeposit})`);
    assert(cDeposit > 0 && cDeposit < 20000, `combined Warsmith unloads only needed personal C excess while retaining working shots (${cDeposit})`);
    const remainingLoad = combinedActor.actor.backpack.fetchTotalLoad() - dDeposit * 3 - cDeposit * 3;
    assert(remainingLoad <= 40000, `combined Warsmith remaining load (${remainingLoad}) fits below 50% weight limit`);

    // Cold warehouse pass: Warsmith carrying 25,000 personal C soulshots (1464) deposits excess while keeping working stock.
    const accountName = `bot_personal_shots_${++serial}`, name = `CrafterShots${serial}`;
    await Database.createAccount(accountName, 'fixture');
    const characterId = Number((await Database.createCharacter(accountName, {
        name, race: 4, classId: 57, maxHp: 3000, maxMp: 1200,
        sex: 0, face: 0, hair: 0, hairColor: 0, ...location
    })).insertId);
    await Database.setItem(characterId, { selfId: 57, name: 'Adena', amount: ADENA });
    await Database.setItem(characterId, { selfId: 89, amount: 1, equipped: true, slot: 7 });
    await Database.setItem(characterId, { selfId: 1464, amount: 25000 });
    const crafterState = await Life.upsertState({
        characterId, accountName, name, level: 52, phase: 'cold', activity: 'shopping', currentRegion: TOWN,
        spotId: null, adena: ADENA, loc: location, timing: {}, vitals: { hp: 3000, maxHp: 3000, mp: 1200, maxMp: 1200 },
        inventory: Life.inventorySummaryFromItems(await Database.fetchItems(characterId)),
        stats: {
            classId: 57, role: 'crafter', generatedCold: true,
            earning: { shotsPerHour: 1000, potionsPerHour: 0 },
            money: Packet.money({ hourAdena: 100000, moneyPrice: 0.00001, refillReserve: 0, firstUnfundedPrice: 0 }),
            kitRates: Packet.kitRates({ shotId: 1464, potionId: 1060, shotsPay: true, shotsCanRestock: true, bagHours: 1, scrollHours: 0 })
        }
    }, 'crafter_personal_shot_fixture');
    assert(Load.carryRoom(crafterState) < 0, 'baseline: cold Warsmith with 25,000 C shots is overweight');
    const unloaded = await Warehouse.unloadShots(crafterState);
    const [afterBag, afterWh] = await Promise.all([
        Database.fetchItems(characterId),
        Database.fetchWarehouseItems(characterId)
    ]);
    const carriedC = units(afterBag, 1464);
    const storedC = units(afterWh, 1464);
    assert(storedC > 0, 'cold Warsmith must deposit excess own-grade C soulshots into warehouse');
    assert(carriedC > 0 && carriedC < 25000, 'cold Warsmith must retain working personal C soulshots in bag');
    assert.strictEqual(carriedC + storedC, 25000, 'total personal C soulshots must be conserved');
    assert(Load.carryRoom(unloaded.state) >= 0, 'cold Warsmith carry room must be restored after unloading excess shots');
}

async function run() {
    await Database.init();
    invoke('GameServer/DataCache').init();
    await Life.init();
    await invoke('GameServer/AfkTrade/AfkTradeService').init();
    await unloadAndRefill();
    await npcBasket();
    await interruptedErrand();
    await crafterPersonalShotExcess();
    console.log('Personal shot warehouse: overload, NPC purchase and interrupted refill passed');
}

run().catch(error => { console.error(error); process.exitCode = 1; }).finally(async () => {
    await Database.close().catch(() => null);
    fs.rmSync(fixture.directory, { recursive: true, force: true });
    process.exit(process.exitCode || 0);
});
