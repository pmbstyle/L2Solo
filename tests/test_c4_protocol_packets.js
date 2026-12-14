const assert = require('assert');

require('../src/Global');

const AuthResponse = invoke('AuthenticationServer/Network/Response');
const GameOpcodes = invoke('GameServer/Network/Opcodes');
const GameRequest = invoke('GameServer/Network/Request');
const ServerResponse = invoke('GameServer/Network/Response');
const ReceivePacket = invoke('Packet/Receive');
const World = invoke('GameServer/World/World');
const DataCache = invoke('GameServer/DataCache');

DataCache.init();

function fakePaperdoll() {
    return Array.from({ length: 16 }, (_, slot) => ({
        id: 4000000 + slot,
        selfId: 1000 + slot
    }));
}

function fakeActor(paperdoll = fakePaperdoll()) {
    const paperdollIdSlots = [];
    const paperdollSelfIdSlots = [];

    const actor = {
        paperdollIdSlots,
        paperdollSelfIdSlots,
        backpack: {
            fetchTotalLoad: () => 123,
            fetchPaperdollId: (slot) => {
                paperdollIdSlots.push(slot);
                return paperdoll[slot]?.id || 0;
            },
            fetchPaperdollSelfId: (slot) => {
                paperdollSelfIdSlots.push(slot);
                return paperdoll[slot]?.selfId || 0;
            }
        },
        fetchLocX: () => 1,
        fetchLocY: () => 2,
        fetchLocZ: () => 3,
        fetchHead: () => 4,
        fetchId: () => 2000001,
        fetchName: () => 'C4Tester',
        fetchRace: () => 0,
        fetchSex: () => 0,
        fetchClassId: () => 10,
        fetchLevel: () => 20,
        fetchExp: () => 1000,
        fetchStr: () => 21,
        fetchDex: () => 22,
        fetchCon: () => 23,
        fetchInt: () => 24,
        fetchWit: () => 25,
        fetchMen: () => 26,
        fetchMaxHp: () => 300,
        fetchHp: () => 250,
        fetchMaxMp: () => 200,
        fetchMp: () => 150,
        fetchSp: () => 50,
        fetchMaxLoad: () => 5000,
        fetchCollectivePAtk: () => 10,
        fetchCollectiveAtkSpd: () => 20,
        fetchCollectivePDef: () => 30,
        fetchCollectiveEvasion: () => 40,
        fetchCollectiveAccur: () => 50,
        fetchCollectiveCritical: () => 60,
        fetchCollectiveMAtk: () => 70,
        fetchCollectiveCastSpd: () => 80,
        fetchCollectiveMDef: () => 90,
        fetchPvpFlag: () => 0,
        fetchKarma: () => 0,
        fetchCollectiveRunSpd: () => 120,
        fetchCollectiveWalkSpd: () => 80,
        fetchRunSpd: () => 120,
        fetchWalkSpd: () => 80,
        fetchSwim: () => 0,
        fetchAtkSpdMultiplier: () => 1,
        fetchRadius: () => 8,
        fetchSize: () => 24,
        fetchHair: () => 0,
        fetchHairColor: () => 0,
        fetchFace: () => 0,
        fetchIsGM: () => 0,
        fetchTitle: () => '',
        fetchClanId: () => 6000001,
        fetchClanPrivileges: () => 2047,
        fetchPrivateStoreType: () => 0,
        fetchIsCrafter: () => 0,
        fetchPk: () => 0,
        fetchPvp: () => 0,
        fetchRecRemain: () => 9,
        fetchEvalScore: () => 2,
        fetchMaxCp: () => 111,
        fetchCp: () => 77,
        fetchCharges: () => 3,
        state: {
            fetchSeated: () => false,
            fetchWalkin: () => false,
            fetchCombats: () => false,
            fetchDead: () => false
        }
    };

    return actor;
}

function fakeNpc() {
    return {
        fetchId: () => 3000001,
        fetchDispSelfId: () => 1007001,
        fetchAttackable: () => 0,
        fetchLocX: () => 11,
        fetchLocY: () => 22,
        fetchLocZ: () => 33,
        fetchHead: () => 44,
        fetchCollectiveCastSpd: () => 333,
        fetchCollectiveAtkSpd: () => 277,
        fetchCollectiveRunSpd: () => 120,
        fetchCollectiveWalkSpd: () => 80,
        fetchAtkSpdMultiplier: () => 1,
        fetchRadius: () => 8,
        fetchSize: () => 24,
        fetchWeapon: () => 0,
        fetchArmor: () => 0,
        fetchShield: () => 0,
        fetchStateRun: () => 1,
        fetchStateAttack: () => 0,
        fetchStateDead: () => 0,
        fetchStateInvisible: () => 0,
        fetchName: () => 'C4Npc',
        fetchTitle: () => 'Ready'
    };
}

function fakeItem(overrides = {}) {
    return {
        fetchClass1: () => overrides.class1 ?? 4,
        fetchClass2: () => overrides.class2 ?? 5,
        fetchId: () => overrides.id ?? 1000001,
        fetchSelfId: () => overrides.selfId ?? 1835,
        fetchAmount: () => overrides.amount ?? 1,
        fetchSlot: () => overrides.slot ?? 0,
        fetchPrice: () => overrides.price ?? 7,
        isWearable: () => overrides.wearable === true
    };
}

function findUtf16Terminator(buffer, offset) {
    for (let i = offset; i + 1 < buffer.length; i += 2) {
        if (buffer[i] === 0x00 && buffer[i + 1] === 0x00) {
            return i;
        }
    }
    return -1;
}

function charInfoEquipment(buffer) {
    const nameEnd = findUtf16Terminator(buffer, 21);
    const equipmentOffset = nameEnd + 2 + 16;

    return {
        head: buffer.readInt32LE(equipmentOffset),
        weapon: buffer.readInt32LE(equipmentOffset + 4),
        shield: buffer.readInt32LE(equipmentOffset + 8),
        twoHand: buffer.readInt32LE(equipmentOffset + 32)
    };
}

const authGG = AuthResponse.authGG(0x12345678);
assert.strictEqual(authGG[0], 0x0b, 'C4 AuthGG response opcode should be 0x0b');
assert.strictEqual(authGG.readInt32LE(1), 0x12345678);

assert.strictEqual(GameOpcodes.table[0xcd], GameRequest.showMap, 'C4 map request opcode should be wired');
assert.strictEqual(GameOpcodes.table[0x96], GameRequest.privateStoreSell, 'C4 RequestPrivateStoreSell opcode should be wired');
assert.strictEqual(GameOpcodes.table[0x79], GameRequest.privateStoreBuy, 'C4 RequestPrivateStoreBuy opcode should be wired');
assert.strictEqual(GameOpcodes.table[0x73], GameRequest.privateStoreManageSell, 'C4 private sell action should open the native manage window');
assert.strictEqual(GameOpcodes.table[0x74], GameRequest.privateStoreListSell, 'C4 private sell list should publish the configured rows');
assert.strictEqual(GameOpcodes.table[0x90], GameRequest.privateStoreManageBuy, 'C4 private buy action should open the native manage window');
assert.strictEqual(GameOpcodes.table[0x91], GameRequest.privateStoreListBuy, 'C4 private buy list should publish the configured rows');
const privateStoreSellWithC4Tail = Buffer.alloc(22);
privateStoreSellWithC4Tail[0] = 0x74;
privateStoreSellWithC4Tail.writeInt32LE(0, 1);
privateStoreSellWithC4Tail.writeInt32LE(1, 5);
privateStoreSellWithC4Tail.writeInt32LE(70001, 9);
privateStoreSellWithC4Tail.writeInt32LE(1, 13);
privateStoreSellWithC4Tail.writeInt32LE(1000, 17);
let capturedPrivateStoreSell = null;
const originalPublishPrivateStoreSell = invoke('GameServer/PrivateStore').publishSell;
invoke('GameServer/PrivateStore').publishSell = (_session, packaged, rows) => { capturedPrivateStoreSell = { packaged, rows }; return true; };
GameRequest.privateStoreListSell({}, privateStoreSellWithC4Tail);
invoke('GameServer/PrivateStore').publishSell = originalPublishPrivateStoreSell;
assert.deepStrictEqual(capturedPrivateStoreSell, { packaged: false, rows: [{ objectId: 70001, count: 1, price: 1000 }] }, 'C4 private sell publish should accept optional trailing fields');

