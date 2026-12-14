const assert = require("assert");

require("../src/Global");

const Actor = invoke("GameServer/Actor/Actor");
const DataCache = invoke("GameServer/DataCache");
const Database = invoke("Database");
const QuestList = invoke('GameServer/Network/Response').questList;
const QuestService = invoke("GameServer/Quest/QuestService");
const QuestStep = invoke("GameServer/Quest/QuestStep");
const Session = invoke("GameServer/Session");
const World = invoke("GameServer/World/World");

assert.deepStrictEqual(
  QuestService.quests().slice(0, 72).map((quest) => quest.id),
  [
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 34, 36, 42, 43, 44, 45, 46, 47, 48, 49, 101, 102, 103,
    104, 105, 106, 107, 108, 151, 152, 153, 154, 155, 156, 157, 158, 159, 160,
    161, 162, 163, 164, 165, 166, 167, 168, 169, 170, 350,
    401, 402, 403, 404, 405, 406, 407, 408, 409, 410, 411, 412, 413, 414, 415,
    416, 417, 418, 419, 420, 421, 501, 503,
  ],
  "early C4 quests register in deterministic order",
);
assert.deepStrictEqual(
  QuestService.quests().slice(72).map(quest => quest.id).sort((a, b) => a - b),
  [211, 212, 213, 214, 215, 216, 217, 218, 219, 220, 221, 222, 223, 224, 225, 226, 227, 228, 229, 230, 231, 232, 233, 257, 258, 259, 260, 261, 262, 263, 264, 265, 266, 267, 271, 272, 273, 274, 275, 276, 277, 291, 292, 293, 294, 295, 296, 297, 298, 303, 306, 313, 316, 317, 319, 320, 324, 325, 326, 327, 328, 330, 333, 334, 340, 341, 347, 362, 363, 364, 369, 370, 378, 379, 380, 385, 422, 634, 635, 1001, 1002, 1003, 1004, 1005, 1006, 1007, 1008, 1009, 1010, 1011, 1012, 1013],
  "the remaining quest registrations follow the early C4 quests",
);
assert.deepStrictEqual(
  QuestService.quests()[0].startNpcs,
  [7048],
  "only Darin starts Q001; Roxxy keeps her normal dialog before it begins",
);

const empty = QuestList();
assert.strictEqual(empty[0], 0x80);
assert.strictEqual(
  empty.length,
  8,
  "wire framing pads the three-byte C4 QuestList payload",
);
assert.strictEqual(empty.readUInt16LE(1), 0);

const active = QuestList([
  { id: 1, condition: 3 },
  { id: 151, condition: 2 },
]);
assert.strictEqual(active.readUInt16LE(1), 2);
assert.strictEqual(active.readInt32LE(3), 1);
assert.strictEqual(active.readInt32LE(7), 3);
assert.strictEqual(active.readInt32LE(11), 151);
assert.strictEqual(active.readInt32LE(15), 2);

const sent = [];
const session = {
  questStates: new Map([
    [
      1,
      {
        isStarted: () => true,
        quest: { id: 1 },
        getInt: () => 4,
      },
    ],
  ]),
  dataSendToMe: (packet) => sent.push(packet),
};
QuestService.syncActiveQuests(session);
assert.strictEqual(
  sent[0].readUInt16LE(1),
  1,
  "starting or advancing a quest must refresh the journal",
);
assert.strictEqual(sent[0].readInt32LE(3), 1);
assert.strictEqual(sent[0].readInt32LE(7), 4);
session.questStates.get(1).isStarted = () => false;
QuestService.syncActiveQuests(session);
assert.strictEqual(
  sent[1].readUInt16LE(1),
  0,
  "completing a quest must remove it from the client journal",
);

const received = [];
const rewardSession = { dataSendToMe: (packet) => received.push(packet) };
QuestService.transmitItemReceived(rewardSession, 57, 22500);
assert.strictEqual(
  received[0][0],
  0x64,
  "quest rewards must use C4 SystemMessage",
);
assert.strictEqual(
  received[0].readInt32LE(1),
  52,
  "Adena rewards must show the earned-Adena message",
);
assert.strictEqual(received[0].readInt32LE(5), 1);
assert.strictEqual(received[0].readInt32LE(9), 1);
assert.strictEqual(received[0].readInt32LE(13), 22500);
QuestService.transmitItemReceived(rewardSession, 906, 1);
assert.strictEqual(
  received[1].readInt32LE(1),
  54,
  "single-item rewards must show the earned-item message",
);
assert.strictEqual(received[1].readInt32LE(9), 3);
assert.strictEqual(received[1].readInt32LE(13), 906);

