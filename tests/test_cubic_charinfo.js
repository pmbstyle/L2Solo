'use strict';
const assert = require('node:assert/strict');
require('./helpers/databaseIsolation');
require('../src/Global');

const DataCache = invoke('GameServer/DataCache');
DataCache.init();

const Session = invoke('GameServer/Session');
const BotSession = invoke('GameServer/Bot/BotSession');
const Actor = invoke('GameServer/Actor/Actor');
const Backpack = invoke('GameServer/Actor/Backpack');
const Item = invoke('GameServer/Item/Item');
const Skill = invoke('GameServer/Model/Skill');
const SkillEffects = invoke('GameServer/Skills/C4SkillEffects');
const CubicControl = invoke('GameServer/Skills/CubicControl');
const ServerResponse = invoke('GameServer/Network/Response');
const World = invoke('GameServer/World/World');
const Wars = invoke('GameServer/Clan/ClanWarRuntime');
const Database = invoke('Database');
const { registerSessions } = require('./helpers/worldSessions');

function findUtf16Terminator(buffer, offset) {
    for (let cursor = offset; cursor + 1 < buffer.length; cursor += 2) {
        if (buffer.readUInt16LE(cursor) === 0) return cursor;
    }
    return -1;
}

function parseUserInfoCubics(packet) {
    assert.strictEqual(packet[0], 0x04);
    const objectId = packet.readInt32LE(17);
    const nameEnd = findUtf16Terminator(packet, 21);
    assert(nameEnd >= 21, 'UserInfo name terminator missing');
    const titleStart = nameEnd + 2 + ((19 + 32 + 20 + 4) * 4) + (4 * 8);
    const titleEnd = findUtf16Terminator(packet, titleStart);
    assert(titleEnd >= titleStart, 'UserInfo title terminator missing');
    let offset = titleEnd + 2 + (5 * 4) + 3 + (2 * 4);
    const count = packet.readUInt16LE(offset);
    offset += 2;
    const cubics = [];
    for (let i = 0; i < count; i += 1) {
        cubics.push(packet.readUInt16LE(offset));
        offset += 2;
    }
    return { objectId, cubics };
}

function parseCharInfoCubics(packet) {
    assert.strictEqual(packet[0], 0x03);
    const objectId = packet.readInt32LE(17);
    const nameEnd = findUtf16Terminator(packet, 21);
    assert(nameEnd >= 21, 'CharInfo name terminator missing');
    const titleStart = nameEnd + 2 + (28 * 4) + (4 * 8) + (3 * 4);
    const titleEnd = findUtf16Terminator(packet, titleStart);
    assert(titleEnd >= titleStart, 'CharInfo title terminator missing');
    let offset = titleEnd + 2 + (5 * 4) + 7;
    const count = packet.readUInt16LE(offset);
    offset += 2;
    const cubics = [];
    for (let i = 0; i < count; i += 1) {
        cubics.push(packet.readUInt16LE(offset));
        offset += 2;
    }
    return { objectId, cubics };
}

function buildSkill(selfId, level, overrides = {}) {
    const data = DataCache.skills.find((entry) => entry.selfId === selfId);
    assert(data, `missing skill ${selfId}`);
    const levelData = data.levels.find((entry) => entry.level === level);
    assert(levelData, `missing skill ${selfId} level ${level}`);
    return new Skill({
        ...utils.crushOb(data),
        ...levelData,
        ...overrides
    });
}