// Exercise the native setup -> title -> publish -> quit requests through real
// session/socket delivery. C4 needs the owner's store mode before its message.
{
    const Session = invoke('GameServer/Session');
    const SendPacket = invoke('Packet/Send');
    const ownerPackets = [], observerPackets = [];
    const socketFor = (packets) => ({ write(packet) {
        assert.strictEqual(packet.readUInt16LE(0), packet.length, 'shop packets keep their transport framing');
        packets.push(packet.subarray(2));
    } });
    const owner = new Session(socketFor(ownerPackets));
    const observer = new Session(socketFor(observerPackets));
    const shopActor = fakeActor();
    const stock = {
        fetchId: () => 70001, fetchSelfId: () => 1463, fetchAmount: () => 10,
        fetchEquipped: () => false, fetchClass2: () => 5,
        fetchPrice: () => 400, isWearable: () => false
    };
    let storeType = 0, store = null, seated = false;
    Object.assign(shopActor, {
        fetchTitle: () => 'Crafter',
        fetchPrivateStoreType: () => storeType,
        setPrivateStoreType: (value) => { storeType = value; },
        fetchPrivateStore: () => store,
        setPrivateStore: (value) => { store = value; }
    });
    Object.assign(shopActor.state, {
        fetchSeated: () => seated,
        setSeated: (value) => { seated = value; },
        // Packet order only: the 2.5 s posture lock is pinned by test_posture_lock.
        fetchAnimated: () => false,
        setAnimated() {},
        fetchCasts: () => false,
        fetchHits: () => false
    });
    Object.assign(shopActor.backpack, {
        fetchItems: () => [stock],
        fetchItemRaw: (id) => id === stock.fetchId() ? stock : null,
        fetchTotalAdena: () => 10000
    });
    owner.actor = shopActor;
    const ownStoreType = (packet) => {
        assert.strictEqual(packet[0], 0x04, 'the owner receives UserInfo, never its own CharInfo');
        assert.strictEqual(packet.readInt32LE(17), shopActor.fetchId());
        const nameEnd = findUtf16Terminator(packet, 21);
        // C4 UserInfo: stats, two paperdoll arrays, combat/movement fields,
        // four doubles, and appearance fields precede the character title.
        const titleStart = nameEnd + 2 + ((19 + 32 + 20 + 4) * 4) + (4 * 8);
        const titleEnd = findUtf16Terminator(packet, titleStart);
        assert(titleEnd >= titleStart);
        assert.strictEqual(packet.toString('ucs2', titleStart, titleEnd), 'Crafter');
        return packet[titleEnd + 2 + (5 * 4) + 1]; // clan/relation fields, mount, store type
    };
    const originalVisiblePlayers = World.fetchVisibleRealPlayers;
    World.fetchVisibleRealPlayers = () => [observer];
    try {
        for (const [type, manageOpcode, titleOpcode, publishOpcode, quitOpcode, messageOpcode, title] of [
            [1, 0x73, 0x77, 0x74, 0x76, 0x9c, 'Продам Soulshot: D'],
            [3, 0x90, 0x94, 0x91, 0x93, 0xb9, 'Куплю материалы']
        ]) {
            ownerPackets.length = observerPackets.length = 0;
            GameOpcodes.table[manageOpcode](owner, Buffer.from([manageOpcode]));
            assert.strictEqual(storeType, type + 1);
            assert.strictEqual(seated, false);
            assert.strictEqual(ownStoreType(ownerPackets[0]), type + 1, 'opening setup synchronizes the owner store mode');
            assert(!observerPackets.some(packet => packet[0] === 0x04), 'private UserInfo never reaches observers');
            ownerPackets.length = observerPackets.length = 0;
            GameOpcodes.table[titleOpcode](owner, new SendPacket(titleOpcode).writeS(title).fetchBuffer());
            assert.strictEqual(store.title, title, 'the client title reaches the authoritative shop');
            assert.deepStrictEqual(ownerPackets.map(packet => packet[0]), [messageOpcode], 'setup acknowledges the shop title to its owner');
            assert.strictEqual(observerPackets.length, 0, 'a draft title is not published to observers');

            ownerPackets.length = observerPackets.length = 0;
            const publish = new SendPacket(publishOpcode);
            if (type === 1) publish.writeD(0);
            publish.writeD(1).writeD(type === 1 ? stock.fetchId() : stock.fetchSelfId());
            if (type === 3) publish.writeH(0).writeH(0);
            publish.writeD(2).writeD(400);
            GameOpcodes.table[publishOpcode](owner, publish.fetchBuffer());
            assert.strictEqual(storeType, type);
            assert.strictEqual(seated, true);
            assert.deepStrictEqual(ownerPackets.map(packet => packet[0]), [0x2f, 0x04, messageOpcode],
                'publishing sends the seated state, own UserInfo store mode, then the shop message as in Lisvus');
            assert.strictEqual(ownerPackets[0].readInt32LE(5), 0, 'the owner receives the seated state first');
            assert.strictEqual(ownStoreType(ownerPackets[1]), type, 'the client enters sell/buy mode before receiving its message');
            const message = ownerPackets[2];
            assert.strictEqual(message.readInt32LE(1), shopActor.fetchId());
            assert.strictEqual(message.toString('ucs2', 5, findUtf16Terminator(message, 5)), title);
            assert.deepStrictEqual(observerPackets.map(packet => packet[0]), [0x2f, 0x03, messageOpcode],
                'observers receive the seated state, shop CharInfo, and title in order');
            assert(observerPackets[2].equals(message), 'the owner and observers receive the same shop message');
            assert.strictEqual(shopActor.fetchTitle(), 'Crafter', 'the shop message stays separate from the character title');

            ownerPackets.length = observerPackets.length = 0;
            GameOpcodes.table[quitOpcode](owner, Buffer.from([quitOpcode]));
            assert.strictEqual(storeType, 0);
            assert.strictEqual(seated, false);
            assert.deepStrictEqual(ownerPackets.map(packet => packet[0]), [0x2f, 0x04]);
            assert.strictEqual(ownStoreType(ownerPackets[1]), 0, 'quitting clears the owner store mode');
            assert.deepStrictEqual(observerPackets.map(packet => packet[0]), [0x2f, 0x03]);
        }
        const Manufacture = invoke('GameServer/Crafting/ManufactureShop');
        shopActor.backpack.fetchRecipeBook = () => [{ recipeId: 1 }];
        shopActor.backpack.fetchDwarvenCraftLevel = () => 1;
        ownerPackets.length = observerPackets.length = 0;
        assert(Manufacture.open(owner));
        assert.strictEqual(ownStoreType(ownerPackets.find(packet => packet[0] === 0x04)), 6);
        assert(!observerPackets.some(packet => packet[0] === 0x04));
        ownerPackets.length = observerPackets.length = 0;
        assert(Manufacture.publish(owner, [{ recipeId: 1, price: 100 }]));
        assert.deepStrictEqual(ownerPackets.map(packet => packet[0]), [0x2f, 0x04, 0xdb]);
        assert.strictEqual(ownStoreType(ownerPackets[1]), 5, 'native manufacture enters the owner store mode before its message');
        assert.deepStrictEqual(observerPackets.map(packet => packet[0]), [0x2f, 0x03, 0xdb]);
        Manufacture.open(owner);
        ownerPackets.length = observerPackets.length = 0;
        invoke('GameServer/Network/Request/RecipeShopManageQuit')(owner);
        assert.strictEqual(ownStoreType(ownerPackets[0]), 0);
        assert.deepStrictEqual(observerPackets.map(packet => packet[0]), [0x03]);
    } finally {
        World.fetchVisibleRealPlayers = originalVisiblePlayers;
    }
}

// 0x30 Appeared must send UserInfo only to the arriving player and CharInfo
// to nearby observers; broadcasting UserInfo to others corrupts C4 client state.
{
    const Session = invoke('GameServer/Session');
    assert.strictEqual(GameOpcodes.table[0x30], GameRequest.appeared, 'C4 Appeared opcode should be wired');
    const travelerPackets = [], observerPackets = [], emptyPackets = [];
    const socketFor = (packets) => ({ write(packet) {
        assert.strictEqual(packet.readUInt16LE(0), packet.length, 'Appeared packets keep their transport framing');
        packets.push(packet.subarray(2));
    } });
    const traveler = new Session(socketFor(travelerPackets));
    const observer = new Session(socketFor(observerPackets));
    const emptySession = new Session(socketFor(emptyPackets));
    traveler.accountId = 'headless-account-a';
    observer.accountId = 'headless-account-b';
    const travelerActor = fakeActor();
    const observerActor = fakeActor();
    travelerActor.fetchId = () => 2000101;
    travelerActor.fetchName = () => 'headless-char-a';
    travelerActor.session = traveler;
    observerActor.fetchId = () => 2000102;
    observerActor.fetchName = () => 'headless-char-b';
    observerActor.session = observer;
    traveler.actor = travelerActor;
    observer.actor = observerActor;

    const visibilityCalls = [];
    const originalVisiblePlayers = World.fetchVisibleRealPlayers;
    World.fetchVisibleRealPlayers = (sourceSession, creature) => {
        visibilityCalls.push([sourceSession, creature]);
        return [observer];
    };
    try {
        traveler.dataReceive(Buffer.from([3, 0, 0x30]));
        assert.deepStrictEqual(travelerPackets.map(packet => packet[0]), [0x04],
            'Appeared must send UserInfo only to the arriving player, never its own CharInfo');
        assert.strictEqual(travelerPackets[0].readInt32LE(17), travelerActor.fetchId());
        assert.deepStrictEqual(observerPackets.map(packet => packet[0]), [0x03],
            'Appeared must broadcast CharInfo to nearby observers, never UserInfo');
        assert.strictEqual(observerPackets[0].readInt32LE(17), travelerActor.fetchId());
        assert.strictEqual(observer.knownCharacterActors?.get(travelerActor.fetchId())?.deref(), travelerActor,
            'observer visibility tracking should record the arriving character from CharInfo');
        assert.deepStrictEqual(visibilityCalls, [[traveler, travelerActor]],
            'Appeared should resolve nearby observers around the arriving actor');

        travelerPackets.length = observerPackets.length = visibilityCalls.length = 0;
        GameRequest.appeared(traveler, null);
        assert.deepStrictEqual(travelerPackets.map(packet => packet[0]), [0x04],
            'Appeared should tolerate a null buffer because 0x30 has no payload');
        assert.deepStrictEqual(observerPackets.map(packet => packet[0]), [0x03]);

        observerPackets.length = visibilityCalls.length = 0;
        GameOpcodes.table[0x30](emptySession, Buffer.from([0x30]));
        GameRequest.appeared(null, null);
        assert.strictEqual(emptyPackets.length, 0, 'Appeared without an attached actor must send nothing');
        assert.strictEqual(observerPackets.length, 0, 'Appeared without an attached actor must not notify observers');
        assert.strictEqual(visibilityCalls.length, 0);
    } finally {
        World.fetchVisibleRealPlayers = originalVisiblePlayers;
    }
}

const privateSaleRows = [
    { objectId: 71001, selfId: 1988, count: 1, price: 72863, referencePrice: 9715, enchant: 0 },
    { objectId: 71002, selfId: 4057, count: 1, price: 63635, referencePrice: 8485, enchant: 0 },
    { objectId: 71003, selfId: 4065, count: 2, price: 55770, referencePrice: 7436, enchant: 3 }
];
const privateSaleItems = new Map(privateSaleRows.map((row) => [row.objectId, {
    fetchClass2: () => 5,
    fetchId: () => row.objectId,
    fetchSelfId: () => row.selfId,
    fetchAmount: () => row.count,
    fetchEquipped: () => false,
    fetchEnchantLevel: () => row.enchant,
    fetchPrice: () => row.referencePrice,
    isWearable: () => false
}]));
const privateSaleSeller = {
    fetchId: () => 900000783,
    fetchPrivateStore: () => ({ packageSale: false, items: privateSaleRows }),
    backpack: { fetchItemRaw: (id) => privateSaleItems.get(id) }
};
const privateSalePacket = ServerResponse.privateStoreListSell(privateSaleSeller,
    { backpack: { fetchTotalAdena: () => 13929055 } });
assert.strictEqual(privateSalePacket[0], 0x9b);
assert.strictEqual(privateSalePacket.readInt32LE(13), 3);
privateSaleRows.forEach((row, index) => {
    const offset = 17 + index * 34;
    assert.strictEqual(privateSalePacket.readInt32LE(offset + 4), row.objectId);
    assert.strictEqual(privateSalePacket.readInt32LE(offset + 8), row.selfId,
        'each C4 private-sale row must start after the previous reference price');
    assert.strictEqual(privateSalePacket.readInt32LE(offset + 12), row.count);
    assert.strictEqual(privateSalePacket.readInt16LE(offset + 18), row.enchant);
    assert.strictEqual(privateSalePacket.readInt32LE(offset + 26), row.price);
    assert.strictEqual(privateSalePacket.readInt32LE(offset + 30), row.referencePrice);
});
assert.strictEqual(GameOpcodes.table[0xb6], GameRequest.recipeShopMakeItem, 'C4 RequestRecipeShopMakeItem opcode should be wired');
assert.strictEqual(GameOpcodes.table[0xb7], GameRequest.recipeShopManagePrev, 'C4 RequestRecipeShopManagePrev opcode should be wired');
assert.strictEqual(GameOpcodes.table[0x2b], GameRequest.dismissParty, 'C4 RequestWithDrawalParty should be wired to 0x2b');
assert.strictEqual(GameOpcodes.table[0x2c], GameRequest.oustPartyMember, 'C4 RequestOustPartyMember should be wired to 0x2c');