const questState = new (invoke("GameServer/Quest/QuestState"))(
  { dataSendToMe: (packet) => received.push(packet), actor: {} },
  { id: 1 },
);
questState.playSound("ItemSound.quest_finish");
const soundPacket = received[2];
assert.strictEqual(
  soundPacket[0],
  0x98,
  "quest state changes must use the C4 PlaySound packet",
);
assert.strictEqual(
  soundPacket.readInt32LE(1),
  0,
  "quest sounds must be immediate client sounds",
);
assert.strictEqual(
  soundPacket
    .subarray(5, 5 + "ItemSound.quest_finish".length * 2)
    .toString("ucs2"),
  "ItemSound.quest_finish",
);

function charInfoWeaponIds(packet) {
  let nameEnd = 21;
  while (
    nameEnd + 1 < packet.length &&
    !(packet[nameEnd] === 0 && packet[nameEnd + 1] === 0)
  ) {
    nameEnd += 2;
  }
  assert.ok(nameEnd + 1 < packet.length, "CharInfo name must be UTF-16LE NUL-terminated");
  const afterName = nameEnd + 2;
  return {
    objectId: packet.readInt32LE(17),
    weapon: packet.readInt32LE(afterName + 20),
    twoHandWeapon: packet.readInt32LE(afterName + 48),
  };
}