function makeActor({ id, name, locX = 1000, locY = 2000, locZ = -50, session = null, items = [] }) {
    const backpack = new Backpack({ id, paperdoll: Array.from({ length: 16 }, () => ({})), items: [] });
    backpack.items = items;
    const loc = { locX, locY, locZ };
    return {
        session,
        backpack,
        skillset: { fetchSkill: () => null },
        fetchId: () => id,
        fetchName: () => name,
        fetchTitle: () => '',
        fetchRace: () => 2,
        fetchSex: () => 0,
        fetchClassId: () => 33,
        fetchLevel: () => 45,
        fetchExp: () => 0,
        fetchSp: () => 0,
        fetchStr: () => 41,
        fetchDex: () => 34,
        fetchCon: () => 32,
        fetchInt: () => 25,
        fetchWit: () => 12,
        fetchMen: () => 26,
        fetchLocX: () => loc.locX,
        fetchLocY: () => loc.locY,
        fetchLocZ: () => loc.locZ,
        setLocXYZ(coords) {
            loc.locX = coords.locX;
            loc.locY = coords.locY;
            loc.locZ = coords.locZ;
        },
        fetchHead: () => 0,
        fetchRadius: () => 8,
        fetchSize: () => 24,
        fetchIsOnline: () => true,
        fetchMp: () => 500,
        setMp() {},
        fetchMaxMp: () => 500,
        fetchHp: () => 1000,
        setHp() {},
        fetchMaxHp: () => 1000,
        fetchCp: () => 0,
        fetchMaxCp: () => 0,
        fetchMaxLoad: () => 50000,
        fetchCollectivePAtk: () => 100,
        fetchCollectivePDef: () => 100,
        fetchCollectiveEvasion: () => 50,
        fetchCollectiveAccur: () => 50,
        fetchCollectiveCritical: () => 40,
        fetchCollectiveMAtk: () => 100,
        fetchCollectiveMDef: () => 100,
        fetchCollectiveCastSpd: () => 333,
        fetchCollectiveAtkSpd: () => 333,
        fetchPvpFlag: () => 0,
        fetchKarma: () => 0,
        fetchCollectiveRunSpd: () => 120,
        fetchCollectiveWalkSpd: () => 80,
        fetchSwim: () => 50,
        fetchAtkSpdMultiplier: () => 1,
        fetchHair: () => 0,
        fetchHairColor: () => 0,
        fetchFace: () => 0,
        fetchIsGM: () => 0,
        fetchPrivateStoreType: () => 0,
        fetchIsCrafter: () => 0,
        fetchPk: () => 0,
        fetchPvp: () => 0,
        fetchRecRemain: () => 0,
        fetchEvalScore: () => 0,
        fetchClanId: () => 0,
        isDead: () => false,
        state: {
            fetchDead: () => false,
            fetchSeated: () => false,
            fetchWalkin: () => false,
            fetchTowards: () => false
        }
    };
}

function makeRealSession(accountId, actorOpts) {
    const packets = [];
    const session = new Session({
        write(frame) {
            assert.strictEqual(frame.readUInt16LE(0), frame.length, 'framed packet length must match buffer size');
            packets.push(frame.subarray(2));
        }
    });
    session.accountId = accountId;
    session.persistenceMode = 'ephemeral';
    session.actor = makeActor({ ...actorOpts, session });
    return { session, packets };
}

function makeBotSession(accountId, actorOpts) {
    const session = new BotSession(accountId);
    session.actor = makeActor({ ...actorOpts, session });
    return session;
}

function clearCubics(actor) {
    if (!(actor?.cubics instanceof Map)) return;
    for (const cubic of actor.cubics.values()) {
        clearTimeout(cubic.expireTimer);
        clearInterval(cubic.actionTimer);
    }
    actor.cubics.clear();
}