const partySession = { actor: { fetchName: () => 'C4Tester' } };
const originalDismissParty = World.dismissParty;
const originalOustPartyMember = World.oustPartyMember;
let partyAction = null;
World.dismissParty = (session, actor) => { partyAction = { type: 'withdraw', session, actor }; };
World.oustPartyMember = (session, actor, data) => { partyAction = { type: 'oust', session, actor, data }; };
try {
    GameOpcodes.table[0x2b](partySession, Buffer.from([0x2b]));
    assert.strictEqual(partyAction.type, 'withdraw', 'C4 /leave packet must not attempt to read a member name');

    const oustPacket = Buffer.concat([Buffer.from([0x2c]), Buffer.from('Mina', 'ucs2'), Buffer.alloc(2)]);
    GameOpcodes.table[0x2c](partySession, oustPacket);
    assert.deepStrictEqual(partyAction, {
        type: 'oust', session: partySession, actor: partySession.actor, data: { name: 'Mina' }
    }, 'C4 oust packet should pass the named party member');
} finally {
    World.dismissParty = originalDismissParty;
    World.oustPartyMember = originalOustPartyMember;
}

const joinPartyRequest = Buffer.concat([
    Buffer.from([0x29]),
    Buffer.from('Mina', 'ucs2'),
    Buffer.alloc(2),
    Buffer.from([0x01, 0x00, 0x00, 0x00])
]);
const joinPartyPacket = new ReceivePacket(joinPartyRequest);
joinPartyPacket.readS().readD();
assert.strictEqual(joinPartyPacket.data[0], 'Mina', 'C4 RequestJoinParty should read target name');
assert.strictEqual(joinPartyPacket.data[1], 1, 'C4 RequestJoinParty should read distribution after target name');

const askJoinParty = ServerResponse.askForTeamUp('Embri', 1);
assert.strictEqual(askJoinParty[0], 0x39, 'C4 AskJoinParty response opcode should be 0x39');
const askJoinPartyEnd = findUtf16Terminator(askJoinParty, 1);
assert.strictEqual(askJoinParty.toString('ucs2', 1, askJoinPartyEnd), 'Embri');
assert.strictEqual(askJoinParty.readInt32LE(askJoinPartyEnd + 2), 1);

let mapPacket = null;
GameRequest.showMap({
    dataSendToMe(packet) {
        mapPacket = packet;
    }
});
assert.ok(mapPacket, 'show map request should send a response packet');
assert.strictEqual(mapPacket[0], 0x9d, 'C4 ShowMap response opcode should be 0x9d');
assert.strictEqual(mapPacket.readInt32LE(1), 1665, 'default world map id should be sent');

const chooseInventoryItem = ServerResponse.chooseInventoryItem(731);
assert.strictEqual(chooseInventoryItem[0], 0x6f, 'C4 ChooseInventoryItem response opcode should be 0x6f');
assert.strictEqual(chooseInventoryItem.readInt32LE(1), 731, 'C4 ChooseInventoryItem should send the selected scroll item id');

const actor = fakeActor();
const movementTarget = {
    fetchId: () => 3000001,
    fetchLocX: () => 101,
    fetchLocY: () => 202,
    fetchLocZ: () => 303
};
const moveToPawn = ServerResponse.moveToPawn(actor, movementTarget, 80);
assert.strictEqual(moveToPawn[0], 0x60, 'C4 MoveToPawn opcode should be 0x60');
assert.strictEqual(moveToPawn.readInt32LE(5), movementTarget.fetchId(), 'C4 MoveToPawn should include the target object id');
assert.strictEqual(moveToPawn.readInt32LE(25), movementTarget.fetchLocX(), 'C4 MoveToPawn must include target X after source coordinates');
assert.strictEqual(moveToPawn.readInt32LE(29), movementTarget.fetchLocY(), 'C4 MoveToPawn must include target Y after source coordinates');
assert.strictEqual(moveToPawn.readInt32LE(33), movementTarget.fetchLocZ(), 'C4 MoveToPawn must include target Z after source coordinates');

const groundItem = {
    fetchId: () => 1000002,
    fetchSelfId: () => 57,
    fetchLocX: () => 11,
    fetchLocY: () => 22,
    fetchLocZ: () => 33,
    fetchStackable: () => 1,
    fetchAmount: () => 1234
};
const spawnItem = ServerResponse.spawnItem(groundItem);
assert.strictEqual(spawnItem[0], 0x0b, 'C4 SpawnItem opcode should be 0x0b');
assert.strictEqual(spawnItem.readInt32LE(25), groundItem.fetchAmount(), 'C4 SpawnItem should include the ground stack amount');
assert.strictEqual(spawnItem.readInt32LE(29), 0, 'C4 SpawnItem must include its trailing protocol field');

const etcStatusUpdate = ServerResponse.etcStatusUpdate(actor);
assert.strictEqual(etcStatusUpdate[0], 0xf3, 'C4 EtcStatusUpdate response opcode should be 0xf3');
assert.strictEqual(etcStatusUpdate.readInt32LE(1), 3, 'C4 EtcStatusUpdate should send current charges first');
assert.strictEqual(etcStatusUpdate.readInt32LE(5), 0, 'C4 EtcStatusUpdate should default weight penalty to zero');

const userInfo = ServerResponse.userInfo(actor);
assert.strictEqual(userInfo[0], 0x04);
assert.strictEqual(userInfo.readInt32LE(13), 0, 'C4 UserInfo must send boat object id, not character heading');
const userInfoSlots = [7, ...Array.from({ length: 14 }, (_, i) => i).filter(slot => slot !== 7), 16];
assert.deepStrictEqual(actor.paperdollIdSlots, userInfoSlots);
assert.deepStrictEqual(actor.paperdollSelfIdSlots, userInfoSlots);
assert.ok(userInfo.includes(0xff), 'C4 UserInfo should include trailing name-color bytes');

const fullBodyPaperdoll = fakePaperdoll();
fullBodyPaperdoll[16] = { id: 4000016, selfId: 1016 };
const fullBodyActor = fakeActor(fullBodyPaperdoll);
const fullBodyUserInfo = ServerResponse.userInfo(fullBodyActor);
assert.ok(fullBodyUserInfo, 'full-body equipment should still produce UserInfo');
assert.ok(!fullBodyActor.paperdollIdSlots.includes(15), 'internal full-body slot must not be serialized as a C4 equipment field');
assert.ok(!fullBodyActor.paperdollSelfIdSlots.includes(15), 'internal full-body item slot must not be serialized as a C4 equipment field');
const userInfoEquipmentOffset = 1 + 20 + Buffer.byteLength('C4Tester\0', 'ucs2') + (19 * 4);
assert.strictEqual(userInfo.readInt32LE(userInfoEquipmentOffset + (14 * 4)), 4000007, 'C4 UserInfo must repeat the right-hand weapon before the hair field');
assert.strictEqual(fullBodyUserInfo.readInt32LE(userInfoEquipmentOffset + (15 * 4)), 4000016, 'C4 UserInfo sends the hair object ID after the repeated weapon');
assert.strictEqual(userInfo.readInt32LE(userInfoEquipmentOffset + (30 * 4)), 1007, 'C4 UserInfo must repeat the right-hand weapon display id before the hair field');
assert.strictEqual(fullBodyUserInfo.readInt32LE(userInfoEquipmentOffset + (31 * 4)), 1016, 'C4 UserInfo sends the hair display ID after the repeated weapon');
actor.effects = { stun: { key: 'stun', id: 100, type: 'debuff', expiresAt: Date.now() + 10000 } };
assert.ok(ServerResponse.userInfo(actor).includes(0x40), 'C4 UserInfo should expose the stun abnormal-effect mask');