async function verifyEquippedTrialWeaponCharInfoBroadcast() {
  DataCache.init();
  const template = DataCache.classTemplates.find((row) => row.classId === 32);
  assert.ok(template, "Palus Knight class template must exist");

  const socketFor = (frames) => ({
    write(frame) {
      assert.strictEqual(
        frame.readUInt16LE(0),
        frame.length,
        "broadcast packets keep C4 length framing",
      );
      frames.push(frame.subarray(2));
    },
  });

  const actorFrames = [];
  const observerFrames = [];
  const farFrames = [];
  const actorSession = new Session(socketFor(actorFrames));
  const observerSession = new Session(socketFor(observerFrames));
  const farSession = new Session(socketFor(farFrames));
  actorSession.accountId = "headless-account-1";
  observerSession.accountId = "headless-account-2";
  farSession.accountId = "headless-account-3";

  const swordObjectId = 9905001;
  const paperdoll = utils.tupleAlloc(16, {});
  paperdoll[14] = { id: swordObjectId, selfId: 3027 };
  const actor = new Actor(actorSession, {
    ...utils.crushOb(template),
    id: 9901001,
    username: "headless-account-1",
    name: "headless-char-1",
    classId: 32,
    race: 2,
    sex: 0,
    level: 36,
    exp: 0,
    sp: 0,
    hp: 900,
    maxHp: 900,
    mp: 400,
    maxMp: 400,
    cp: 300,
    maxCp: 300,
    locX: -6774,
    locY: 202086,
    locZ: -3649,
    head: 0,
    title: "",
    isOnline: true,
    items: [
      {
        id: swordObjectId,
        selfId: 3027,
        amount: 1,
        equipped: 1,
        slot: 14,
        enchant: 0,
      },
    ],
    paperdoll,
  });
  actorSession.actor = actor;

  const observerActor = (id, name, locX) => ({
    fetchId: () => id,
    fetchName: () => name,
    fetchClanId: () => 0,
    fetchLocX: () => locX,
    fetchLocY: () => 202086,
    fetchLocZ: () => -3649,
    fetchIsOnline: () => true,
  });
  observerSession.actor = observerActor(9901002, "headless-char-2", -6750);
  farSession.actor = observerActor(9901003, "headless-char-3", -6774 + 7000);

  const meCalls = [];
  const otherCalls = [];
  actorSession.dataSendToMe = function (data) {
    meCalls.push(data);
    return Session.prototype.dataSendToMe.call(this, data);
  };
  actorSession.dataSendToOthers = function (...args) {
    otherCalls.push(args);
    return Session.prototype.dataSendToOthers.call(this, ...args);
  };

  const originalUser = World.user;
  const originalApplyQuestStep = Database.applyQuestStep;

  try {
    World.user = { sessions: [], revision: 0 };
    World.insertUser(actorSession);
    World.insertUser(observerSession);
    World.insertUser(farSession);
    Database.applyQuestStep = async (charId, questId, expected, next, takes) => {
      assert.strictEqual(charId, actor.fetchId());
      assert.strictEqual(questId, 212);
      assert.strictEqual(expected.state, "started");
      assert.strictEqual(next.state, "started");
      assert.deepStrictEqual(takes, [{ selfId: 3027, amount: 1 }]);
      return [{ id: swordObjectId, selfId: 3027, amount: 0 }];
    };

    const state = {
      session: actorSession,
      quest: { id: 212 },
      state: "started",
      variables: { cond: "3", revision: "1" },
      getInt: (key) => Number(key === "revision" ? 1 : 3),
    };

    const result = await QuestStep.apply(state, {
      takes: [[3027, 1]],
      variables: { cond: "4", encounter: "" },
    });
    assert.deepStrictEqual(result, { ok: true });
    assert.strictEqual(
      actor.backpack.fetchEquippedWeapon(),
      undefined,
      "consuming the trial sword must unequip it from paperdoll",
    );

    const selfUserInfo = meCalls.filter((packet) => packet[0] === 0x04);
    assert.strictEqual(
      selfUserInfo.length,
      1,
      "QuestStep.apply must send UserInfo (0x04) to the actor when equipment changes",
    );
    assert.strictEqual(selfUserInfo[0].readInt32LE(17), actor.fetchId());

    const charInfoBroadcasts = otherCalls.filter(
      ([packet]) => packet && packet[0] === 0x03,
    );
    assert.strictEqual(
      charInfoBroadcasts.length,
      1,
      "QuestStep.apply must broadcast CharInfo (0x03) to nearby players",
    );
    assert.strictEqual(
      charInfoBroadcasts[0].length,
      2,
      "dataSendToOthers must receive both packet and creature arguments",
    );
    assert.strictEqual(
      charInfoBroadcasts[0][1],
      actor,
      "dataSendToOthers must pass actor as the creature for World.fetchVisibleRealPlayers",
    );

    const observerCharInfos = observerFrames.filter(
      (packet) => packet[0] === 0x03,
    );
    assert.strictEqual(
      observerCharInfos.length,
      1,
      "a nearby real observer must receive CharInfo (0x03) through real Session + World visibility",
    );
    assert.deepStrictEqual(charInfoWeaponIds(observerCharInfos[0]), {
      objectId: actor.fetchId(),
      weapon: 0,
      twoHandWeapon: 0,
    });
    assert.strictEqual(
      observerFrames.filter((packet) => packet[0] === 0x04).length,
      0,
      "nearby observers must never receive the actor's UserInfo (0x04)",
    );
    assert.strictEqual(
      farFrames.length,
      0,
      "players outside visibility radius must not receive CharInfo (0x03)",
    );
  } finally {
    Database.applyQuestStep = originalApplyQuestStep;
    actor.destructor();
    World.removeUser(farSession);
    World.removeUser(observerSession);
    World.removeUser(actorSession);
    World.user = originalUser;
  }
}

function userInfoWeaponIds(packet) {
  let nameEnd = 21;
  while (
    nameEnd + 1 < packet.length &&
    !(packet[nameEnd] === 0 && packet[nameEnd + 1] === 0)
  ) {
    nameEnd += 2;
  }
  assert.ok(nameEnd + 1 < packet.length, "UserInfo name must be UTF-16LE NUL-terminated");
  const afterName = nameEnd + 2;
  return {
    objectId: packet.readInt32LE(17),
    weaponObjectId: packet.readUInt32LE(afterName + 104),
    twoHandWeaponObjectId: packet.readUInt32LE(afterName + 132),
    weapon: packet.readInt32LE(afterName + 168),
    twoHandWeapon: packet.readInt32LE(afterName + 196),
    pAtk: packet.readInt32LE(afterName + 204),
  };
}

