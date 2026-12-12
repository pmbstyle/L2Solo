const assert = require('node:assert/strict');
require('../src/Global');

const Actor = invoke('GameServer/Actor/Actor');
const DataCache = invoke('GameServer/DataCache');
const Generics = invoke(path.actor);
const EffectStats = invoke('GameServer/Effects/EffectStats');
const Item = invoke('GameServer/Item/Item');
const Request = invoke('GameServer/Network/Request');
const Database = invoke('Database');

DataCache.init();
let nextItemId = 5100000;

function createSession() {
    const session = {
        packets: [],
        observers: [],
        dataSendToMe(packet) { this.packets.push(packet); },
        dataSendToOthers(packet) { this.observers.push(packet); },
        dataSendToMeAndOthers(packet) {
            this.dataSendToMe(packet);
            this.dataSendToOthers(packet);
        }
    };
    session.actor = new Actor(session, {
        ...utils.crushOb(DataCache.classTemplates.find((row) => row.classId === 1)),
        id: 9201,
        name: 'headless_char1',
        username: 'headless_1',
        classId: 1,
        level: 40,
        exp: DataCache.experience[39],
        sp: 0,
        hp: 300,
        mp: 150,
        sex: 0,
        locX: 0,
        locY: 0,
        locZ: 0,
        head: 0,
        face: 0,
        hair: 0,
        hairColor: 0,
        title: '',
        karma: 0,
        pk: 0,
        pvp: 0,
        isGM: 0,
        items: [],
        paperdoll: Array.from({ length: 16 }, () => ({}))
    });
    Generics.calculateStats(session, session.actor);
    return session;
}

function addItem(session, selfId, equipped = false) {
    const backpack = session.actor.backpack;
    const template = DataCache.items.find((row) => row.selfId === selfId);
    assert(template, `item ${selfId} exists in the datapack`);
    const item = new Item(nextItemId++, {
        ...utils.crushOb(template),
        amount: 1,
        equipped
    });
    backpack.items.push(item);
    Item.bindInventory(backpack);
    if (equipped) {
        backpack.equipPaperdoll(item.fetchSlot(), item.fetchId(), selfId);
    }
    return item;
}

function useItemPacket(objectId) {
    const packet = Buffer.alloc(5);
    packet[0] = 0x14;
    packet.writeInt32LE(objectId, 1);
    return packet;
}

function equipmentOffset(packet) {
    let offset = 21;
    while (packet.readUInt16LE(offset)) offset += 2;
    return offset + 2 + 19 * 4;
}

function userInfoPaperdoll(session, slot) {
    const packet = session.packets.findLast((entry) => entry[0] === 0x04);
    assert(packet, 'owner receives a refreshed UserInfo packet');
    const base = equipmentOffset(packet);
    return {
        objectId: packet.readInt32LE(base + slot * 4),
        selfId: packet.readInt32LE(base + (slot + 16) * 4)
    };
}

function itemsListEntry(session, objectId) {
    const packet = session.packets.findLast((entry) => entry[0] === 0x1b);
    assert(packet, 'owner receives a refreshed ItemsList packet');
    const count = packet.readUInt16LE(3);
    for (let index = 0; index < count; index += 1) {
        const offset = 5 + index * 28;
        if (packet.readInt32LE(offset + 2) === objectId) {
            return {
                id: packet.readInt32LE(offset + 2),
                selfId: packet.readInt32LE(offset + 6),
                equipped: packet.readUInt16LE(offset + 18),
                bodyPart: packet.readInt32LE(offset + 20)
            };
        }
    }
    return null;
}

function systemMessageIds(session) {
    return session.packets
        .filter((entry) => entry[0] === 0x64)
        .map((entry) => entry.readInt32LE(1));
}

function paperdollOccurrences(backpack, objectId) {
    return Object.keys(backpack.paperdoll)
        .filter((key) => /^\d+$/.test(key) && backpack.paperdoll[key]?.id === objectId)
        .map(Number)
        .sort((a, b) => a - b);
}