const charInfo = ServerResponse.charInfo(actor);
assert.strictEqual(charInfo[0], 0x03);
assert.strictEqual(charInfo.readInt32LE(13), 0, 'C4 CharInfo must send boat object id, not character heading');
assert.ok(charInfo.includes(0xff), 'C4 CharInfo should include trailing name-color bytes');
assert.strictEqual(charInfoEquipment(charInfo).weapon, 1007, 'C4 CharInfo should display right-hand weapons');
const speedActor = fakeActor();
speedActor.fetchRunSpd = () => 115;
speedActor.fetchWalkSpd = () => 80;
speedActor.fetchCollectiveRunSpd = () => 125.32994306319671;
speedActor.fetchCollectiveWalkSpd = () => 87.18604734831075;
const speedInfo = ServerResponse.charInfo(speedActor);
const speedNameEnd = findUtf16Terminator(speedInfo, 21);
const speedOffset = speedNameEnd + 2 + (20 * 4);
assert.strictEqual(speedInfo.readInt32LE(speedOffset), 115, 'C4 CharInfo must send base run speed separately from its multiplier');
assert.strictEqual(speedInfo.readInt32LE(speedOffset + 4), 80, 'C4 CharInfo must send base walk speed separately from its multiplier');
assert(
    Math.abs(speedInfo.readDoubleLE(speedOffset + (8 * 4)) - 1.0898255918538844) < 0.000001,
    'C4 CharInfo must send the current movement-speed multiplier for remote interpolation'
);
const penalizedSpeedActor = fakeActor();
penalizedSpeedActor.fetchRunSpd = () => 115;
penalizedSpeedActor.fetchWalkSpd = () => 80;
penalizedSpeedActor.fetchCollectiveRunSpd = () => 28;
penalizedSpeedActor.fetchCollectiveWalkSpd = () => 87.18604734831075;
const penalizedSpeedInfo = ServerResponse.charInfo(penalizedSpeedActor);
const penalizedSpeedNameEnd = findUtf16Terminator(penalizedSpeedInfo, 21);
const penalizedSpeedOffset = penalizedSpeedNameEnd + 2 + (20 * 4);
assert.strictEqual(penalizedSpeedInfo.readInt32LE(penalizedSpeedOffset), 115, 'C4 CharInfo must retain template run speed during a run-only penalty');
assert.strictEqual(penalizedSpeedInfo.readInt32LE(penalizedSpeedOffset + 4), 80, 'C4 CharInfo must not inflate template walk speed using the run multiplier');
assert(
    Math.abs(penalizedSpeedInfo.readDoubleLE(penalizedSpeedOffset + (8 * 4)) - (28 / 115)) < 0.000001,
    'C4 CharInfo must encode the temporary run penalty only in its movement multiplier'
);
const enchantedActor = fakeActor();
enchantedActor.backpack.fetchItemRaw = () => ({ fetchEnchantLevel: () => 12 });
const enchantedUserInfo = ServerResponse.userInfo(enchantedActor);
const enchantedUserNameColorOffset = enchantedUserInfo.lastIndexOf(Buffer.from([0xff, 0xff, 0xff, 0x00]));
assert.strictEqual(enchantedUserInfo[enchantedUserNameColorOffset - 21], 12, 'C4 UserInfo should expose the active weapon enchant effect');
const enchantedCharInfo = ServerResponse.charInfo(enchantedActor);
const enchantedCharNameColorOffset = enchantedCharInfo.lastIndexOf(Buffer.from([0xff, 0xff, 0xff, 0x00]));
assert.strictEqual(enchantedCharInfo[enchantedCharNameColorOffset - 21], 12, 'C4 CharInfo should expose the active weapon enchant effect');
enchantedActor.fetchMounted = () => true;
const mountedUserInfo = ServerResponse.userInfo(enchantedActor);
assert.strictEqual(mountedUserInfo[enchantedUserNameColorOffset - 21], 0, 'mounted C4 users should suppress the weapon enchant effect');
assert.strictEqual(ServerResponse.charInfo(enchantedActor)[enchantedCharNameColorOffset - 21], 0, 'mounted C4 characters should suppress the weapon enchant effect');
enchantedActor.fetchMountNpcId = () => 12527;
const striderCharInfo = ServerResponse.charInfo(enchantedActor);
const striderTailEnd = striderCharInfo.lastIndexOf(Buffer.from([0xff, 0xff, 0xff, 0x00])) + 4;
assert.strictEqual(striderCharInfo.readInt32LE(striderTailEnd-37), 1012527, 'C4 clients identify the actual strider variant');
const boatActor = fakeActor();
boatActor.fetchBoatId = () => 7000001;
assert.strictEqual(ServerResponse.userInfo(boatActor).readInt32LE(13), 7000001, 'C4 UserInfo should preserve an attached boat object id');
assert.strictEqual(ServerResponse.charInfo(boatActor).readInt32LE(13), 7000001, 'C4 CharInfo should preserve an attached boat object id');
const nameColorOffset = charInfo.lastIndexOf(Buffer.from([0xff, 0xff, 0xff, 0x00]));
assert.ok(nameColorOffset > 0, 'C4 CharInfo should end its meaningful payload with name color');
const charInfoTail = charInfo.subarray(nameColorOffset + 4 - 37, nameColorOffset + 4);
const environmentOffset = nameColorOffset + 4 - 40;
assert.strictEqual(charInfo[environmentOffset], 0, 'C4 observers use ground speed on land');
const swimmer = fakeActor();
swimmer.fetchRecRemain = () => 1;
assert.strictEqual(ServerResponse.charInfo(swimmer)[environmentOffset], 0, 'one recommendation left must not select water speed on land');
swimmer.stateWater = true;
assert.strictEqual(ServerResponse.charInfo(swimmer)[environmentOffset], 1, 'C4 observers use water speed underwater');
swimmer.isFlying = () => true;
assert.strictEqual(ServerResponse.charInfo(swimmer)[environmentOffset], 0, 'flight bypasses water speed');
swimmer.isFlying = () => false;
swimmer.fetchBoatId = () => 7000001;
assert.strictEqual(ServerResponse.charInfo(swimmer)[environmentOffset], 0, 'boat passengers do not swim');
assert.strictEqual(charInfo.readUInt16LE(nameColorOffset + 4 - 39), 2, 'C4 public recommendation score drives blue names');
const ownNameColorOffset = userInfo.lastIndexOf(Buffer.from([0xff, 0xff, 0xff, 0x00]));
assert.strictEqual(userInfo.readUInt16LE(ownNameColorOffset + 4 - 51), 9, 'C4 own recommendation allowance');
assert.strictEqual(userInfo.readUInt16LE(ownNameColorOffset + 4 - 49), 2, 'C4 own recommendation score');
assert.strictEqual(charInfoTail.readInt32LE(0), 1000000, 'C4 CharInfo should send mount NPC id with the client NPC offset before class id');
assert.strictEqual(charInfoTail.readInt32LE(4), 10, 'C4 CharInfo should send class id after mount NPC id');
assert.strictEqual(charInfoTail.readInt32LE(8), 0, 'C4 CharInfo should not send CP in the public tail');

const visualStateActor = fakeActor();
visualStateActor.state = {
    fetchSeated: () => false,
    fetchWalkin: () => true,
    fetchCombats: () => true,
    fetchDead: () => true
};
const visualStateInfo = ServerResponse.charInfo(visualStateActor);
const visualNameEnd = findUtf16Terminator(visualStateInfo, 21);
const visualTitleStart = visualNameEnd + 2 + (28 * 4) + (4 * 8) + (3 * 4);
const visualTitleEnd = findUtf16Terminator(visualStateInfo, visualTitleStart);
const visualFlagsOffset = visualTitleEnd + 2 + (5 * 4);
assert.strictEqual(visualStateInfo[visualFlagsOffset + 1], 0, 'C4 CharInfo should mark a walking actor as not running');
assert.strictEqual(visualStateInfo[visualFlagsOffset + 2], 0, 'C4 CharInfo should suppress the red combat aura around player nameplates');
assert.strictEqual(visualStateInfo[visualFlagsOffset + 3], 1, 'C4 CharInfo must retain the authoritative dead flag after Die');

const privateStoreSell = ServerResponse.privateStoreMsg(actor, 'Cheap C-Grade gear');
assert.strictEqual(privateStoreSell[0], 0x9c, 'C4 PrivateStoreMsgSell should use opcode 0x9c');
assert.strictEqual(privateStoreSell.readInt32LE(1), actor.fetchId(), 'C4 PrivateStoreMsgSell should include the seller object id');
assert.strictEqual(privateStoreSell.toString('ucs2', 5, findUtf16Terminator(privateStoreSell, 5)), 'Cheap C-Grade gear', 'C4 PrivateStoreMsgSell should carry only the shop title after the object id');

const privateStoreBuy = ServerResponse.privateStoreBuyMsg(actor, 'Buying mats');
assert.strictEqual(privateStoreBuy[0], 0xb9, 'C4 PrivateStoreMsgBuy should use opcode 0xb9');
assert.strictEqual(privateStoreBuy.readInt32LE(1), actor.fetchId(), 'C4 PrivateStoreMsgBuy should include the buyer object id');
assert.strictEqual(privateStoreBuy.toString('ucs2', 5, findUtf16Terminator(privateStoreBuy, 5)), 'Buying mats', 'C4 PrivateStoreMsgBuy should carry only the shop title after the object id');

const wantedItem = {
    fetchId: () => 70001,
    fetchSelfId: () => 1864,
    fetchPrice: () => 75,
    fetchClass2: () => 5,
    fetchSlot: () => 0,
    isWearable: () => false
};
const privateBuyList = ServerResponse.privateStoreListBuy(actor, [{ item: wantedItem, amount: 12, price: 62 }], 5000);
assert.strictEqual(privateBuyList[0], 0xb8, 'C4 private buyer should open PrivateStoreListBuy, not the NPC SellList');
assert.strictEqual(privateBuyList.readInt32LE(1), actor.fetchId(), 'C4 PrivateStoreListBuy should identify the buyer merchant');
assert.strictEqual(privateBuyList.readInt32LE(9), 1, 'C4 PrivateStoreListBuy should include the wanted row count');
assert.strictEqual(privateBuyList.readInt32LE(13), 70001, 'C4 PrivateStoreListBuy should use the seller inventory object id');
assert.strictEqual(privateBuyList.readInt32LE(39), 62, 'C4 PrivateStoreListBuy should expose the buyer offer price');

const corruptedReferencePriceItem = {
    ...wantedItem,
    fetchPrice: () => 7857032704
};
const safePrivateBuyList = ServerResponse.privateStoreListBuy(actor, [{ item: corruptedReferencePriceItem, amount: 12, price: 62 }], 5000);
assert.strictEqual(safePrivateBuyList.readInt32LE(27), 100, 'C4 PrivateStoreListBuy should use the authoritative template reference price');
assert.strictEqual(safePrivateBuyList.readInt32LE(39), 62, 'C4 PrivateStoreListBuy should preserve the buyer offer after repairing a corrupt reference price');

const invalidOfferList = ServerResponse.privateStoreListBuy(actor, [{ item: wantedItem, amount: 12, price: 7857032704 }], 7857032704);
assert.strictEqual(invalidOfferList.readUInt32LE(5), 0xffffffff, 'C4 PrivateStoreListBuy should saturate an oversized adena display value');
assert.strictEqual(invalidOfferList.readInt32LE(9), 0, 'C4 PrivateStoreListBuy should omit an offer that cannot be represented by a C4 D field');

const oversizedInventoryItem = {
    ...wantedItem,
    fetchClass1: () => 4,
    fetchAmount: () => 111614128261,
    fetchEquipped: () => false
};
const highUnsignedInventoryItem = {
    ...oversizedInventoryItem,
    fetchAmount: () => 2600993176
};
const highUnsignedInventoryList = ServerResponse.itemsList([highUnsignedInventoryItem]);
assert.strictEqual(highUnsignedInventoryList.readUInt32LE(15), 2600993176,
    'C4 ItemsList should preserve a valid amount above signed int32');
const inventoryList = ServerResponse.itemsList([oversizedInventoryItem]);
assert.strictEqual(inventoryList.readUInt32LE(15), 0xffffffff,
    'C4 ItemsList should saturate an oversized inventory stack instead of crashing the server');

const unequippedAspis = {
    fetchClass1: () => 1,
    fetchId: () => 7627001,
    fetchSelfId: () => 627,
    fetchAmount: () => 1,
    fetchClass2: () => 1,
    fetchEquipped: () => false,
    fetchSlot: () => 0,
    fetchEnchantLevel: () => 0,
    isWearable: () => true
};
const aspisInventoryList = ServerResponse.itemsList([unequippedAspis]);
assert.strictEqual(aspisInventoryList.readUInt32LE(25), 2 ** 8,
    'C4 ItemsList should advertise an unequipped shield body part from its item template');
const aspisWarehouseList = ServerResponse.wareHouseDepositList([unequippedAspis], 0);
assert.strictEqual(aspisWarehouseList.readUInt32LE(27), 2 ** 8,
    'C4 warehouse lists should advertise an unequipped shield body part from its item template');

const weaponEnchantEffect = invoke('GameServer/Network/Response/WeaponEnchantEffect');
const PrivateStore = invoke('GameServer/PrivateStore');