async function run() {
    const originals = {
        user: World.user,
        between: Wars.between,
        updateItemAmount: Database.updateItemAmount,
        deleteItem: Database.deleteItem
    };
    Database.updateItemAmount = () => Promise.resolve();
    Database.deleteItem = () => Promise.resolve();
    Wars.between = () => ({ status: 'neutral' });

    const stormCubic = buildSkill(10, 1);
    const massStormCubic = buildSkill(1328, 1);
    const trackedActors = [];

    try {
        // UserInfo actor metadata must stay non-enumerable so Buffer deepStrictEqual checks remain intact.
        const sampleActor = makeActor({ id: 2001000, name: 'headless-char-meta' });
        const uiPacket = ServerResponse.userInfo(sampleActor);
        assert.strictEqual(uiPacket.__userInfoActor, sampleActor);
        assert.deepStrictEqual(uiPacket, Buffer.from(uiPacket), 'non-enumerable metadata must not affect Buffer deepStrictEqual');

        // Scenario A: human player summons cubic; owner gets UserInfo (0x04), observer gets CharInfo (0x03).
        const humanA = makeRealSession('headless-account-1', { id: 2001001, name: 'headless-char-1', locX: 1000, locY: 2000 });
        const observerA = makeRealSession('headless-account-2', { id: 2001002, name: 'headless-char-2', locX: 1100, locY: 2000 });
        const farObserver = makeRealSession('headless-account-3', { id: 2001003, name: 'headless-char-far', locX: 25000, locY: 25000 });
        trackedActors.push(humanA.session.actor, observerA.session.actor, farObserver.session.actor);
        registerSessions([humanA.session, observerA.session, farObserver.session]);

        CubicControl.summon(humanA.session, humanA.session.actor, stormCubic, humanA.session.actor);
        assert.deepStrictEqual(humanA.packets.map((p) => p[0]), [0x04], 'owner must receive UserInfo');
        assert.deepStrictEqual(parseUserInfoCubics(humanA.packets[0]), { objectId: 2001001, cubics: [1] });
        assert.deepStrictEqual(observerA.packets.map((p) => p[0]), [0x03], 'observer must receive CharInfo, never UserInfo');
        assert.deepStrictEqual(parseCharInfoCubics(observerA.packets[0]), { objectId: 2001001, cubics: [1] });
        assert.strictEqual(observerA.session.knownCharacterActors?.get(2001001)?.deref(), humanA.session.actor,
            'observer CharInfo broadcast must update CharacterVisibility tracking');
        assert.strictEqual(farObserver.packets.length, 0, 'out-of-range player must receive nothing');

        // Clan war relationChanged still fires after CharInfo delivery when owner and observer are at war.
        humanA.packets.length = observerA.packets.length = 0;
        Wars.between = () => ({ status: 'mutual' });
        CubicControl.remove(humanA.session, humanA.session.actor, 1);
        Wars.between = () => ({ status: 'neutral' });
        assert.deepStrictEqual(humanA.packets.map((p) => p[0]), [0x04], 'removal sends updated UserInfo to owner');
        assert.deepStrictEqual(parseUserInfoCubics(humanA.packets[0]), { objectId: 2001001, cubics: [] });
        assert.deepStrictEqual(observerA.packets.map((p) => p[0]), [0x03, 0xce], 'removal sends CharInfo plus war RelationChanged to observer');
        assert.deepStrictEqual(parseCharInfoCubics(observerA.packets[0]), { objectId: 2001001, cubics: [] });
        assert(!observerA.packets.some((p) => p[0] === 0x04), 'observer must never receive foreign UserInfo on removal');

        // Scenario B: hot bot summons cubic near a human player; human receives CharInfo (0x03), never UserInfo (0x04).
        const botB = makeBotSession('bot_headless_1', { id: 2001010, name: 'headless-bot-1', locX: 1050, locY: 2000 });
        trackedActors.push(botB.actor);
        registerSessions([observerA.session, farObserver.session, botB]);
        observerA.packets.length = farObserver.packets.length = 0;

        CubicControl.summon(botB, botB.actor, stormCubic, botB.actor);
        assert.deepStrictEqual(observerA.packets.map((p) => p[0]), [0x03], 'hot bot cubic must broadcast CharInfo to nearby player');
        assert.deepStrictEqual(parseCharInfoCubics(observerA.packets[0]), { objectId: 2001010, cubics: [1] });
        assert(!observerA.packets.some((p) => p[0] === 0x04), 'hot bot must never broadcast UserInfo');
        assert.strictEqual(farObserver.packets.length, 0, 'far player must not receive hot bot cubic CharInfo');

        observerA.packets.length = 0;
        CubicControl.remove(botB, botB.actor, 1);
        assert.deepStrictEqual(observerA.packets.map((p) => p[0]), [0x03], 'hot bot cubic removal broadcasts updated CharInfo');
        assert.deepStrictEqual(parseCharInfoCubics(observerA.packets[0]), { objectId: 2001010, cubics: [] });

        // Scenario C1: human casts Mass Storm Cubic onto party bot companion (with companion.session = BotSession).
        const casterC = makeRealSession('headless-account-c1', {
            id: 2001020,
            name: 'headless-char-c1',
            locX: 1000,
            locY: 2000,
            items: [new Item(901, { selfId: 1458, kind: 'Other.None', amount: 20, stackable: true, consumable: false, name: 'Crystal: D-Grade' })]
        });
        const bystanderC = makeRealSession('headless-account-c2', { id: 2001021, name: 'headless-char-c2', locX: 1120, locY: 2000 });
        const companionC = makeBotSession('bot_headless_comp', { id: 2001022, name: 'headless-bot-comp', locX: 1040, locY: 2000 });
        companionC.partyCompanion = true;
        companionC.followPlayerSession = casterC.session;
        trackedActors.push(casterC.session.actor, bystanderC.session.actor, companionC.actor);
        registerSessions([casterC.session, bystanderC.session, companionC]);

        SkillEffects.execute(casterC.session, casterC.session.actor, casterC.session.actor, massStormCubic);
        const casterUserInfos = casterC.packets.filter((p) => p[0] === 0x04).map(parseUserInfoCubics);
        const casterCharInfos = casterC.packets.filter((p) => p[0] === 0x03).map(parseCharInfoCubics);
        assert(casterUserInfos.some((u) => u.objectId === 2001020 && u.cubics.length === 1 && u.cubics[0] === 1),
            'caster must receive own UserInfo with summoned cubic');
        assert(casterUserInfos.every((u) => u.objectId === 2001020),
            'caster must never receive foreign UserInfo for companion');
        assert(casterCharInfos.some((c) => c.objectId === 2001022 && c.cubics.length === 1 && c.cubics[0] === 1),
            'caster must receive CharInfo showing the cubic on the companion');

        assert(!bystanderC.packets.some((p) => p[0] === 0x04), 'bystander must never receive UserInfo for party cubic cast');
        const bystanderCharInfos = bystanderC.packets.filter((p) => p[0] === 0x03).map(parseCharInfoCubics);
        assert(bystanderCharInfos.some((c) => c.objectId === 2001020 && c.cubics[0] === 1),
            'bystander must receive CharInfo for caster cubic');
        assert(bystanderCharInfos.some((c) => c.objectId === 2001022 && c.cubics[0] === 1),
            'bystander must receive CharInfo for companion cubic');
        clearCubics(casterC.session.actor);
        clearCubics(companionC.actor);

        // Scenario C2: fallback where human caster session is passed directly with foreign actor (session.actor !== actor).
        const sessionlessCompanion = makeActor({ id: 2001030, name: 'headless-bot-nosess', locX: 1060, locY: 2000, session: null });
        trackedActors.push(sessionlessCompanion);
        registerSessions([casterC.session, bystanderC.session]);
        casterC.packets.length = bystanderC.packets.length = 0;

        CubicControl.summon(casterC.session, sessionlessCompanion, stormCubic, casterC.session.actor);
        assert.deepStrictEqual(casterC.packets.map((p) => p[0]), [0x03],
            'when caster session notifies a foreign actor, caster must receive CharInfo and never foreign UserInfo');
        assert.deepStrictEqual(parseCharInfoCubics(casterC.packets[0]), { objectId: 2001030, cubics: [1] });
        assert.deepStrictEqual(bystanderC.packets.map((p) => p[0]), [0x03],
            'nearby bystander must also receive CharInfo for foreign actor');
        assert.deepStrictEqual(parseCharInfoCubics(bystanderC.packets[0]), { objectId: 2001030, cubics: [1] });

        // If caster teleports out of range before cubic removal/expiry, caster must not receive a distant CharInfo,
        // while bystanders still near the recipient receive the updated CharInfo.
        casterC.packets.length = bystanderC.packets.length = 0;
        casterC.session.actor.setLocXYZ({ locX: 30000, locY: 30000, locZ: -50 });
        World.updateUserLocation(casterC.session, casterC.session.actor);
        CubicControl.remove(casterC.session, sessionlessCompanion, 1);
        assert.strictEqual(casterC.packets.length, 0, 'out-of-range caster must not receive ghost CharInfo on expiry');
        assert.deepStrictEqual(bystanderC.packets.map((p) => p[0]), [0x03], 'nearby bystander still receives CharInfo on expiry');
        assert.deepStrictEqual(parseCharInfoCubics(bystanderC.packets[0]), { objectId: 2001030, cubics: [] });

        // Scenario C3: foreign session passes another real player actor that is in visibleUsers; owner still receives UserInfo,
        // never its own CharInfo, and caster/bystanders receive CharInfo.
        casterC.session.actor.setLocXYZ({ locX: 1000, locY: 2000, locZ: -50 });
        const allyPlayer = makeRealSession('headless-account-ally', { id: 2001035, name: 'headless-char-ally', locX: 1080, locY: 2000 });
        trackedActors.push(allyPlayer.session.actor);
        registerSessions([casterC.session, allyPlayer.session, bystanderC.session]);
        casterC.packets.length = allyPlayer.packets.length = bystanderC.packets.length = 0;

        CubicControl.summon(casterC.session, allyPlayer.session.actor, stormCubic, casterC.session.actor);
        assert.deepStrictEqual(allyPlayer.packets.map((p) => p[0]), [0x04], 'actual owner in visibleUsers must receive UserInfo');
        assert.deepStrictEqual(parseUserInfoCubics(allyPlayer.packets[0]), { objectId: 2001035, cubics: [1] });
        assert.deepStrictEqual(casterC.packets.map((p) => p[0]), [0x03], 'caster must receive CharInfo for ally player');
        assert.deepStrictEqual(bystanderC.packets.map((p) => p[0]), [0x03], 'bystander must receive CharInfo for ally player');
        clearCubics(allyPlayer.session.actor);

        // Scenario C4: bot session broadcasting UserInfo for a real player (e.g. fallback when recipient.session is unset)
        // still delivers UserInfo to that player and CharInfo to other real-player observers.
        registerSessions([botB, allyPlayer.session, bystanderC.session]);
        allyPlayer.packets.length = bystanderC.packets.length = 0;
        CubicControl.summon(botB, allyPlayer.session.actor, stormCubic, botB.actor);
        assert.deepStrictEqual(allyPlayer.packets.map((p) => p[0]), [0x04],
            'bot broadcast of player UserInfo must deliver UserInfo to the actual owner');
        assert.deepStrictEqual(parseUserInfoCubics(allyPlayer.packets[0]), { objectId: 2001035, cubics: [1] });
        assert.deepStrictEqual(bystanderC.packets.map((p) => p[0]), [0x03],
            'bot broadcast of player UserInfo must deliver CharInfo to other real-player observers');
        assert.deepStrictEqual(parseCharInfoCubics(bystanderC.packets[0]), { objectId: 2001035, cubics: [1] });
        clearCubics(allyPlayer.session.actor);

        // Scenario D: expiry timer fires naturally and broadcasts UserInfo to owner + CharInfo to observer.
        registerSessions([humanA.session, observerA.session]);
        humanA.packets.length = observerA.packets.length = 0;
        const shortCubic = buildSkill(10, 1, { totalLifeTime: 30, activationTime: 60 });
        CubicControl.summon(humanA.session, humanA.session.actor, shortCubic, humanA.session.actor);
        assert.strictEqual(humanA.session.actor.cubics.size, 1);
        humanA.packets.length = observerA.packets.length = 0;
        await new Promise((resolve) => setTimeout(resolve, 80));
        assert.strictEqual(humanA.session.actor.cubics.size, 0, 'short-lived cubic must expire automatically');
        assert.deepStrictEqual(humanA.packets.map((p) => p[0]), [0x04], 'expiry sends UserInfo to owner');
        assert.deepStrictEqual(parseUserInfoCubics(humanA.packets[0]), { objectId: 2001001, cubics: [] });
        assert.deepStrictEqual(observerA.packets.map((p) => p[0]), [0x03], 'expiry sends CharInfo to observer');
        assert.deepStrictEqual(parseCharInfoCubics(observerA.packets[0]), { objectId: 2001001, cubics: [] });

        // Actor.destructor() clears cubic timers so teardown does not fire late broadcasts,
        // and characterHall/null-actor sessions drop stray UserInfo packets.
        const teardownDummy = {
            cubics: new Map([[1, {
                expireTimer: setTimeout(() => assert.fail('destructor must cancel cubic expireTimer'), 30),
                actionTimer: setInterval(() => assert.fail('destructor must cancel cubic actionTimer'), 30)
            }]])
        };
        const fakeDestructActor = Object.create(Actor.prototype);
        Object.assign(fakeDestructActor, {
            model: { locX: 1000, locY: 2000, locZ: -50 },
            session: { actor: null, dataSendToMe() {} },
            cubics: teardownDummy.cubics,
            attack: { destructor() {} },
            automation: { destructor() {} },
            fetchId: () => 2001099
        });
        trackedActors.push(fakeDestructActor);
        fakeDestructActor.destructor();
        assert.strictEqual(fakeDestructActor.cubics.size, 0, 'Actor.destructor must clear active cubics');
        await new Promise((resolve) => setTimeout(resolve, 60));

        const hallSession = makeRealSession('headless-account-hall', { id: 2001040, name: 'headless-char-hall' });
        hallSession.session.characterHall = true;
        hallSession.session.dataSendToMe(ServerResponse.userInfo(hallSession.session.actor));
        assert.strictEqual(hallSession.packets.length, 0, 'characterHall session must drop UserInfo packets');
        hallSession.session.characterHall = false;
        hallSession.session.actor = null;
        hallSession.session.dataSendToMe(ServerResponse.userInfo(humanA.session.actor));
        assert.strictEqual(hallSession.packets.length, 0, 'session with null actor must drop UserInfo packets');

        // Scenario E: caster disconnects before a foreign-cast cubic expires; the ally still receives
        // its own UserInfo (0x04) and nearby observers receive CharInfo (0x03) while the disconnected
        // caster receives nothing.
        const disconnectedCaster = makeRealSession('headless-account-dc', { id: 2001050, name: 'headless-char-dc', locX: 1000, locY: 2000 });
        const allyOwner = makeRealSession('headless-account-ally', { id: 2001051, name: 'headless-char-ally', locX: 1080, locY: 2000 });
        const allyBystander = makeRealSession('headless-account-allyobs', { id: 2001052, name: 'headless-char-allyobs', locX: 1140, locY: 2000 });
        trackedActors.push(disconnectedCaster.session.actor, allyOwner.session.actor, allyBystander.session.actor);
        registerSessions([disconnectedCaster.session, allyOwner.session, allyBystander.session]);

        const savedAllySession = allyOwner.session.actor.session;
        allyOwner.session.actor.session = null;
        try {
            CubicControl.summon(disconnectedCaster.session, allyOwner.session.actor, shortCubic, disconnectedCaster.session.actor);
            assert.strictEqual(allyOwner.session.actor.cubics.size, 1);

            // Simulate caster disconnect (removed from world, actor cleared) before expiry fires.
            disconnectedCaster.session.actor = null;
            registerSessions([allyOwner.session, allyBystander.session]);
            disconnectedCaster.packets.length = allyOwner.packets.length = allyBystander.packets.length = 0;

            await new Promise((resolve) => setTimeout(resolve, 80));
            assert.strictEqual(allyOwner.session.actor.cubics.size, 0, 'ally cubic must expire even after caster disconnects');
            assert.strictEqual(disconnectedCaster.packets.length, 0, 'disconnected caster must receive no packets on expiry');
            assert.deepStrictEqual(allyOwner.packets.map((p) => p[0]), [0x04], 'ally owner still receives UserInfo on expiry');
            assert.deepStrictEqual(parseUserInfoCubics(allyOwner.packets[0]), { objectId: 2001051, cubics: [] });
            assert.deepStrictEqual(allyBystander.packets.map((p) => p[0]), [0x03], 'nearby observer receives CharInfo on expiry');
            assert.deepStrictEqual(parseCharInfoCubics(allyBystander.packets[0]), { objectId: 2001051, cubics: [] });
        } finally {
            allyOwner.session.actor.session = savedAllySession;
        }
    } finally {
        for (const actor of trackedActors) clearCubics(actor);
        World.user = originals.user;
        Wars.between = originals.between;
        Database.updateItemAmount = originals.updateItemAmount;
        Database.deleteItem = originals.deleteItem;
    }
    console.log('Cubic CharInfo and UserInfo broadcast checks passed');
}

run().catch((error) => {
    console.error(error);
    process.exit(1);
});
