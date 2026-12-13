const assert = require('node:assert/strict');
require('../src/Global');
const Backpack = invoke('GameServer/Model/Backpack');
const Item = invoke('GameServer/Item/Item');
const Actor = invoke('GameServer/Actor/Actor');
const LiveBackpack = invoke('GameServer/Actor/Backpack');
const Database = invoke('Database');
const DataCache = invoke('GameServer/DataCache');
const Generics = invoke(path.actor);
const SurvivalFloor = invoke('GameServer/Bot/Population/SurvivalFloor');
const templates = require('../data/Items/Others/others.json');
const backpack = new Backpack({});
const make = (id, amount) => {
    const template = templates.find(item => item.selfId === id);
    return new Item(id, { ...template.template, ...template.etc, selfId: id, amount });
};
for (const id of [17, 1341, 1342, 1343, 1344, 1345]) {
    const arrows = make(id, 1000);
    backpack.items = [arrows];
    assert.equal(backpack.fetchTotalLoad(), arrows.fetchMass() * 1000);
    arrows.setAmount(999);
    assert.equal(backpack.fetchTotalLoad(), arrows.fetchMass() * 999);
}
const arrows = make(17, 1000);
const sword = new Item(99, { mass: 1600, equipped: true });
backpack.items = [arrows, sword, make(57, 50000)];
assert.equal(backpack.fetchTotalLoad(), 7600, 'stack counts, equipped gear and weightless Adena');
arrows.setAmount(999);
assert.equal(backpack.fetchTotalLoad(), 7594);
backpack.items = [sword];
assert.equal(backpack.fetchTotalLoad(), 1600, 'removing a stack removes its full weight');

const packets = [];
const actor = {
    backpack, session: { dataSendToMe: packet => packets.push(packet) },
    fetchId: () => 1, fetchHp: () => 100, fetchMaxHp: () => 100,
    fetchMp: () => 10, fetchMaxMp: () => 20, fetchMaxLoad: () => 10000
};
const originalRefresh = Generics.calculateStats.refresh;
try {
    Generics.calculateStats.refresh = () => {};
    Actor.prototype.statusUpdateVitals.call(actor, actor);
    const packet = packets[0], fields = new Map();
    assert.equal(packet[0], 0x0e);
    for (let i = 0; i < packet.readInt32LE(5); i++)
        fields.set(packet.readInt32LE(9 + i * 8), packet.readInt32LE(13 + i * 8));
    assert.equal(fields.get(0x0e), 1600, 'self status update includes current load');
    assert.equal(fields.get(0x0f), 10000);
} finally { Generics.calculateStats.refresh = originalRefresh; }