for (const [rawEnchant, expectedH, expectedGlow] of [
    [32768, 32767, 127],
    [99999, 32767, 127],
    [-5, 0, 0],
    [-32768, 0, 0],
    [Number.NaN, 0, 0],
    [Infinity, 0, 0],
    [4.9, 4, 4]
]) {
    const testItem = {
        ...unequippedAspis,
        fetchPrice: () => 100,
        fetchEnchantLevel: () => rawEnchant
    };
    assert.strictEqual(ServerResponse.itemsList([testItem]).readInt16LE(29), expectedH,
        `C4 ItemsList should serialize enchant ${rawEnchant} as ${expectedH}`);
    assert.strictEqual(ServerResponse.wareHouseDepositList([testItem], 0).readInt16LE(31), expectedH,
        `C4 WareHouseDepositList should serialize enchant ${rawEnchant} as ${expectedH}`);
    assert.strictEqual(ServerResponse.wareHouseWithdrawalList([testItem], 0).readInt16LE(31), expectedH,
        `C4 WareHouseWithdrawalList should serialize enchant ${rawEnchant} as ${expectedH}`);
    assert.strictEqual(ServerResponse.petItemList([testItem]).readInt16LE(27), expectedH,
        `C4 PetItemList should serialize enchant ${rawEnchant} as ${expectedH}`);
    assert.strictEqual(ServerResponse.purchaseList([testItem], 0).readInt16LE(33), expectedH,
        `C4 PurchaseList should serialize enchant ${rawEnchant} as ${expectedH}`);
    assert.strictEqual(ServerResponse.tradeStart(actor, [testItem]).readInt16LE(29), expectedH,
        `C4 TradeStart should serialize enchant ${rawEnchant} as ${expectedH}`);
    assert.strictEqual(ServerResponse.tradeOwnAdd({ item: testItem, count: 1 }).readInt16LE(25), expectedH,
        `C4 TradeOwnAdd should serialize enchant ${rawEnchant} as ${expectedH}`);
    assert.strictEqual(ServerResponse.tradeOtherAdd({ item: testItem, count: 1 }).readInt16LE(25), expectedH,
        `C4 TradeOtherAdd should serialize enchant ${rawEnchant} as ${expectedH}`);

    const buyStoreRowItem = { ...wantedItem, fetchEnchantLevel: () => rawEnchant };
    assert.strictEqual(ServerResponse.privateStoreListBuy(actor, [{ item: buyStoreRowItem, amount: 1, price: 62 }], 5000).readInt16LE(21), expectedH,
        `C4 PrivateStoreListBuy should serialize enchant ${rawEnchant} as ${expectedH}`);

    const storeOwner = {
        fetchId: () => 900100,
        fetchPrivateStore: () => ({
            packageSale: false,
            items: [{ objectId: testItem.fetchId(), selfId: testItem.fetchSelfId(), count: 1, price: 150, enchant: rawEnchant }]
        }),
        backpack: {
            fetchTotalAdena: () => 5000,
            fetchItems: () => [testItem],
            fetchItemRaw: (id) => (Number(id) === testItem.fetchId() ? testItem : null)
        }
    };
    const storeCustomer = { backpack: { fetchTotalAdena: () => 5000 } };
    assert.strictEqual(ServerResponse.privateStoreListSell(storeOwner, storeCustomer).readInt16LE(35), expectedH,
        `C4 PrivateStoreListSell should serialize enchant ${rawEnchant} as ${expectedH}`);
    const manageSell = ServerResponse.privateStoreManageListSell(storeOwner, storeOwner.fetchPrivateStore());
    assert.strictEqual(manageSell.readInt16LE(33), expectedH,
        `C4 PrivateStoreManageListSell available list should serialize enchant ${rawEnchant} as ${expectedH}`);
    assert.strictEqual(manageSell.readInt16LE(67), expectedH,
        `C4 PrivateStoreManageListSell current list should serialize enchant ${rawEnchant} as ${expectedH}`);

    const buyManageOwner = {
        fetchId: () => 900101,
        backpack: { fetchTotalAdena: () => 5000, fetchItems: () => [] }
    };
    const manageBuy = ServerResponse.privateStoreManageListBuy(buyManageOwner, {
        items: [{ selfId: testItem.fetchSelfId(), enchant: rawEnchant, count: 1, price: 150 }]
    });
    assert.strictEqual(manageBuy.readInt16LE(21), expectedH,
        `C4 PrivateStoreManageListBuy should serialize enchant ${rawEnchant} as ${expectedH}`);

    assert.strictEqual(weaponEnchantEffect.enchantLevel(testItem), expectedGlow,
        `C4 WeaponEnchantEffect should clamp enchant ${rawEnchant} to ${expectedGlow}`);
}

const buyValidationPackets = [];
const buyValidationBaseActor = fakeActor();
const buyValidationSession = {
    actor: {
        ...buyValidationBaseActor,
        fetchId: () => 900102,
        fetchName: () => 'headless-char-store',
        fetchPrivateStoreType: () => 4,
        setPrivateStoreType(next) { this.storeType = next; },
        fetchPrivateStore() { return this.store; },
        setPrivateStore(next) { this.store = next; },
        fetchSkills: () => [],
        state: { fetchSeated: () => true },
        backpack: {
            ...buyValidationBaseActor.backpack,
            fetchTotalAdena: () => 10000,
            fetchItems: () => []
        }
    },
    dataSendToMe(packet) { buyValidationPackets.push(packet); },
    dataSendToOthers() {},
    dataSendToMeAndOthers() {}
};
for (const badEnchant of [-1, -32768, 32768, 4.5, Number.NaN, Infinity, '', '5', true, false]) {
    assert.strictEqual(
        PrivateStore.publishBuy(buyValidationSession, [{ selfId: 1864, enchant: badEnchant, count: 1, price: 10 }]),
        false,
        `PrivateStore.publishBuy should reject out-of-range/non-integer enchant ${JSON.stringify(badEnchant)}`
    );
}
for (const [validInput, expectedStored] of [[undefined, 0], [-0, 0], [32767, 32767]]) {
    buyValidationSession.actor.store = undefined;
    const row = validInput === undefined
        ? { selfId: 1864, count: 1, price: 10 }
        : { selfId: 1864, enchant: validInput, count: 1, price: 10 };
    assert.strictEqual(
        PrivateStore.publishBuy(buyValidationSession, [row]),
        true,
        `PrivateStore.publishBuy should accept valid enchant ${String(validInput)}`
    );
    assert.strictEqual(
        Object.is(buyValidationSession.actor.store.items[0].enchant, expectedStored),
        true,
        `PrivateStore.publishBuy should normalize enchant ${String(validInput)} to ${expectedStored}`
    );
}
buyValidationSession.actor.store = undefined;
for (const rawNegativeH of [-1, -32768]) {
    buyValidationPackets.length = 0;
    const buyRequest = Buffer.alloc(21);
    buyRequest[0] = 0x9a;
    buyRequest.writeInt32LE(1, 1);
    buyRequest.writeInt32LE(1864, 5);
    buyRequest.writeInt16LE(rawNegativeH, 9);
    buyRequest.writeInt16LE(0, 11);
    buyRequest.writeInt32LE(1, 13);
    buyRequest.writeInt32LE(10, 17);
    GameRequest.privateStoreListBuy(buyValidationSession, buyRequest);
    assert.strictEqual(buyValidationSession.actor.store, undefined,
        `C4 RequestPrivateStoreListBuy with signed Int16LE enchant ${rawNegativeH} must not publish a store`);
    assert.strictEqual(buyValidationPackets.some((packet) => packet[0] === 0x25), true,
        `C4 RequestPrivateStoreListBuy with negative enchant ${rawNegativeH} should send ActionFailed`);
}

const sellListWithOversizedWallet = ServerResponse.sellList(
    [{ item: oversizedInventoryItem, amount: 1, price: 20 }],
    111614128261
);
assert.strictEqual(sellListWithOversizedWallet.readUInt32LE(1), 0xffffffff,
    'C4 SellList should saturate an oversized Adena display value');

const originalConsumeMerchant = GameRequest.sell.consumeMerchant;
let capturedPrivateSell = null;
GameRequest.sell.consumeMerchant = (session, list, options) => {
    capturedPrivateSell = { session, list, options };
};
const privateSellSession = {
    actor: {
        fetchId: () => 50002,
        fetchName: () => 'headless-char-privatesell',
        isDead: () => false,
        fetchPrivateStoreType: () => 0,
        backpack: {}
    },
    activeMerchantTrade: {
        merchant: { fetchId: () => 50001 },
        store: { storeType: 3 }
    },
    dataSendToMe: () => assert.fail('valid C4 RequestPrivateStoreSell should not fail before trade execution')
};
const privateSellRequest = Buffer.alloc(29);
privateSellRequest[0] = 0x96;
privateSellRequest.writeInt32LE(50001, 1);
privateSellRequest.writeInt32LE(1, 5);
privateSellRequest.writeInt32LE(70001, 9);
privateSellRequest.writeInt32LE(1864, 13);
privateSellRequest.writeInt16LE(0, 17);
privateSellRequest.writeInt16LE(0, 19);
privateSellRequest.writeInt32LE(4, 21);
privateSellRequest.writeInt32LE(62, 25);
GameRequest.privateStoreSell(privateSellSession, privateSellRequest);
GameRequest.sell.consumeMerchant = originalConsumeMerchant;
assert.strictEqual(capturedPrivateSell.session, privateSellSession, 'C4 private sale should execute against the selected buyer store');
assert.deepStrictEqual(capturedPrivateSell.list, [{ objectId: 70001, selfId: 1864, amount: 4, price: 62 }], 'C4 private sale should parse object id, amount, and advertised price exactly');
assert.deepStrictEqual(capturedPrivateSell.options, { native: true }, 'C4 private sale should preserve the native refresh path');

// TON14/L2Solo#99: PrivateStore.publishBuy / publishSell state & restricted-item guards + positive controls.
buyValidationSession.actor.store = undefined;
for (const badBuyId of [57, 9999999, 1160, 6841, 5789, 2375]) {
    assert.strictEqual(
        PrivateStore.publishBuy(buyValidationSession, [{ selfId: badBuyId, enchant: 0, count: 1, price: 10 }]),
        false,
        `PrivateStore.publishBuy must reject restricted/invalid selfId ${badBuyId}`
    );
}
buyValidationSession.actor.isDead = () => true;
assert.strictEqual(
    PrivateStore.publishBuy(buyValidationSession, [{ selfId: 1864, enchant: 0, count: 1, price: 10 }]),
    false,
    'PrivateStore.publishBuy must re-check canManage and block dead actors'
);
buyValidationSession.actor.isDead = () => false;
assert.strictEqual(
    PrivateStore.publishBuy(buyValidationSession, [{ selfId: 1864, enchant: 0, count: 1, price: 10 }]),
    true,
    'positive control: PrivateStore.publishBuy accepts valid tradeable material when alive'
);