function itemsListIds(packet) {
  assert.strictEqual(packet[0], 0x1b, "ItemsList must use opcode 0x1b");
  const count = packet.readUInt16LE(3);
  const ids = [];
  for (let i = 0; i < count; i++) {
    const offset = 5 + i * 28;
    ids.push({
      objectId: packet.readUInt32LE(offset + 2),
      selfId: packet.readUInt32LE(offset + 6),
      amount: packet.readUInt32LE(offset + 10),
      equipped: packet.readInt16LE(offset + 18),
    });
  }
  return ids;
}

function createVisibilityRig({ classId, race, level, items, paperdoll }) {
  DataCache.init();
  const template = DataCache.classTemplates.find((row) => row.classId === classId);
  assert.ok(template, `class template ${classId} must exist`);

  const socketFor = (frames) => ({
    write(frame) {
      assert.strictEqual(
        frame.readUInt16LE(0),
        frame.length,
        "broadcast packets keep C4 length framing",
      );
      frames.push(frame.subarray(2));
    },
  });

  const actorFrames = [];
  const observerFrames = [];
  const farFrames = [];
  const actorSession = new Session(socketFor(actorFrames));
  const observerSession = new Session(socketFor(observerFrames));
  const farSession = new Session(socketFor(farFrames));
  actorSession.accountId = "headless-account-1";
  observerSession.accountId = "headless-account-2";
  farSession.accountId = "headless-account-3";

  const actor = new Actor(actorSession, {
    ...utils.crushOb(template),
    id: 9901001,
    username: "headless-account-1",
    name: "headless-char-1",
    classId,
    race,
    sex: 0,
    level,
    exp: 0,
    sp: 0,
    hp: 900,
    maxHp: 900,
    mp: 400,
    maxMp: 400,
    cp: 300,
    maxCp: 300,
    locX: -6774,
    locY: 202086,
    locZ: -3649,
    head: 0,
    title: "",
    isOnline: true,
    items,
    paperdoll,
  });
  actorSession.actor = actor;

  const observerActor = (id, name, locX) => ({
    fetchId: () => id,
    fetchName: () => name,
    fetchClanId: () => 0,
    fetchLocX: () => locX,
    fetchLocY: () => 202086,
    fetchLocZ: () => -3649,
    fetchIsOnline: () => true,
  });
  observerSession.actor = observerActor(9901002, "headless-char-2", -6750);
  farSession.actor = observerActor(9901003, "headless-char-3", -6774 + 7000);

  const meCalls = [];
  const otherCalls = [];
  actorSession.dataSendToMe = function (data) {
    meCalls.push(data);
    return Session.prototype.dataSendToMe.call(this, data);
  };
  actorSession.dataSendToOthers = function (...args) {
    otherCalls.push(args);
    return Session.prototype.dataSendToOthers.call(this, ...args);
  };

  const originalUser = World.user;
  World.user = { sessions: [], revision: 0 };
  World.insertUser(actorSession);
  World.insertUser(observerSession);
  World.insertUser(farSession);

  return {
    actor,
    actorSession,
    observerSession,
    farSession,
    actorFrames,
    observerFrames,
    farFrames,
    meCalls,
    otherCalls,
    cleanup() {
      actor.destructor();
      World.removeUser(farSession);
      World.removeUser(observerSession);
      World.removeUser(actorSession);
      World.user = originalUser;
    },
  };
}