const originalUpdateItemEquipState = Database.updateItemEquipState;
const equipWrites = [];
Database.updateItemEquipState = (...args) => {
    equipWrites.push(args);
    return Promise.resolve();
};

try {
    // 1. UseItem (0x14) on an already-equipped ring in rfinger (4) with empty lfinger (5)
    // must unequip it rather than duplicating its objectId into both paperdoll slots.
    {
        const session = createSession();
        const { actor } = session;
        const { backpack } = actor;
        const bareMDef = actor.fetchCollectiveMDef();
        const ring = addItem(session, 875); // Ring of Knowledge (mDef 9, slot 4)

        equipWrites.length = 0;
        session.packets.length = 0;
        Request.useItem(session, useItemPacket(ring.fetchId()));

        assert.equal(ring.fetchEquipped(), true);
        assert.equal(ring.fetchSlot(), 4);
        assert.deepEqual(paperdollOccurrences(backpack, ring.fetchId()), [4]);
        assert.deepEqual(userInfoPaperdoll(session, 4), { objectId: ring.fetchId(), selfId: 875 });
        assert.deepEqual(userInfoPaperdoll(session, 5), { objectId: 0, selfId: 0 });
        assert.deepEqual(itemsListEntry(session, ring.fetchId()), {
            id: ring.fetchId(),
            selfId: 875,
            equipped: 1,
            bodyPart: 2 ** 4
        });
        assert(actor.fetchCollectiveMDef() > bareMDef, 'equipping Ring of Knowledge raises M.Def');
        assert.deepEqual(equipWrites.at(-1), [9201, ring.fetchId(), true, 4]);

        equipWrites.length = 0;
        session.packets.length = 0;
        Request.useItem(session, useItemPacket(ring.fetchId()));

        assert.equal(ring.fetchEquipped(), false, 'UseItem on an already-equipped ring unequips it');
        assert.deepEqual(paperdollOccurrences(backpack, ring.fetchId()), []);
        assert.equal(backpack.fetchPaperdollId(4), undefined, 'rfinger is cleared');
        assert.equal(backpack.fetchPaperdollId(5), undefined, 'lfinger remains empty');
        assert.deepEqual(userInfoPaperdoll(session, 4), { objectId: 0, selfId: 0 });
        assert.deepEqual(userInfoPaperdoll(session, 5), { objectId: 0, selfId: 0 });
        assert.deepEqual(itemsListEntry(session, ring.fetchId()), {
            id: ring.fetchId(),
            selfId: 875,
            equipped: 0,
            bodyPart: 2 ** 4
        });
        assert.equal(actor.fetchCollectiveMDef(), bareMDef, 'unequipping restores exact bare M.Def');
        assert.deepEqual(equipWrites, [[9201, ring.fetchId(), false, 0]]);
        assert.deepEqual(systemMessageIds(session), [417], 'only the unequipped system message is sent');
    }

    // 2. Full ring lifecycle: Ring A -> rfinger (4), Ring B -> lfinger (5),
    // Ring C -> replaces rfinger (4), unequip Ring B -> leaves Ring C in rfinger,
    // plus unequipping from secondary slot (lfinger=5) while primary (rfinger=4) is empty.
    {
        const session = createSession();
        const { actor } = session;
        const { backpack } = actor;
        const bareMDef = actor.fetchCollectiveMDef();
        const ringA = addItem(session, 875); // Ring of Knowledge (mDef 9)
        const ringB = addItem(session, 881); // Elven Ring (mDef 22)
        const ringC = addItem(session, 883); // Aquastone Ring (mDef 26)

        Request.useItem(session, useItemPacket(ringA.fetchId()));
        const mDefA = actor.fetchCollectiveMDef();
        assert.equal(ringA.fetchSlot(), 4);
        assert.deepEqual(userInfoPaperdoll(session, 4), { objectId: ringA.fetchId(), selfId: 875 });
        assert.deepEqual(userInfoPaperdoll(session, 5), { objectId: 0, selfId: 0 });

        equipWrites.length = 0;
        Request.useItem(session, useItemPacket(ringB.fetchId()));
        const mDefAB = actor.fetchCollectiveMDef();
        assert(mDefAB > mDefA, 'equipping second ring into lfinger raises M.Def further');
        assert.equal(ringA.fetchEquipped(), true);
        assert.equal(ringA.fetchSlot(), 4);
        assert.equal(ringB.fetchEquipped(), true);
        assert.equal(ringB.fetchSlot(), 5);
        assert.deepEqual(userInfoPaperdoll(session, 4), { objectId: ringA.fetchId(), selfId: 875 });
        assert.deepEqual(userInfoPaperdoll(session, 5), { objectId: ringB.fetchId(), selfId: 881 });
        assert.deepEqual(itemsListEntry(session, ringB.fetchId()), {
            id: ringB.fetchId(),
            selfId: 881,
            equipped: 1,
            bodyPart: 2 ** 5
        });
        assert.deepEqual(equipWrites, [[9201, ringB.fetchId(), true, 5]]);

        equipWrites.length = 0;
        Request.useItem(session, useItemPacket(ringC.fetchId()));
        assert.equal(ringA.fetchEquipped(), false, 'third ring unequips primary slot Ring A');
        assert.equal(ringB.fetchEquipped(), true, 'third ring preserves secondary slot Ring B');
        assert.equal(ringB.fetchSlot(), 5);
        assert.equal(ringC.fetchEquipped(), true);
        assert.equal(ringC.fetchSlot(), 4);
        assert.deepEqual(userInfoPaperdoll(session, 4), { objectId: ringC.fetchId(), selfId: 883 });
        assert.deepEqual(userInfoPaperdoll(session, 5), { objectId: ringB.fetchId(), selfId: 881 });
        assert.deepEqual(equipWrites, [
            [9201, ringA.fetchId(), false, 0],
            [9201, ringC.fetchId(), true, 4]
        ]);
        assert(actor.fetchCollectiveMDef() > mDefAB, 'replacing Ring A with stronger Ring C raises M.Def');

        // Unequip Ring B via UseItem -> leaves Ring C in rfinger.
        equipWrites.length = 0;
        Request.useItem(session, useItemPacket(ringB.fetchId()));
        assert.equal(ringB.fetchEquipped(), false);
        assert.equal(ringC.fetchEquipped(), true);
        assert.equal(ringC.fetchSlot(), 4);
        assert.deepEqual(userInfoPaperdoll(session, 4), { objectId: ringC.fetchId(), selfId: 883 });
        assert.deepEqual(userInfoPaperdoll(session, 5), { objectId: 0, selfId: 0 });
        assert.deepEqual(equipWrites, [[9201, ringB.fetchId(), false, 0]]);

        // Re-equip Ring B (goes to lfinger), then unequip Ring C so ONLY lfinger is occupied,
        // then UseItem(ringB) must unequip cleanly instead of copying to rfinger!
        Request.useItem(session, useItemPacket(ringB.fetchId()));
        assert.equal(ringB.fetchSlot(), 5);
        Request.useItem(session, useItemPacket(ringC.fetchId()));
        assert.equal(ringC.fetchEquipped(), false);
        assert.equal(backpack.fetchPaperdollId(4), undefined);
        assert.equal(backpack.fetchPaperdollId(5), ringB.fetchId());

        equipWrites.length = 0;
        Request.useItem(session, useItemPacket(ringB.fetchId()));
        assert.equal(ringB.fetchEquipped(), false, 'UseItem on secondary-slot ring with empty primary unequips cleanly');
        assert.deepEqual(paperdollOccurrences(backpack, ringB.fetchId()), []);
        assert.deepEqual(userInfoPaperdoll(session, 4), { objectId: 0, selfId: 0 });
        assert.deepEqual(userInfoPaperdoll(session, 5), { objectId: 0, selfId: 0 });
        assert.equal(actor.fetchCollectiveMDef(), bareMDef);
        assert.deepEqual(equipWrites, [[9201, ringB.fetchId(), false, 0]]);

        // Re-equipping Ring B after unequipping from lfinger resets to canonical rfinger (4).
        Request.useItem(session, useItemPacket(ringB.fetchId()));
        assert.equal(ringB.fetchEquipped(), true);
        assert.equal(ringB.fetchSlot(), 4);
        assert.deepEqual(userInfoPaperdoll(session, 4), { objectId: ringB.fetchId(), selfId: 881 });
        assert.deepEqual(userInfoPaperdoll(session, 5), { objectId: 0, selfId: 0 });
    }

    // 3. Two distinct rings with the SAME selfId can occupy both slots simultaneously
    // and unequip independently via UseItem.
    {
        const session = createSession();
        const { backpack } = session.actor;
        const first = addItem(session, 875);
        const second = addItem(session, 875);

        Request.useItem(session, useItemPacket(first.fetchId()));
        Request.useItem(session, useItemPacket(second.fetchId()));
        assert.equal(first.fetchSlot(), 4);
        assert.equal(second.fetchSlot(), 5);
        assert.deepEqual(userInfoPaperdoll(session, 4), { objectId: first.fetchId(), selfId: 875 });
        assert.deepEqual(userInfoPaperdoll(session, 5), { objectId: second.fetchId(), selfId: 875 });

        Request.useItem(session, useItemPacket(first.fetchId()));
        assert.equal(first.fetchEquipped(), false);
        assert.equal(second.fetchEquipped(), true);
        assert.equal(backpack.fetchPaperdollId(4), undefined);
        assert.equal(backpack.fetchPaperdollId(5), second.fetchId());
    }

    // 4. Full earring lifecycle: rear (1) / lear (2), including primary-only UseItem unequip,
    // secondary-only UseItem unequip, and 3-earring rotation.
    {
        const session = createSession();
        const { actor } = session;
        const { backpack } = actor;
        const bareMDef = actor.fetchCollectiveMDef();
        const earA = addItem(session, 845); // Cat's Eye Earring (mDef 19, slot 1)
        const earB = addItem(session, 849); // Tiger's Eye Earring (mDef 30, slot 1)
        const earC = addItem(session, 852); // Moonstone Earring (mDef 39, slot 1)

        // Equip Earring A -> rear (1), then UseItem(earA) with empty lear (2) -> unequip cleanly.
        Request.useItem(session, useItemPacket(earA.fetchId()));
        assert.equal(earA.fetchEquipped(), true);
        assert.equal(earA.fetchSlot(), 1);
        assert.deepEqual(userInfoPaperdoll(session, 1), { objectId: earA.fetchId(), selfId: 845 });
        assert.deepEqual(userInfoPaperdoll(session, 2), { objectId: 0, selfId: 0 });
        assert(actor.fetchCollectiveMDef() > bareMDef);

        equipWrites.length = 0;
        Request.useItem(session, useItemPacket(earA.fetchId()));
        assert.equal(earA.fetchEquipped(), false, 'UseItem on an already-equipped earring unequips it');
        assert.deepEqual(paperdollOccurrences(backpack, earA.fetchId()), []);
        assert.deepEqual(userInfoPaperdoll(session, 1), { objectId: 0, selfId: 0 });
        assert.deepEqual(userInfoPaperdoll(session, 2), { objectId: 0, selfId: 0 });
        assert.equal(actor.fetchCollectiveMDef(), bareMDef);
        assert.deepEqual(equipWrites, [[9201, earA.fetchId(), false, 0]]);

        // Full 3-earring lifecycle: A -> rear (1), B -> lear (2), C -> replaces rear (1).
        Request.useItem(session, useItemPacket(earA.fetchId()));
        Request.useItem(session, useItemPacket(earB.fetchId()));
        assert.equal(earA.fetchSlot(), 1);
        assert.equal(earB.fetchSlot(), 2);
        assert.deepEqual(userInfoPaperdoll(session, 1), { objectId: earA.fetchId(), selfId: 845 });
        assert.deepEqual(userInfoPaperdoll(session, 2), { objectId: earB.fetchId(), selfId: 849 });

        equipWrites.length = 0;
        Request.useItem(session, useItemPacket(earC.fetchId()));
        assert.equal(earA.fetchEquipped(), false, 'third earring unequips primary slot Earring A');
        assert.equal(earB.fetchEquipped(), true, 'third earring preserves secondary slot Earring B');
        assert.equal(earB.fetchSlot(), 2);
        assert.equal(earC.fetchEquipped(), true);
        assert.equal(earC.fetchSlot(), 1);
        assert.deepEqual(userInfoPaperdoll(session, 1), { objectId: earC.fetchId(), selfId: 852 });
        assert.deepEqual(userInfoPaperdoll(session, 2), { objectId: earB.fetchId(), selfId: 849 });
        assert.deepEqual(equipWrites, [
            [9201, earA.fetchId(), false, 0],
            [9201, earC.fetchId(), true, 1]
        ]);

        // Unequip Earring C so ONLY lear (2) holds Earring B, then UseItem(earB) unequips cleanly.
        Request.useItem(session, useItemPacket(earC.fetchId()));
        assert.equal(backpack.fetchPaperdollId(1), undefined);
        assert.equal(backpack.fetchPaperdollId(2), earB.fetchId());

        equipWrites.length = 0;
        Request.useItem(session, useItemPacket(earB.fetchId()));
        assert.equal(earB.fetchEquipped(), false, 'UseItem on secondary-slot earring with empty primary unequips cleanly');
        assert.deepEqual(paperdollOccurrences(backpack, earB.fetchId()), []);
        assert.deepEqual(userInfoPaperdoll(session, 1), { objectId: 0, selfId: 0 });
        assert.deepEqual(userInfoPaperdoll(session, 2), { objectId: 0, selfId: 0 });
        assert.equal(actor.fetchCollectiveMDef(), bareMDef);
        assert.deepEqual(equipWrites, [[9201, earB.fetchId(), false, 0]]);
    }

    // 5. Direct equipGear() on already-equipped rings/earrings/full-body armor never duplicates
    // objectId into two paperdoll slots or double-applies stats.
    {
        const session = createSession();
        const { actor } = session;
        const { backpack } = actor;
        const ring = addItem(session, 875);
        const ear = addItem(session, 845);
        const fullBody = addItem(session, 356);

        backpack.equipGear(session, ring);
        const mDefWithRing = actor.fetchCollectiveMDef();
        equipWrites.length = 0;
        session.packets.length = 0;
        backpack.equipGear(session, ring);

        assert.equal(ring.fetchEquipped(), true);
        assert.equal(ring.fetchSlot(), 4);
        assert.deepEqual(paperdollOccurrences(backpack, ring.fetchId()), [4],
            'direct equipGear on an equipped primary ring must not duplicate it into lfinger');
        assert.equal(backpack.fetchPaperdollId(5), undefined);
        assert.equal(actor.fetchCollectiveMDef(), mDefWithRing);
        assert.deepEqual(equipWrites, [], 'idempotent direct equipGear avoids redundant DB writes');
        assert.deepEqual(systemMessageIds(session), [], 'idempotent direct equipGear avoids duplicate system messages');

        // Direct equipGear after caller mutates the equipped ring's slot moves it cleanly
        // without leaving a ghost, without spurious self-unequip messages, and with a single DB write.
        equipWrites.length = 0;
        session.packets.length = 0;
        ring.setSlot(5);
        backpack.equipGear(session, ring);
        assert.deepEqual(paperdollOccurrences(backpack, ring.fetchId()), [5],
            'moving an already-equipped ring via direct equipGear clears its previous paperdoll slot');
        assert.equal(backpack.fetchPaperdollId(4), undefined);
        assert.equal(actor.fetchCollectiveMDef(), mDefWithRing);
        assert.deepEqual(equipWrites, [[9201, ring.fetchId(), true, 5]],
            'moving an equipped ring writes only the new equipped slot');
        assert.deepEqual(systemMessageIds(session), [49],
            'moving an equipped ring does not emit a spurious unequip message for itself');

        // Repeat direct equipGear while in secondary slot (lfinger=5) with primary (rfinger=4) empty.
        backpack.equipGear(session, ring);
        assert.deepEqual(paperdollOccurrences(backpack, ring.fetchId()), [5]);
        assert.equal(backpack.fetchPaperdollId(4), undefined);

        // Moving an already-equipped ring onto an OCCUPIED opposite slot replaces the occupant
        // instead of bouncing back to its vacated slot.
        const secondRing = addItem(session, 881);
        backpack.equipGear(session, secondRing);
        assert.equal(secondRing.fetchSlot(), 4);
        assert.equal(ring.fetchSlot(), 5);
        equipWrites.length = 0;
        session.packets.length = 0;
        secondRing.setSlot(5);
        backpack.equipGear(session, secondRing);
        assert.equal(secondRing.fetchEquipped(), true);
        assert.equal(secondRing.fetchSlot(), 5, 'moved ring lands in the requested occupied slot without bouncing back');
        assert.equal(ring.fetchEquipped(), false, 'previous occupant of the target slot is cleanly unequipped');
        assert.deepEqual(paperdollOccurrences(backpack, secondRing.fetchId()), [5]);
        assert.deepEqual(paperdollOccurrences(backpack, ring.fetchId()), []);
        assert.equal(backpack.fetchPaperdollId(4), undefined);
        assert.deepEqual(equipWrites, [
            [9201, ring.fetchId(), false, 0],
            [9201, secondRing.fetchId(), true, 5]
        ]);
        assert.deepEqual(systemMessageIds(session), [417, 49]);
        Request.useItem(session, useItemPacket(secondRing.fetchId()));
        backpack.equipGear(session, ring);
        ring.setSlot(5);
        backpack.equipGear(session, ring);

        // Same direct equipGear protection for earrings (primary & secondary).
        backpack.equipGear(session, ear);
        const mDefWithEar = actor.fetchCollectiveMDef();
        backpack.equipGear(session, ear);
        assert.deepEqual(paperdollOccurrences(backpack, ear.fetchId()), [1],
            'direct equipGear on an equipped primary earring must not duplicate it into lear');
        assert.equal(backpack.fetchPaperdollId(2), undefined);
        assert.equal(actor.fetchCollectiveMDef(), mDefWithEar);

        equipWrites.length = 0;
        session.packets.length = 0;
        ear.setSlot(2);
        backpack.equipGear(session, ear);
        assert.deepEqual(paperdollOccurrences(backpack, ear.fetchId()), [2]);
        assert.equal(backpack.fetchPaperdollId(1), undefined);
        assert.deepEqual(equipWrites, [[9201, ear.fetchId(), true, 2]]);
        assert.deepEqual(systemMessageIds(session), [49]);
        backpack.equipGear(session, ear);
        assert.deepEqual(paperdollOccurrences(backpack, ear.fetchId()), [2]);

        // Full-body armor preserves its chest alias (10) + internal slot (15) on direct re-equip,
        // and repairs a missing chest alias without a spurious self-unequip.
        backpack.equipGear(session, fullBody);
        assert.deepEqual(paperdollOccurrences(backpack, fullBody.fetchId()), [10, 15]);
        equipWrites.length = 0;
        backpack.equipGear(session, fullBody);
        assert.deepEqual(paperdollOccurrences(backpack, fullBody.fetchId()), [10, 15]);
        assert.deepEqual(equipWrites, []);

        backpack.paperdoll[10] = {};
        equipWrites.length = 0;
        session.packets.length = 0;
        backpack.equipGear(session, fullBody);
        assert.deepEqual(paperdollOccurrences(backpack, fullBody.fetchId()), [10, 15]);
        assert.deepEqual(equipWrites, [[9201, fullBody.fetchId(), true, 15]]);
        assert.deepEqual(systemMessageIds(session), [49]);

        // Pre-corrupted duplicate paperdoll recovery: equipGear strips the stale slot,
        // UseItem clears every slot referencing the item, and clearing a corrupted slot 15
        // entry must not wipe an unrelated chest item in slot 10.
        backpack.equipPaperdoll(4, ring.fetchId(), ring.fetchSelfId());
        assert.deepEqual(paperdollOccurrences(backpack, ring.fetchId()), [4, 5]);
        backpack.equipGear(session, ring);
        assert.deepEqual(paperdollOccurrences(backpack, ring.fetchId()), [5],
            'direct equipGear strips stale duplicate paperdoll entries');

        const separateChest = addItem(session, 1146);
        Request.useItem(session, useItemPacket(separateChest.fetchId()));
        assert.equal(backpack.fetchPaperdollId(10), separateChest.fetchId());
        backpack.paperdoll[15] = { id: ring.fetchId(), selfId: ring.fetchSelfId() };
        backpack.equipPaperdoll(4, ring.fetchId(), ring.fetchSelfId());
        Request.useItem(session, useItemPacket(ring.fetchId()));
        assert.equal(ring.fetchEquipped(), false);
        assert.deepEqual(paperdollOccurrences(backpack, ring.fetchId()), [],
            'UseItem unequip clears any stale duplicate paperdoll entries too');
        assert.equal(backpack.fetchPaperdollId(10), separateChest.fetchId(),
            'clearing a corrupted slot-15 reference does not wipe an unrelated chest in slot 10');
    }

    // 6. UseItem on already-equipped non-paired gear (weapon, duals, full-body, hair, underwear,
    // boss jewel passive skills), dead guard, and paired-ring deletion preserving the opposite slot.
    {
        const session = createSession();
        const { actor } = session;
        const { backpack } = actor;
        const barePAtk = actor.fetchCollectivePAtk();
        const sword = addItem(session, 1);
        const duals = addItem(session, 6580);
        const fullBody = addItem(session, 356);
        const santaHat = addItem(session, 7836); // slot 16 (hair)
        const underwear = addItem(session, 55); // slot 0 (underwear)
        const queenAnt = addItem(session, 6660); // Ring of Queen Ant (passive skill 3562, pCritDamageMul 1.15)

        Request.useItem(session, useItemPacket(sword.fetchId()));
        assert.equal(sword.fetchEquipped(), true);
        assert(actor.fetchCollectivePAtk() > barePAtk);
        Request.useItem(session, useItemPacket(sword.fetchId()));
        assert.equal(sword.fetchEquipped(), false);
        assert.deepEqual(userInfoPaperdoll(session, 7), { objectId: 0, selfId: 0 });
        assert.equal(actor.fetchCollectivePAtk(), barePAtk);

        Request.useItem(session, useItemPacket(duals.fetchId()));
        assert.equal(duals.fetchEquipped(), true);
        assert.deepEqual(userInfoPaperdoll(session, 7), { objectId: duals.fetchId(), selfId: 6580 });
        assert.deepEqual(userInfoPaperdoll(session, 14), { objectId: duals.fetchId(), selfId: 6580 });
        Request.useItem(session, useItemPacket(duals.fetchId()));
        assert.equal(duals.fetchEquipped(), false);
        assert.deepEqual(userInfoPaperdoll(session, 7), { objectId: 0, selfId: 0 });
        assert.deepEqual(userInfoPaperdoll(session, 14), { objectId: 0, selfId: 0 });

        Request.useItem(session, useItemPacket(fullBody.fetchId()));
        assert.equal(fullBody.fetchEquipped(), true);
        assert.equal(backpack.fetchPaperdollId(10), fullBody.fetchId());
        assert.equal(backpack.fetchPaperdollId(15), fullBody.fetchId());
        Request.useItem(session, useItemPacket(fullBody.fetchId()));
        assert.equal(fullBody.fetchEquipped(), false);
        assert.equal(backpack.fetchPaperdollId(10), undefined);
        assert.equal(backpack.fetchPaperdollId(15), undefined);
        assert.deepEqual(userInfoPaperdoll(session, 10), { objectId: 0, selfId: 0 });

        Request.useItem(session, useItemPacket(santaHat.fetchId()));
        assert.equal(santaHat.fetchEquipped(), true);
        assert.equal(backpack.fetchPaperdollId(16), santaHat.fetchId());
        assert.deepEqual(userInfoPaperdoll(session, 15), { objectId: santaHat.fetchId(), selfId: 7836 });
        Request.useItem(session, useItemPacket(santaHat.fetchId()));
        assert.equal(santaHat.fetchEquipped(), false);
        assert.equal(backpack.fetchPaperdollId(16), undefined);
        assert.deepEqual(userInfoPaperdoll(session, 15), { objectId: 0, selfId: 0 });

        Request.useItem(session, useItemPacket(underwear.fetchId()));
        assert.equal(underwear.fetchEquipped(), true);
        assert.equal(backpack.fetchPaperdollId(0), underwear.fetchId());
        assert.deepEqual(userInfoPaperdoll(session, 0), { objectId: underwear.fetchId(), selfId: 55 });
        Request.useItem(session, useItemPacket(underwear.fetchId()));
        assert.equal(underwear.fetchEquipped(), false);
        assert.equal(backpack.fetchPaperdollId(0), undefined);
        assert.deepEqual(userInfoPaperdoll(session, 0), { objectId: 0, selfId: 0 });

        Request.useItem(session, useItemPacket(queenAnt.fetchId()));
        assert.equal(queenAnt.fetchEquipped(), true);
        assert.equal(EffectStats.multiplier(actor, 'pCritDamageMul'), 1.15);
        Request.useItem(session, useItemPacket(queenAnt.fetchId()));
        assert.equal(queenAnt.fetchEquipped(), false);
        assert.equal(EffectStats.multiplier(actor, 'pCritDamageMul'), 1);
        assert.deepEqual(paperdollOccurrences(backpack, queenAnt.fetchId()), []);

        // Deleting an equipped ring clears only its own slot and keeps the paired ring worn.
        const pairedRingA = addItem(session, 875);
        const pairedRingB = addItem(session, 881);
        Request.useItem(session, useItemPacket(pairedRingA.fetchId()));
        Request.useItem(session, useItemPacket(pairedRingB.fetchId()));
        assert.equal(pairedRingA.fetchSlot(), 4);
        assert.equal(pairedRingB.fetchSlot(), 5);
        session.persistenceMode = 'ephemeral';
        assert.equal(backpack.deleteItem(session, pairedRingA.fetchId(), 1), true);
        assert.equal(backpack.fetchPaperdollId(4), undefined);
        assert.equal(backpack.fetchPaperdollId(5), pairedRingB.fetchId());
        assert.equal(pairedRingB.fetchEquipped(), true);
        Request.useItem(session, useItemPacket(pairedRingB.fetchId()));
        assert.equal(pairedRingB.fetchEquipped(), false);

        // While dead, UseItem must neither unequip nor duplicate an equipped ring.
        Request.useItem(session, useItemPacket(queenAnt.fetchId()));
        actor.state.setDead(true);
        Request.useItem(session, useItemPacket(queenAnt.fetchId()));
        assert.equal(queenAnt.fetchEquipped(), true);
        assert.deepEqual(paperdollOccurrences(backpack, queenAnt.fetchId()), [4]);
    }

    console.log('Paired-slot equipment UseItem and equipGear checks passed');
} finally {
    Database.updateItemEquipState = originalUpdateItemEquipState;
}