const sellValidationItems = new Map([
    [701, { fetchId: () => 701, fetchSelfId: () => 1160, fetchAmount: () => 1, fetchEquipped: () => false, fetchKind: () => 'Other.Quest', fetchClass2: () => 3 }],
    [702, { fetchId: () => 702, fetchSelfId: () => 5789, fetchAmount: () => 10, fetchEquipped: () => false, fetchKind: () => 'Other.Consumable', fetchClass2: () => 5 }],
    [703, { fetchId: () => 703, fetchSelfId: () => 1864, fetchAmount: () => 5, fetchEquipped: () => false, fetchKind: () => 'Other.Material', fetchClass2: () => 5 }]
]);
const sellValidationSession = {
    actor: {
        ...buyValidationBaseActor,
        fetchId: () => 900103,
        fetchName: () => 'headless-char-sell-store',
        fetchPrivateStoreType: () => 2,
        setPrivateStoreType(next) { this.storeType = next; },
        fetchPrivateStore() { return this.store; },
        setPrivateStore(next) { this.store = next; },
        isDead: () => false,
        state: { fetchSeated: () => true },
        backpack: {
            ...buyValidationBaseActor.backpack,
            fetchItemRaw: (id) => sellValidationItems.get(id) || null
        }
    },
    dataSendToMe() {},
    dataSendToOthers() {},
    dataSendToMeAndOthers() {}
};
assert.strictEqual(PrivateStore.publishSell(sellValidationSession, false, [{ objectId: 701, count: 1, price: 10 }]), false,
    'PrivateStore.publishSell must block quest items');
assert.strictEqual(PrivateStore.publishSell(sellValidationSession, false, [{ objectId: 702, count: 1, price: 10 }]), false,
    'PrivateStore.publishSell must block beginner shots');
sellValidationSession.actor.isDead = () => true;
assert.strictEqual(PrivateStore.publishSell(sellValidationSession, false, [{ objectId: 703, count: 1, price: 10 }]), false,
    'PrivateStore.publishSell must re-check canManage and block dead actors');
sellValidationSession.actor.isDead = () => false;
assert.strictEqual(PrivateStore.publishSell(sellValidationSession, false, [{ objectId: 703, count: 1, price: 10 }]), true,
    'positive control: PrivateStore.publishSell accepts valid tradeable material when alive');

// TON14/L2Solo#99: PrivateStoreSell (0x96) AFK buy-shop guards and PrivateStore.open actor-pin check.
const AfkTradeService = invoke('GameServer/AfkTrade/AfkTradeService');
(async () => {
    const savedFindProjection = AfkTradeService.findProjection;
    const savedFindOwnerProjection = AfkTradeService.findOwnerProjection;
    const savedStop = AfkTradeService.stop;
    const savedSellToShop = AfkTradeService.sellToShop;
    try {
        let liveProjection = { actor: { fetchPrivateStore: () => ({ afkTrade: true, storeType: 3, items: [{ selfId: 1864, count: 10, price: 62 }, { selfId: 1160, count: 10, price: 62 }] }) } };
        const afkSellCalls = [];
        AfkTradeService.findProjection = () => liveProjection;
        AfkTradeService.sellToShop = async (...args) => { afkSellCalls.push(args); };
        const afkBag = new Map([
            [70001, { fetchId: () => 70001, fetchSelfId: () => 1864, fetchAmount: () => 10, fetchEquipped: () => false, fetchPetLocked: () => false, fetchKind: () => 'Other.Material', fetchClass2: () => 5 }],
            [70002, { fetchId: () => 70002, fetchSelfId: () => 1864, fetchAmount: () => 10, fetchEquipped: () => false, fetchPetLocked: () => true, fetchKind: () => 'Other.Material', fetchClass2: () => 5 }],
            [70003, { fetchId: () => 70003, fetchSelfId: () => 1160, fetchAmount: () => 10, fetchEquipped: () => false, fetchPetLocked: () => false, fetchKind: () => 'Other.Quest', fetchClass2: () => 3 }]
        ]);
        const makeAfkSellSession = (overrides = {}) => {
            const sent = [];
            const actor = {
                fetchId: () => 50002,
                isDead: () => false,
                fetchPrivateStoreType: () => 0,
                backpack: { fetchItemRaw: (id) => afkBag.get(id) || null },
                ...(overrides.actor || {})
            };
            return {
                actor,
                sent,
                socket: { destroyed: false },
                activeMerchantTrade: {
                    merchant: { fetchId: () => 50001 },
                    store: { afkTrade: true, storeType: 3, items: [{ selfId: 1864, count: 10, price: 62 }] }
                },
                dataSendToMe(p) { sent.push(p); },
                ...(overrides.session || {})
            };
        };
        const makeSellBuf = (objectId, selfId) => {
            const b = Buffer.from(privateSellRequest);
            b.writeInt32LE(objectId, 9);
            b.writeInt32LE(selfId, 13);
            return b;
        };
        await Promise.all([
            GameRequest.privateStoreSell(makeAfkSellSession({ actor: { isDead: () => true } }), makeSellBuf(70001, 1864)),
            GameRequest.privateStoreSell(makeAfkSellSession({ actor: { fetchPrivateStoreType: () => 1 } }), makeSellBuf(70001, 1864)),
            GameRequest.privateStoreSell(makeAfkSellSession(), makeSellBuf(70002, 1864)),
            GameRequest.privateStoreSell(makeAfkSellSession(), makeSellBuf(70003, 1160)),
            GameRequest.privateStoreSell(makeAfkSellSession({ session: { characterLeaving: true } }), makeSellBuf(70001, 1864)),
            GameRequest.privateStoreSell(makeAfkSellSession({ session: { socket: { destroyed: true } } }), makeSellBuf(70001, 1864))
        ]);
        assert.strictEqual(afkSellCalls.length, 0, 'blocked PrivateStoreSell states and restricted items must not call sellToShop');

        // Missing projection from the very first call must NOT fall back to cached store.
        AfkTradeService.findProjection = () => null;
        const missingProjSession = makeAfkSellSession();
        await GameRequest.privateStoreSell(missingProjSession, makeSellBuf(70001, 1864));
        assert.strictEqual(afkSellCalls.length, 0, 'absent projection from first call must not fall back to stale store');
        assert(missingProjSession.sent.some((p) => p[0] === 0x25));

        // Positive control on the same fixture: valid alive seller sells normal material,
        // and the validate callback re-checks petLocked before commit.
        AfkTradeService.findProjection = () => liveProjection;
        const validAfk = makeAfkSellSession();
        await GameRequest.privateStoreSell(validAfk, makeSellBuf(70001, 1864));
        assert.strictEqual(afkSellCalls.length, 1, 'positive control: valid PrivateStoreSell calls AfkTradeService.sellToShop');
        const validateRow = afkSellCalls[0][4]?.validate;
        assert.strictEqual(typeof validateRow, 'function', 'PrivateStoreSell must pass actor-pinning validate callback');
        assert.doesNotThrow(() => validateRow(), 'validate callback passes while item is unlocked');
        const origBagEntry = afkBag.get(70001);
        afkBag.set(70001, { ...origBagEntry, fetchPetLocked: () => true });
        assert.throws(() => validateRow(), /afk_trade_demand_changed/,
            'validate callback must reject an item that becomes pet-locked before commit');
        afkBag.set(70001, origBagEntry);

        // PrivateStore.open must not open a manage window if actor switched during AfkTrade.stop.
        let openedWindow = false;
        const switchedSession = {
            actor: {
                ...buyValidationBaseActor,
                fetchId: () => 900104,
                fetchName: () => 'headless-char-open-switch',
                isDead: () => false,
                setPrivateStoreType() { openedWindow = true; },
                fetchPrivateStoreType: () => 0
            },
            dataSendToMe() {},
            dataSendToOthers() {}
        };
        AfkTradeService.findOwnerProjection = () => ({ shopId: 1 });
        AfkTradeService.stop = async () => {
            switchedSession.actor = { fetchId: () => 900105, fetchName: () => 'headless-char-other' };
        };
        const openResult = await PrivateStore.open(switchedSession, PrivateStore.SELL);
        assert.strictEqual(openResult, false, 'PrivateStore.open must abort if session.actor changed during AfkTrade.stop');
        assert.strictEqual(openedWindow, false);
    } finally {
        AfkTradeService.findProjection = savedFindProjection;
        AfkTradeService.findOwnerProjection = savedFindOwnerProjection;
        AfkTradeService.stop = savedStop;
        AfkTradeService.sellToShop = savedSellToShop;
    }
})().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});

const dualPaperdoll = fakePaperdoll();
dualPaperdoll[7] = {};
dualPaperdoll[8] = {};
dualPaperdoll[14] = { id: 4000014, selfId: 999014 };
const dualUserInfo = ServerResponse.userInfo(fakeActor(dualPaperdoll));
for (const slot of [7, 14]) {
    assert.strictEqual(dualUserInfo.readInt32LE(userInfoEquipmentOffset + slot * 4), 4000014,
        `C4 UserInfo must put the two-hand weapon object id in weapon field ${slot}`);
    assert.strictEqual(dualUserInfo.readInt32LE(userInfoEquipmentOffset + (16 + slot) * 4), 999014,
        `C4 UserInfo must put the two-hand weapon display id in weapon field ${slot}`);
}
const dualCharInfo = ServerResponse.charInfo(fakeActor(dualPaperdoll));
const dualEquipment = charInfoEquipment(dualCharInfo);
assert.strictEqual(dualEquipment.weapon, 999014, 'C4 CharInfo should display slot 14 two-hand weapons in the weapon field');
assert.strictEqual(dualEquipment.twoHand, 999014, 'C4 CharInfo should display slot 14 two-hand weapons in the two-hand field');

const partyAll = ServerResponse.partySmallWindowAll(actor.fetchId(), 1, [actor]);
assert.strictEqual(partyAll[0], 0x4e);
assert.strictEqual(partyAll.readInt32LE(1), actor.fetchId(), 'C4 PartySmallWindowAll should include leader id');
assert.strictEqual(partyAll.readInt32LE(5), 1, 'C4 PartySmallWindowAll should include loot distribution');
assert.strictEqual(partyAll.readInt32LE(9), 1, 'C4 PartySmallWindowAll should include member count after leader and loot');
const partyMemberOffset = 13;
const partyNameEnd = findUtf16Terminator(partyAll, partyMemberOffset + 4);
const partyVitalsOffset = partyNameEnd + 2;
assert.strictEqual(partyAll.readInt32LE(partyVitalsOffset), actor.fetchCp(), 'C4 party member tuple should send CP before HP');
assert.strictEqual(partyAll.readInt32LE(partyVitalsOffset + 4), actor.fetchMaxCp(), 'C4 party member tuple should send max CP before HP');
assert.strictEqual(partyAll.readInt32LE(partyVitalsOffset + 8), actor.fetchHp(), 'C4 party member tuple should send HP after CP');