async function verifyQuestServiceTakeItemEquippedWeapon() {
  const swordObjectId = 9906001;
  const paperdoll = utils.tupleAlloc(16, {});
  paperdoll[7] = { id: swordObjectId, selfId: 1142 };
  const rig = createVisibilityRig({
    classId: 0,
    race: 0,
    level: 20,
    items: [
      {
        id: swordObjectId,
        selfId: 1142,
        amount: 1,
        equipped: 1,
        slot: 7,
        enchant: 0,
      },
    ],
    paperdoll,
  });

  const CalculateStats = invoke("GameServer/Actor/Generics/CalculateStats");
  const EffectStore = invoke("GameServer/Effects/EffectStore");
  const WeaponMask = invoke("GameServer/Skills/WeaponMask");
  CalculateStats(rig.actorSession, rig.actor);
  const equippedPAtk = rig.actor.fetchCollectivePAtk();
  const swordMask = WeaponMask.weaponMaskFor(rig.actor);
  assert.ok(swordMask > 0, "equipped Rusted Bronze Sword must produce a weapon mask");
  EffectStore.apply(rig.actor, {
    key: "test_sword_toggle",
    id: 999901,
    level: 1,
    name: "Test Sword Toggle",
    type: "buff",
    category: "test_sword_toggle",
    toggle: true,
    requires: { weaponsAllowed: swordMask },
    stats: {},
  });

  const deleted = [];
  const originalDeleteItem = Database.deleteItem;
  try {
    Database.deleteItem = async (charId, itemId) => {
      deleted.push([charId, itemId]);
    };

    const taken = await QuestService.takeItem(rig.actorSession, 1142);
    assert.strictEqual(taken, true, "takeItem must succeed for an equipped quest weapon");
    assert.deepStrictEqual(deleted, [[rig.actor.fetchId(), swordObjectId]]);
    assert.strictEqual(
      rig.actor.backpack.fetchEquippedWeapon(),
      undefined,
      "takeItem must unequip a deleted quest weapon",
    );
    assert.strictEqual(
      rig.actor.backpack.fetchPaperdollId(7),
      undefined,
      "takeItem must clear paperdoll objectId for the deleted weapon slot",
    );
    assert.strictEqual(
      rig.actor.backpack.fetchPaperdollSelfId(7),
      undefined,
      "takeItem must clear paperdoll selfId for the deleted weapon slot",
    );
    assert.ok(
      rig.actor.fetchCollectivePAtk() < equippedPAtk,
      "takeItem must recalculate stats after deleting an equipped weapon",
    );
    assert.strictEqual(
      EffectStore.list(rig.actor).some((effect) => effect.key === "test_sword_toggle"),
      false,
      "takeItem must sync weapon-dependent toggle skills after deleting an equipped weapon",
    );

    const selfUserInfos = rig.meCalls.filter((packet) => packet[0] === 0x04);
    assert.ok(
      selfUserInfos.length >= 1,
      "takeItem must send UserInfo (0x04) to the actor when deleting an equipped weapon",
    );
    const finalUserInfo = userInfoWeaponIds(selfUserInfos[selfUserInfos.length - 1]);
    assert.deepStrictEqual(finalUserInfo, {
      objectId: rig.actor.fetchId(),
      weaponObjectId: 0,
      twoHandWeaponObjectId: 0,
      weapon: 0,
      twoHandWeapon: 0,
      pAtk: rig.actor.fetchCollectivePAtk(),
    });

    const charInfoBroadcasts = rig.otherCalls.filter(
      ([packet]) => packet && packet[0] === 0x03,
    );
    assert.strictEqual(
      charInfoBroadcasts.length,
      1,
      "takeItem must broadcast CharInfo (0x03) to nearby observers when deleting an equipped weapon",
    );
    assert.strictEqual(charInfoBroadcasts[0][1], rig.actor);

    const observerCharInfos = rig.observerFrames.filter(
      (packet) => packet[0] === 0x03,
    );
    assert.strictEqual(
      observerCharInfos.length,
      1,
      "nearby observer must receive CharInfo (0x03) with cleared weapon",
    );
    assert.deepStrictEqual(charInfoWeaponIds(observerCharInfos[0]), {
      objectId: rig.actor.fetchId(),
      weapon: 0,
      twoHandWeapon: 0,
    });
    assert.strictEqual(
      rig.observerFrames.filter((packet) => packet[0] === 0x04).length,
      0,
      "nearby observer must never receive the actor's UserInfo (0x04)",
    );
    assert.strictEqual(
      rig.farFrames.length,
      0,
      "out-of-range observer must receive no packets",
    );

    const itemLists = rig.meCalls.filter((packet) => packet[0] === 0x1b);
    assert.strictEqual(itemLists.length, 1, "takeItem must send ItemsList (0x1b)");
    assert.deepStrictEqual(
      itemsListIds(itemLists[0]),
      [],
      "ItemsList must no longer contain the deleted quest weapon",
    );
  } finally {
    Database.deleteItem = originalDeleteItem;
    EffectStore.remove(rig.actor, "test_sword_toggle");
    rig.cleanup();
  }
}