// Backpack.deleteItem must refresh actor load and emit StatusUpdate (0x0e) for partial stacks and unequipped items.
{
    DataCache.init();
    const originalEquipWrite = Database.updateItemEquipState;
    Database.updateItemEquipState = () => Promise.resolve();
    try {
    const readStatusFields = (packet) => {
        const fields = new Map();
        const count = packet.readInt32LE(5);
        for (let i = 0; i < count; i += 1) {
            fields.set(packet.readInt32LE(9 + i * 8), packet.readInt32LE(13 + i * 8));
        }
        return fields;
    };

    const deletePackets = [];
    const session = {
        actor: null,
        persistenceMode: 'ephemeral',
        dataSendToMe: (pkt) => deletePackets.push(pkt),
        dataSendToOthers: () => {},
        dataSendToMeAndOthers: (pkt) => deletePackets.push(pkt)
    };
    const liveActor = new Actor(session, {
        id: 2000103,
        name: 'headless-char-3',
        title: '',
        race: 0,
        sex: 0,
        classId: 0,
        level: 20,
        exp: 0,
        sp: 0,
        hp: 500,
        maxHp: 500,
        mp: 200,
        maxMp: 200,
        cp: 100,
        maxCp: 100,
        str: 40,
        dex: 30,
        con: 43,
        int: 21,
        wit: 11,
        men: 25,
        locX: 0,
        locY: 0,
        locZ: 0,
        head: 0,
        pAtk: 50,
        pDef: 50,
        mAtk: 20,
        mDef: 50,
        pSpd: 300,
        mSpd: 333,
        runSpd: 115,
        walkSpd: 80,
        crit: 40,
        maxLoad: 50000,
        radius: 9,
        size: 23,
        items: [],
        paperdoll: {}
    });
    session.actor = liveActor;

    const wornArmor = new Item(5001, { selfId: 23, kind: 'Armor.Light', slot: 10, mass: 1200, pDef: 30, equipped: true, amount: 1 });
    const bagArmor = new Item(5002, { selfId: 23, kind: 'Armor.Light', slot: 10, mass: 5000, pDef: 30, equipped: false, amount: 1 });
    const testArrows = new Item(5003, { selfId: 17, kind: 'Other.Arrow', slot: 0, mass: 6, stackable: true, equipped: false, amount: 100 });

    liveActor.backpack.ownerId = liveActor.fetchId();
    liveActor.backpack.items = [wornArmor, bagArmor, testArrows];
    liveActor.backpack.paperdoll = { 10: wornArmor.fetchId() };
    Generics.calculateStats(session, liveActor);
    assert.strictEqual(liveActor.model.load, 6800, 'initial load includes worn + unequipped + stack');

    // Positive control: deleting an equipped item updates load and sends UserInfo (0x04).
    deletePackets.length = 0;
    assert.strictEqual(liveActor.backpack.deleteItem(session, wornArmor.fetchId(), 1), true);
    assert.strictEqual(liveActor.model.load, 5600, 'positive control: equipped delete updates load');
    assert.ok(deletePackets.some((pkt) => pkt[0] === 0x04 || pkt[0] === 0x0e), 'positive control: equipped delete notifies client');

    // Case 1: deleting a partial stack of arrows (50 of 100 -> -300 load) must update load and notify client.
    deletePackets.length = 0;
    assert.strictEqual(liveActor.backpack.deleteItem(session, testArrows.fetchId(), 50), true);
    assert.strictEqual(liveActor.backpack.fetchTotalLoad(), 5300, 'backpack total load dropped to 5300');
    assert.strictEqual(
        liveActor.model.load,
        5300,
        `partial-stack deleteItem must update actor.model.load to 5300, got ${liveActor.model.load}`
    );
    const partialLoadPacket = deletePackets.find((pkt) => pkt[0] === 0x0e || pkt[0] === 0x04);
    assert.ok(partialLoadPacket, 'partial-stack deleteItem must send StatusUpdate (0x0e) or UserInfo (0x04) with updated load');
    if (partialLoadPacket[0] === 0x0e) {
        assert.strictEqual(readStatusFields(partialLoadPacket).get(0x0e), 5300, 'StatusUpdate curLoad reflects partial delete');
    }

    // Case 2: deleting an unequipped item (bagArmor -> -5000 load) must update load and notify client.
    deletePackets.length = 0;
    assert.strictEqual(liveActor.backpack.deleteItem(session, bagArmor.fetchId(), 1), true);
    assert.strictEqual(liveActor.backpack.fetchTotalLoad(), 300, 'backpack total load dropped to 300');
    assert.strictEqual(
        liveActor.model.load,
        300,
        `unequipped deleteItem must update actor.model.load to 300, got ${liveActor.model.load}`
    );
    const fullLoadPacket = deletePackets.find((pkt) => pkt[0] === 0x0e || pkt[0] === 0x04);
    assert.ok(fullLoadPacket, 'unequipped deleteItem must send StatusUpdate (0x0e) or UserInfo (0x04) with updated load');
    if (fullLoadPacket[0] === 0x0e) {
        assert.strictEqual(readStatusFields(fullLoadPacket).get(0x0e), 300, 'StatusUpdate curLoad reflects unequipped delete');
    }

    // Case 3: dropping partial stack across the 50% weight-penalty threshold updates actor.model.load, StatusUpdate curLoad/maxLoad, and SurvivalFloor penalty tier.
    const maxLoad = liveActor.fetchMaxLoad();
    const heavyCount = Math.ceil((maxLoad * 0.6) / 100);
    const dropCount = Math.ceil((maxLoad * 0.25) / 100);
    const heavyOre = new Item(5004, { selfId: 1864, kind: 'Other.Material', slot: 0, mass: 100, stackable: true, equipped: false, amount: heavyCount });
    liveActor.backpack.items = [heavyOre];
    Generics.calculateStats(session, liveActor);
    assert.strictEqual(SurvivalFloor.weightPenalty(liveActor.model.load, maxLoad), 1, 'setup load starts above 50% weight threshold');
    deletePackets.length = 0;
    assert.strictEqual(liveActor.backpack.deleteItem(session, heavyOre.fetchId(), dropCount), true);
    const expectedRemainingLoad = (heavyCount - dropCount) * 100;
    assert.strictEqual(liveActor.model.load, expectedRemainingLoad, 'actor.model.load drops below 50% threshold');
    assert.strictEqual(SurvivalFloor.weightPenalty(liveActor.model.load, maxLoad), 0, 'weight penalty tier drops from 1 to 0');
    const tierPacket = deletePackets.find((pkt) => pkt[0] === 0x0e);
    assert.ok(tierPacket, 'crossing weight threshold emits StatusUpdate (0x0e)');
    assert.strictEqual(readStatusFields(tierPacket).get(0x0e), expectedRemainingLoad, 'StatusUpdate curLoad matches post-threshold load');
    assert.strictEqual(readStatusFields(tierPacket).get(0x0f), Math.trunc(maxLoad), 'StatusUpdate maxLoad matches actor maxLoad');

    // Case 4: detached new Actor(null, data) updates model.load cleanly without throwing on null session.
    const detachedActor = new Actor(null, {
        id: 2000108,
        name: 'headless-char-detached',
        title: '',
        race: 0,
        sex: 0,
        classId: 0,
        level: 20,
        exp: 0,
        sp: 0,
        hp: 500,
        maxHp: 500,
        mp: 200,
        maxMp: 200,
        cp: 100,
        maxCp: 100,
        str: 40,
        dex: 30,
        con: 43,
        int: 21,
        wit: 11,
        men: 25,
        locX: 0,
        locY: 0,
        locZ: 0,
        head: 0,
        pAtk: 50,
        pDef: 50,
        mAtk: 20,
        mDef: 50,
        pSpd: 300,
        mSpd: 333,
        runSpd: 115,
        walkSpd: 80,
        crit: 40,
        maxLoad: 50000,
        radius: 9,
        size: 23,
        items: [],
        paperdoll: {}
    });
    const detachedArrows = new Item(5005, { selfId: 17, kind: 'Other.Arrow', slot: 0, mass: 6, stackable: true, equipped: false, amount: 50 });
    detachedActor.backpack.ownerId = detachedActor.fetchId();
    detachedActor.backpack.items = [detachedArrows];
    Generics.calculateStats(null, detachedActor);
    assert.strictEqual(detachedActor.model.load, 300, 'detached actor initial load computed');
    const tempSession = { actor: detachedActor, persistenceMode: 'ephemeral', dataSendToMe: () => {} };
    assert.strictEqual(detachedActor.backpack.deleteItem(tempSession, detachedArrows.fetchId(), 20), true);
    assert.strictEqual(detachedActor.model.load, 180, 'detached actor load refreshes without throwing on null session');

    // Case 5: stripped mock items lacking fetchMass never crash deleteItem (both setLoad-only mocks and full Actors).
    const makeStrippedItem = (amt) => ({
        _amt: amt,
        fetchId: () => 5006,
        fetchSelfId: () => 57,
        fetchAmount() { return this._amt; },
        fetchStackable: () => true,
        fetchEquipped: () => false,
        fetchPetLocked: () => false,
        fetchClass1: () => 0,
        fetchClass2: () => 0,
        fetchSlot: () => 0,
        fetchEnchantLevel: () => 0,
        setAmount(v) { this._amt = v; }
    });
    const strippedBag = Object.create(LiveBackpack.prototype);
    strippedBag.ownerId = 2000109;
    const strippedItem = makeStrippedItem(25);
    strippedBag.items = [strippedItem];
    let mockSetLoadCalls = 0;
    const strippedSession = {
        persistenceMode: 'ephemeral',
        actor: {
            isDead: () => false,
            setLoad: () => { mockSetLoadCalls += 1; },
            backpack: strippedBag
        },
        dataSendToMe: () => {}
    };
    assert.strictEqual(strippedBag.deleteItem(strippedSession, 5006, 5), true);
    assert.strictEqual(strippedItem.fetchAmount(), 20, 'stripped mock item decrements safely without fetchMass');
    assert.strictEqual(mockSetLoadCalls, 0, 'stripped mock lacking fetchMass skips fetchTotalLoad safely');

    const strippedLiveItem = makeStrippedItem(15);
    liveActor.backpack.items = [strippedLiveItem];
    assert.strictEqual(liveActor.backpack.deleteItem(session, 5006, 5), true);
    assert.strictEqual(strippedLiveItem.fetchAmount(), 10, 'real Actor with stripped mock item decrements safely without fetchMass');
    } finally {
        Database.updateItemEquipState = originalEquipWrite;
    }
}

console.log('Inventory weight: arrow stacks, equipped gear, removal and client load update passed');