const partyUpdate = ServerResponse.partySmallWindowUpdate(actor);
assert.strictEqual(partyUpdate[0], 0x52);
const updateNameEnd = findUtf16Terminator(partyUpdate, 5);
const updateVitalsOffset = updateNameEnd + 2;
assert.strictEqual(partyUpdate.readInt32LE(updateVitalsOffset), actor.fetchCp(), 'C4 party update should send CP before HP');
assert.strictEqual(partyUpdate.readInt32LE(updateVitalsOffset + 8), actor.fetchHp(), 'C4 party update should send HP after CP');
assert.strictEqual(ServerResponse.partySmallWindowDeleteAll()[0], 0x50, 'C4 party delete all opcode should be 0x50');

const partyPositions = ServerResponse.partyMemberPosition([actor]);
assert.strictEqual(partyPositions[0], 0xa7, 'C4 PartyMemberPosition should use opcode 0xa7');
assert.strictEqual(partyPositions.readInt32LE(1), 1, 'PartyMemberPosition should include the full member count');
assert.strictEqual(partyPositions.readInt32LE(5), actor.fetchId(), 'PartyMemberPosition should include the member object id');
assert.strictEqual(partyPositions.readInt32LE(9), actor.fetchLocX(), 'PartyMemberPosition should include X');
assert.strictEqual(partyPositions.readInt32LE(13), actor.fetchLocY(), 'PartyMemberPosition should include Y');
assert.strictEqual(partyPositions.readInt32LE(17), actor.fetchLocZ(), 'PartyMemberPosition should include Z');

const partySpelled = ServerResponse.partySpelled(actor.fetchId(), [{ id: 1040, level: 2, duration: 120 }]);
assert.strictEqual(partySpelled[0], 0xee, 'C4 PartySpelled opcode should be 0xee');
assert.strictEqual(partySpelled.readInt32LE(1), 0, 'PartySpelled should mark normal party member effects');
assert.strictEqual(partySpelled.readInt32LE(5), actor.fetchId(), 'PartySpelled should include member object id');
assert.strictEqual(partySpelled.readInt32LE(9), 1, 'PartySpelled should include effect count');
assert.strictEqual(partySpelled.readInt32LE(13), 1040, 'PartySpelled should include effect skill id');
assert.strictEqual(partySpelled.readInt16LE(17), 2, 'PartySpelled should include effect level');
assert.strictEqual(partySpelled.readInt32LE(19), 120, 'PartySpelled should include remaining duration');

const summonSpelled = ServerResponse.partySpelled(actor.fetchId(), [{ id: 1040, level: 2, duration: 120 }], 1);
assert.strictEqual(summonSpelled.readInt32LE(1), 1, 'PartySpelled should mark summon effects for the pet/servitor panel');
assert.strictEqual(summonSpelled.readInt32LE(5), actor.fetchId(), 'summon PartySpelled should preserve the summon object id');

const oversizedNpcHtml = ServerResponse.npcHtml(actor.fetchId(), 'x'.repeat(8193));
assert.strictEqual(oversizedNpcHtml[0], 0x0f, 'C4 NpcHtmlMessage should retain its opcode when oversized input is rejected');
assert(oversizedNpcHtml.length < 300, 'oversized C4 HTML must be replaced with a short safe page instead of reaching the client');

const magicUse = ServerResponse.skillStarted(actor, actor.fetchId(), {
    fetchSelfId: () => 2047,
    fetchCalculatedHitTime: () => 0,
    fetchReuseTime: () => 0
});
assert.strictEqual(magicUse[0], 0x48, 'C4 MagicSkillUse opcode should be 0x48');
assert.strictEqual(magicUse.readInt32LE(9), 2047, 'MagicSkillUse should include shot skill id');
assert.strictEqual(magicUse.readInt32LE(37), 0, 'MagicSkillUse should write the final critical flag as a D');

const magicLaunched = ServerResponse.magicSkillLaunched(actor, {
    fetchSelfId: () => 1177,
    fetchLevel: () => 1
}, [{ fetchId: () => 3000001 }]);
assert.strictEqual(magicLaunched[0], 0x76, 'C4 MagicSkillLaunched opcode should be 0x76');
assert.strictEqual(magicLaunched.readInt32LE(1), actor.fetchId(), 'MagicSkillLaunched should include caster id');
assert.strictEqual(magicLaunched.readInt32LE(5), 1177, 'MagicSkillLaunched should include skill id');
assert.strictEqual(magicLaunched.readInt32LE(13), 1, 'MagicSkillLaunched should include target count');
assert.strictEqual(magicLaunched.readInt32LE(17), 3000001, 'MagicSkillLaunched should include target id');

const shopShot = fakeItem({ class1: 4, class2: 5, id: 500001, selfId: 1835, amount: 1, price: 7 });
const shopWand = fakeItem({ class1: 0, class2: 0, id: 500002, selfId: 6, amount: 1, price: 138, slot: 7, wearable: true });
const purchaseList = ServerResponse.purchaseList([shopShot, shopWand], 1000);
assert.strictEqual(purchaseList[0], 0x11, 'C4 BuyList opcode should be 0x11');
assert.strictEqual(purchaseList.readInt16LE(9), 2, 'BuyList should include item count');
assert.strictEqual(purchaseList.readInt32LE(29), 0, 'BuyList non-wearable rows should still include empty body part');
assert.strictEqual(purchaseList.readInt32LE(39), 7, 'BuyList non-wearable price should follow the full C4 item tuple');
assert.strictEqual(purchaseList.readInt32LE(49), 6, 'BuyList second row should not be shifted after a non-wearable item');
assert.strictEqual(purchaseList.readInt32LE(61), 2 ** 7, 'BuyList wearable body part should use the paperdoll bitmask');
assert.strictEqual(purchaseList.readInt32LE(71), 138, 'BuyList wearable price should follow body part/enchant fields');

const sellList = ServerResponse.sellList([{ item: shopShot, amount: 3, price: 10 }], 1000);
assert.strictEqual(sellList[0], 0x10, 'C4 SellList opcode should be 0x10');
assert.strictEqual(sellList.readInt32LE(21), 3, 'SellList should include sellable amount');
assert.strictEqual(sellList.readInt32LE(29), 0, 'SellList non-wearable rows should still include empty body part');
assert.strictEqual(sellList.readInt32LE(39), 10, 'SellList non-wearable price should follow the full C4 item tuple');

const attack = ServerResponse.attack(actor, 3000001, {
    damage: 123,
    flags: ServerResponse.attack.HITFLAG_USESS | 1
});
assert.strictEqual(attack[0], 0x05, 'C4 Attack opcode should be 0x05');
assert.strictEqual(attack.readInt32LE(1), actor.fetchId(), 'C4 Attack should include attacker id');
assert.strictEqual(attack.readInt32LE(5), 3000001, 'C4 Attack should include target id');
assert.strictEqual(attack.readInt32LE(9), 123, 'C4 Attack should include actual damage');
assert.strictEqual(attack[13], 0x11, 'C4 Attack should include soulshot flag and grade');
assert.strictEqual(attack.readInt32LE(14), actor.fetchLocX(), 'C4 Attack should include attacker X');
assert.strictEqual(attack.readInt16LE(26), 0, 'C4 Attack should send no extra hits for a single target');

const poleAttack = ServerResponse.attack(actor, 3000001, {
    damage: 123,
    flags: 1,
    additionalHits: [
        { targetId: 3000002, damage: 104, flags: 0 },
        { targetId: 3000003, damage: 90, flags: ServerResponse.attack.HITFLAG_CRIT }
    ]
});
assert.strictEqual(poleAttack.readInt16LE(26), 2, 'C4 Attack should serialize every polearm secondary hit');
assert.strictEqual(poleAttack.readInt32LE(28), 3000002, 'first polearm hit should include its target id');
assert.strictEqual(poleAttack.readInt32LE(32), 104, 'first polearm hit should include its reduced damage');
assert.strictEqual(poleAttack[36], 0, 'first polearm hit should include its own flags');
assert.strictEqual(poleAttack.readInt32LE(37), 3000003, 'second polearm hit should follow the native repeated hit tuple');
assert.strictEqual(poleAttack.readInt32LE(41), 90, 'second polearm hit should include its reduced damage');
assert.strictEqual(poleAttack[45], ServerResponse.attack.HITFLAG_CRIT, 'second polearm hit should preserve its own flags');

const npcInfo = ServerResponse.npcInfo(fakeNpc());
assert.strictEqual(npcInfo[0], 0x16);
assert.ok(npcInfo.length >= 208, 'C4 NpcInfo should include team/collision tail fields');

const deadNpc = fakeNpc();
deadNpc.fetchStateDead = () => 0;
deadNpc.state = { fetchDead: () => true };
const deadNpcInfo = ServerResponse.npcInfo(deadNpc);
const npcStateOffset = 1 + (18 * 4) + (4 * 8) + (3 * 4);
assert.strictEqual(deadNpcInfo[npcStateOffset + 3], 1, 'C4 NpcInfo must use the NPC state-machine dead flag instead of stale model state');

const deleteObject = ServerResponse.deleteOb(3000001);
assert.strictEqual(deleteObject[0], 0x12, 'C4 DeleteObject opcode should be 0x12');
assert.strictEqual(deleteObject.readInt32LE(1), 3000001, 'C4 DeleteObject should include object id');
assert.strictEqual(deleteObject.readInt32LE(5), 0, 'C4 DeleteObject should include the required zero c2 field');

const charSelectPaperdoll = fakePaperdoll();
const charSelectInfo = ServerResponse.charSelectInfo([{
    name: 'C4Tester',
    id: 2000001,
    username: 'tester',
    sex: 0,
    race: 0,
    classId: 10,
    locX: 1,
    locY: 2,
    locZ: 3,
    hp: 250,
    mp: 150,
    maxHp: 300,
    maxMp: 200,
    sp: 50,
    exp: 1000,
    level: 20,
    karma: 0,
    hair: 0,
    hairColor: 0,
    face: 0,
    paperdoll: charSelectPaperdoll,
    items: [{ id: charSelectPaperdoll[7].id, enchant: 9 }]
}]);
assert.strictEqual(charSelectInfo[0], 0x13);
assert.strictEqual(charSelectInfo[charSelectInfo.length - 11], 9, 'C4 CharSelectInfo should expose the active weapon enchant effect');