async function verifyQuestServiceTakeItemUnequippedAndDuplicateCopies() {
  const equippedWandId = 9906101;
  const spareWandId = 9906102;
  const legStackId = 9906103;
  const paperdoll = utils.tupleAlloc(16, {});
  paperdoll[14] = { id: equippedWandId, selfId: 748 };
  const rig = createVisibilityRig({
    classId: 0,
    race: 0,
    level: 12,
    items: [
      {
        id: equippedWandId,
        selfId: 748,
        amount: 1,
        equipped: 1,
        slot: 14,
        enchant: 0,
      },
      {
        id: spareWandId,
        selfId: 748,
        amount: 1,
        equipped: 0,
        slot: 14,
        enchant: 0,
      },
      {
        id: legStackId,
        selfId: 1144,
        amount: 20,
        equipped: 0,
        slot: 0,
        enchant: 0,
      },
    ],
    paperdoll,
  });

  const deleted = [];
  const originalDeleteItem = Database.deleteItem;
  try {
    Database.deleteItem = async (charId, itemId) => {
      deleted.push([charId, itemId]);
    };

    // Unequipped quest item must not emit UserInfo or CharInfo.
    assert.strictEqual(await QuestService.takeItem(rig.actorSession, 1144, -1), true);
    assert.deepStrictEqual(deleted, [[rig.actor.fetchId(), legStackId]]);
    assert.strictEqual(rig.meCalls.filter((packet) => packet[0] === 0x04).length, 0);
    assert.strictEqual(rig.observerFrames.length, 0);
    assert.strictEqual(rig.farFrames.length, 0);

    // With both an equipped and an unequipped Oak Wand (Q104), takeItem consumes
    // the unequipped spare first so the player stays armed without unnecessary broadcasts.
    rig.meCalls.length = 0;
    rig.otherCalls.length = 0;
    rig.observerFrames.length = 0;
    assert.strictEqual(await QuestService.takeItem(rig.actorSession, 748), true);
    assert.deepStrictEqual(deleted.slice(-1), [[rig.actor.fetchId(), spareWandId]]);
    assert.strictEqual(rig.actor.backpack.fetchEquippedWeapon()?.fetchId(), equippedWandId);
    assert.strictEqual(rig.actor.backpack.fetchPaperdollSelfId(14), 748);
    assert.strictEqual(
      rig.meCalls.filter((packet) => packet[0] === 0x04).length,
      0,
      "consuming an unequipped duplicate must not send UserInfo",
    );
    assert.strictEqual(
      rig.observerFrames.length,
      0,
      "consuming an unequipped duplicate must not broadcast CharInfo",
    );

    // Taking the final remaining Oak Wand consumes the equipped copy, clears slot 14,
    // and notifies self and nearby observers.
    assert.strictEqual(await QuestService.takeItem(rig.actorSession, 748), true);
    assert.deepStrictEqual(deleted.slice(-1), [[rig.actor.fetchId(), equippedWandId]]);
    assert.strictEqual(rig.actor.backpack.fetchEquippedWeapon(), undefined);
    assert.strictEqual(rig.actor.backpack.fetchPaperdollSelfId(14), undefined);
    const selfUserInfos = rig.meCalls.filter((packet) => packet[0] === 0x04);
    assert.strictEqual(selfUserInfos.length, 1);
    assert.strictEqual(userInfoWeaponIds(selfUserInfos[0]).weapon, 0);
    assert.strictEqual(userInfoWeaponIds(selfUserInfos[0]).twoHandWeapon, 0);
    const observerCharInfos = rig.observerFrames.filter((packet) => packet[0] === 0x03);
    assert.strictEqual(observerCharInfos.length, 1);
    assert.deepStrictEqual(charInfoWeaponIds(observerCharInfos[0]), {
      objectId: rig.actor.fetchId(),
      weapon: 0,
      twoHandWeapon: 0,
    });
    assert.strictEqual(rig.observerFrames.filter((packet) => packet[0] === 0x04).length, 0);
    assert.strictEqual(rig.farFrames.length, 0);
  } finally {
    Database.deleteItem = originalDeleteItem;
    rig.cleanup();
  }
}

async function verifyAll() {
  await verifyEquippedTrialWeaponCharInfoBroadcast();
  await verifyQuestServiceTakeItemEquippedWeapon();
  await verifyQuestServiceTakeItemUnequippedAndDuplicateCopies();
}

verifyAll()
  .then(() => {
    console.log("quest packets ok");
  })
  .catch((error) => {
    console.error(error);
    process.exit(1);
  });