// M2B-1 Rust l2-c4-protocol wire parity & metadata checks against SendPacket reference.
{
    const SendPacket = invoke('Packet/Send');
    const PopulationConfig = invoke('GameServer/Bot/Population/PopulationConfig');

    // AuthServer responses: unsigned 0x80000000 session IDs + string IP octets.
    const refLoginSuccess = new SendPacket(0x03)
        .writeD(0x80000001).writeD(0x12345678).writeD(0).writeD(0)
        .writeD(0x03ea).writeD(0).writeD(0).writeD(0x02).fetchBuffer();
    assert.deepStrictEqual(AuthResponse.loginSuccess({ key1: 0x80000001, key2: 0x12345678 }), refLoginSuccess);

    const refServerList = new SendPacket(0x04)
        .writeC(1).writeC(0).writeC(1)
        .writeC('127').writeC('0').writeC('0').writeC('1')
        .writeD(7777).writeC(0).writeC(1).writeH(0).writeH(200)
        .writeC(1).writeD(0).writeC(0).fetchBuffer();
    assert.deepStrictEqual(
        AuthResponse.serverList({ id: 1, port: 7777, pvp: 1, maxOnline: 200 }, ['127', '0', '0', '1']),
        refServerList
    );

    const refGameSuccess = new SendPacket(0x07).writeD(0x80000005).writeD(99).fetchBuffer();
    assert.deepStrictEqual(AuthResponse.gameSuccess({ key1: 0x80000005, key2: 99 }), refGameSuccess);
    assert.deepStrictEqual(AuthResponse.loginFail(3), new SendPacket(0x01).writeD(3).fetchBuffer());
    assert.deepStrictEqual(AuthResponse.gameFail(1), new SendPacket(0x06).writeD(1).fetchBuffer());

    // ConsoleText with text, int, and skill params.
    const refConsole = new SendPacket(0x64)
        .writeD(1983).writeD(3)
        .writeD(0).writeS('Hero')
        .writeD(1).writeD(500)
        .writeD(4).writeD(1204).writeD(2).fetchBuffer();
    assert.deepStrictEqual(
        ServerResponse.consoleText(1983, [
            { kind: 0, value: 'Hero' },
            { kind: 1, value: 500 },
            { kind: 4, value: 1204, level: 2 }
        ]),
        refConsole
    );

    // StatusUpdate BigInt & negative clamping via wire_d_bounded.
    const refStatus = new SendPacket(0x0e)
        .writeD(2000001).writeD(3)
        .writeD(9).writeD(0xffffffff)
        .writeD(10).writeD(0)
        .writeD(11).writeD(250).fetchBuffer();
    assert.deepStrictEqual(
        ServerResponse.statusUpdate(2000001, [
            { id: 9, value: 5000000000n },
            { id: 10, value: -10 },
            { id: 11, value: 250.9 }
        ]),
        refStatus
    );

    // SignsSky strict equality on winner === 1 || winner === 2.
    assert.deepStrictEqual(ServerResponse.signsSky(1), new SendPacket(0xf8).writeH(257).fetchBuffer());
    assert.deepStrictEqual(ServerResponse.signsSky(2), new SendPacket(0xf8).writeH(258).fetchBuffer());
    assert.deepStrictEqual(ServerResponse.signsSky(1.5), new SendPacket(0xf8).fetchBuffer());

    // AddShortcut kind === 2 (skill with level) vs kind === 1 (item without level).
    assert.deepStrictEqual(
        ServerResponse.addShortcut({ kind: 2, slot: 3, id: 1204, level: 2, unknown: 1 }),
        new SendPacket(0x44).writeD(2).writeD(3).writeD(1204).writeD(2).writeD(1).fetchBuffer()
    );
    assert.deepStrictEqual(
        ServerResponse.addShortcut({ kind: 1, slot: 4, id: 5001, unknown: 1 }),
        new SendPacket(0x44).writeD(1).writeD(4).writeD(5001).writeD(1).fetchBuffer()
    );

    // Metadata preservation: __movingActor & __packetTrace.
    const origDiag = PopulationConfig.developerDiagnostics;
    PopulationConfig.developerDiagnostics = true;
    try {
        const actor = fakeActor();
        const movePkt = ServerResponse.moveToLocation(
            actor.fetchId(),
            { from: { locX: 1, locY: 2, locZ: 3 }, to: { locX: 10, locY: 20, locZ: 30 } },
            actor
        );
        assert.strictEqual(movePkt.__movingActor, actor);
        assert.strictEqual(movePkt.__packetTrace, 'actor=2000001:from=1,2,3:to=10,20,30');

        const stopPkt = ServerResponse.stopMove(actor.fetchId(), { locX: 10, locY: 20, locZ: 30, head: 500 });
        assert.strictEqual(stopPkt.__packetTrace, 'actor=2000001:at=10,20,30:head=500');

        const pawnPkt = ServerResponse.moveToPawn(actor, fakeNpc(), 40);
        assert.strictEqual(pawnPkt.__movingActor, actor);
    } finally {
        PopulationConfig.developerDiagnostics = origDiag;
    }

    // Defensive short-circuiting & BigInt wire-parity regression checks.
    const emptyBuy = ServerResponse.privateStoreListBuy(
        fakeActor(),
        [{ item: { fetchId: () => 1 }, amount: 1, price: 10 }],
        100
    );
    assert.strictEqual(emptyBuy[0], 0xb8);
    assert.strictEqual(emptyBuy.readInt32LE(9), 0, 'PrivateStoreListBuy must short-circuit corrupt rows before refPrice/bodyPart');

    const bigExpActor = fakeActor();
    bigExpActor.fetchExp = () => 4200000000n;
    bigExpActor.fetchIsActive = () => 1;
    const bigUserInfo = ServerResponse.userInfo(bigExpActor);
    assert.strictEqual(bigUserInfo[0], 0x04, 'UserInfo must accept BigInt fields without TypeError');
    const bigCharSel = ServerResponse.charSelected(bigExpActor);
    assert.strictEqual(bigCharSel[0], 0x15, 'CharSelected must accept BigInt fields without TypeError');

    const hugeEnchantItem = {
        fetchClass1: () => 0,
        fetchId: () => 500001,
        fetchSelfId: () => 1,
        fetchAmount: () => 1,
        fetchClass2: () => 0,
        fetchEquipped: () => 0,
        fetchSlot: () => 0,
        isWearable: () => false,
        fetchEnchantLevel: () => 10n ** 400n
    };
    const hugeItemsPkt = ServerResponse.itemsList([hugeEnchantItem], false);
    assert.strictEqual(hugeItemsPkt.readInt16LE(29), 32767, 'ItemsList must saturate huge BigInt enchant levels to 32767');
    const hugeWhPkt = ServerResponse.wareHouseWithdrawalList([hugeEnchantItem], 0, 1);
    assert.strictEqual(hugeWhPkt.readInt16LE(31), 32767, 'WareHouseWithdrawalList must saturate huge BigInt enchant levels to 32767');

    const nanEquipItem = { ...hugeEnchantItem, fetchEquipped: () => Number.NaN, fetchEnchantLevel: () => 0 };
    const petItemsPkt = ServerResponse.petItemList([nanEquipItem]);
    assert.strictEqual(petItemsPkt.readInt16LE(21), 0, 'PetItemList must encode NaN equipped flag as 0');

    // M2B-4 SevenSigns Status pages 2/3/4 and Siege Thrones 0x99/0xe1 wire parity vs SendPacket.
    const ssqStatus = require('../src/GameServer/Events/SevenSigns/Status');
    const SsqRules = require('../src/GameServer/Events/SevenSigns/Rules');
    const ssqState = {
        period: 1,
        cycle: 3,
        next: Date.now() + 86400000,
        players: {
            1: { side: 1, seal: 1, contribution: 100 },
            2: { side: 2, seal: 2, contribution: 200 }
        },
        records: { 0: { side: 2 } },
        owners: [0, 2, 1, 0],
        previousOwners: [0, 2, 2, 0],
        winner: 2,
        best: {
            '1-0': { score: 120, names: ['Alpha', 'Beta'] },
            '2-0': { score: 250, names: ['Gamma'] }
        }
    };
    const standings = SsqRules.standings(ssqState);
    const [, dusk, dawn] = standings.teams;
    const refPage2 = new SendPacket(0xf5).writeC(2).writeC(1).writeH(1).writeC(5);
    SsqRules.points.forEach((pts, i) => {
        refPage2.writeC(i + 1).writeD(pts);
        for (const side of [SsqRules.DUSK, SsqRules.DAWN]) {
            const rec = ssqState.best[side + '-' + i];
            refPage2.writeD(rec?.score || 0).writeC(rec?.names.length || 0);
            for (const nm of rec?.names || []) refPage2.writeS(nm);
        }
    });
    assert.deepStrictEqual(ssqStatus(ssqState, 1, 2), refPage2.fetchBuffer(), 'SSQStatus page 2 must match SendPacket byte-for-byte');

    const refPage3 = new SendPacket(0xf5).writeC(3).writeC(1).writeC(10).writeC(35).writeC(3);
    for (let i = 1; i <= 3; i += 1) refPage3.writeC(i).writeC(ssqState.owners[i]).writeC(dusk.percent[i]).writeC(dawn.percent[i]);
    assert.deepStrictEqual(ssqStatus(ssqState, 1, 3), refPage3.fetchBuffer(), 'SSQStatus page 3 must match SendPacket byte-for-byte');

    const refPage4 = new SendPacket(0xf5).writeC(4).writeC(1).writeC(standings.winner).writeC(3);
    for (let i = 1; i <= 3; i += 1) {
        const kept = ssqState.owners[i] === standings.winner;
        const msg = !standings.winner ? 1294 : standings.owners[i] === standings.winner ? (kept ? 1289 : 1290) : (kept ? 1291 : 1292);
        refPage4.writeC(i).writeC(standings.owners[i]).writeH(msg).writeH(0);
    }
    assert.deepStrictEqual(ssqStatus(ssqState, 1, 4), refPage4.fetchBuffer(), 'SSQStatus page 4 must match SendPacket byte-for-byte');

    const Thrones = require('../src/GameServer/Siege/Thrones');
    const fakeWorld = { npc: { nextId: 900001 } };
    const throneObjId = Thrones.add(fakeWorld, [20220010, 100, 200, 0]);
    const seatedActor = {
        fetchId: () => 2000001,
        fetchLocX: () => 100,
        fetchLocY: () => 200,
        fetchLocZ: () => 0,
        castleChair: throneObjId,
        state: { fetchSeated: () => true },
        isDead: () => false
    };
    const sentThronePackets = [];
    const throneSession = {
        accountId: 'headless-account-throne',
        dataSendToMe: (pkt) => sentThronePackets.push(pkt)
    };
    Thrones.sync(throneSession, seatedActor, true);
    assert.strictEqual(sentThronePackets.length, 1, 'Thrones.sync must send 0x99 StaticObject packet');
    assert.deepStrictEqual(
        sentThronePackets[0],
        new SendPacket(0x99).writeD(20220010).writeD(throneObjId).fetchBuffer(),
        'Thrones.sync 0x99 must match SendPacket byte-for-byte'
    );
    const chairPkt = Thrones.chairPacket(seatedActor);
    assert.deepStrictEqual(chairPkt, new SendPacket(0xe1).writeD(2000001).writeD(20220010).fetchBuffer(), 'Thrones chairPacket 0xe1 must match SendPacket');
    Thrones.remove(throneObjId, { user: { sessions: [] } });
}

console.log('C4 protocol packet checks passed');
