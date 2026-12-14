const assert = require('assert');
const fs = require('node:fs');
require('./helpers/databaseIsolation');
const fixture = require('./helpers/isolatedSocialDatabase')('summon-runtime');
require('../src/Global');
fixture.assertConfigured(options.default);

const DataCache = invoke('GameServer/DataCache');
DataCache.init();

const Attack = invoke('GameServer/Actor/Attack');
const Actor = invoke('GameServer/Actor/Actor');
const EffectStats = invoke('GameServer/Effects/EffectStats');
const BasicAction = invoke('GameServer/Actor/Generics/BasicAction');
const Backpack = invoke('GameServer/Actor/Backpack');
const Item = invoke('GameServer/Item/Item');
const Npc = invoke('GameServer/Npc/Npc');
const NpcSkills = invoke('GameServer/Npc/NpcSkills');
const Select = invoke('GameServer/Actor/Generics/Select');
const Skill = invoke('GameServer/Model/Skill');
const SkillEffects = invoke('GameServer/Skills/C4SkillEffects');
const CubicControl = invoke('GameServer/Skills/CubicControl');
const SummonControl = invoke('GameServer/Npc/SummonControl');
const World = invoke('GameServer/World/World');
const { registerSessions } = require('./helpers/worldSessions');
const Database = invoke('Database');

Database.updateItemAmount = () => Promise.resolve();
Database.deleteItem = () => Promise.resolve();

function item(id, selfId, amount) {
    return new Item(id, {
        selfId,
        kind: 'Other.None',
        amount,
        stackable: true,
        consumable: false,
        name: `item_${selfId}`
    });
}

function buildSkill(selfId, level) {
    const data = DataCache.skills.find((entry) => entry.selfId === selfId);
    const levelData = data.levels.find((entry) => entry.level === level);
    return new Skill({
        ...utils.crushOb(data),
        ...levelData
    });
}

function sessionFor(backpack, skill, options = {}) {
    let mp = options.mp ?? 100;
    let hp = options.hp ?? 100;
    let pvpFlag = 0;
    let casts = false;
    let destId = options.destId;
    const loc = {
        locX: options.locX ?? 1000,
        locY: options.locY ?? 2000,
        locZ: options.locZ ?? -50
    };
    const actor = {
        backpack,
        skillset: { fetchSkill: () => skill },
        summon: options.summon || null,
        fetchId: () => options.id ?? 2000001,
        fetchName: () => 'Summoner',
        fetchTitle: () => '',
        fetchRace: () => 0,
        fetchSex: () => 0,
        fetchClassId: () => 0,
        fetchLevel: () => 40,
        fetchExp: () => 0,
        fetchSp: () => 0,
        fetchStr: () => 40,
        fetchDex: () => 30,
        fetchCon: () => 43,
        fetchInt: () => 21,
        fetchWit: () => 11,
        fetchMen: () => 25,
        fetchLocX: () => loc.locX,
        fetchLocY: () => loc.locY,
        fetchLocZ: () => loc.locZ,
        setLocXYZ(coords) {
            loc.locX = coords.locX;
            loc.locY = coords.locY;
            loc.locZ = coords.locZ;
        },
        fetchHead: () => 0,
        fetchRadius: () => 10,
        fetchDestId: () => destId,
        setDestId(value) { destId = value; },
        fetchIsOnline: () => true,
        fetchMp: () => mp,
        setMp(value) { mp = value; },
        fetchMaxMp: () => 100,
        fetchCp: () => 0,
        fetchMaxCp: () => 0,
        fetchMaxLoad: () => 1000,
        fetchCollectivePAtk: () => 1,
        fetchCollectivePDef: () => 1,
        fetchCollectiveEvasion: () => 1,
        fetchCollectiveAccur: () => 1,
        fetchCollectiveCritical: () => 1,
        fetchCollectiveMAtk: () => 1,
        fetchCollectiveMDef: () => 1,
        fetchPvpFlag: () => pvpFlag,
        setPvpFlag(value) { pvpFlag = value; },
        fetchKarma: () => 0,
        fetchCollectiveRunSpd: () => 1,
        fetchCollectiveWalkSpd: () => 1,
        fetchSwim: () => 0,
        fetchAtkSpdMultiplier: () => 1,
        fetchSize: () => 1,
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
        fetchHp: () => hp,
        setHp(value) { hp = value; },
        fetchMaxHp: () => options.maxHp ?? 100,
        fetchCollectiveCastSpd: () => 333,
        fetchCollectiveAtkSpd: () => 333,
        statusUpdateVitals() {},
        isDead: () => false,
        automation: { replenishVitals() {} },
        state: {
            fetchDead: () => false,
            fetchSeated: () => false,
            fetchWalkin: () => false,
            fetchCombats: () => false,
            fetchStateInvisible: () => false,
            setHits() {},
            setCasts(value) { casts = value; },
            fetchCasts: () => casts
        }
    };

    return {
        actor,
        packets: [],
        dataSendToMe(packet) {
            this.packets.push(packet);
        },
        dataSendToMeAndOthers(packet) {
            this.packets.push(packet);
        },
        dataSendToOthers() {}
    };
}

function npc(selfId, id, coords = {}) {
    const data = DataCache.npcs.find((entry) => entry.selfId === selfId);
    return new Npc(id, {
        ...utils.crushOb(data),
        locX: coords.locX ?? 1040,
        locY: coords.locY ?? 2000,
        locZ: coords.locZ ?? -50,
        head: 0
    });
}

async function withFastTimers(callback, maxAcceleratedDelay = Infinity) {
    const realSetTimeout = global.setTimeout;
    global.setTimeout = (fn, delay) => realSetTimeout(fn, delay > maxAcceleratedDelay ? delay : 0);
    try {
        await callback(realSetTimeout);
    } finally {
        global.setTimeout = realSetTimeout;
    }
}

async function checkPhantomActions(session, summon, summonSkillId) {
    const loc = { locX: summon.fetchLocX() + 20, locY: summon.fetchLocY(), locZ: summon.fetchLocZ() };
    const target = npc(1, 195000, loc);
    const nearby = npc(1, 195001, { ...loc, locX: loc.locX + 20 });
    const distant = npc(1, 195002, { ...loc, locX: loc.locX + 400 });
    for (const enemy of [target, nearby, distant]) {
        enemy.setMaxHp(100000);
        enemy.setHp(100000);
        enemy.setCollectiveMDef(100);
    }
    World.user = { sessions: [session] };
    World.npc = { spawns: [summon, target, nearby, distant], grid: {}, nextId: 195003 };
    World.indexSpawnsInGrid?.();
    session.actor.setDestId(target.fetchId());
    summon.setHp(100);
    summon.setMp(1000);
    const savedRandom = Math.random;
    Math.random = () => 0;
    const cast = actionId => withFastTimers(async realSetTimeout => {
        BasicAction(session, session.actor, { actionId });
        await new Promise(resolve => setImmediate(resolve));
        await new Promise(resolve => realSetTimeout(resolve, 20));
    }, 10000);
    try {
        assert.strictEqual(await World.fetchNpc(target.fetchId()), target);
        assert.strictEqual(SummonControl.activeSummon(session.actor), summon);
        if (summonSkillId === 1128) {
            await cast(0x16);
            assert.strictEqual(summon.controlMode, 'attack', 'Shadow must accept the attack command');
            BasicAction(session, session.actor, { actionId: 0x17 });
            assert(target.fetchHp() < target.fetchMaxHp(), 'Shadow must land a native melee attack');
            assert(summon.fetchHp() > 100, 'Shadow Vampiric Attack must restore HP on melee damage');
        } else if (summonSkillId === 1228) {
            await cast(0x2f);
            const damage = target.fetchMaxHp() - target.fetchHp();
            assert(damage > 0, 'Silhouette Steal Blood must damage the selected enemy');
            assert(Math.abs(summon.fetchHp() - 100 - damage * 0.2) < 0.001, 'Steal Blood must absorb the sourced 20%');
            assert.strictEqual(summon.fetchMp(), 902, 'Steal Blood rank 7 must consume 98 MP');
            const mp = summon.fetchMp();
            await cast(0x2f);
            assert.strictEqual(summon.fetchMp(), mp, 'Steal Blood must reject a cast during reuse');
        } else if (summonSkillId === 1333) {
            // Keep the real hate ledger while isolating HP costs from retaliation.
            for (const enemy of [target, nearby]) enemy.meleeHit = () => {};
            const partyMember = sessionFor(null, null, { id: 2000002, hp: 100, maxHp: 2000 });
            partyMember.partyCompanion = true;
            partyMember.followPlayerSession = session;
            const opponent = sessionFor(null, null);
            opponent.actor = new Actor(opponent, {
                id: 2000003, name: 'Opponent', title: '', level: 76, classId: 0, isOnline: true, pvpFlag: 1,
                ...loc, hp: 1000, mp: 1000, str: 40, dex: 30, con: 43, int: 21, wit: 11, men: 25,
                paperdoll: Array.from({ length: 16 }, () => ({})), items: []
            });
            const neutral = sessionFor(null, null, { id: 2000004 });
            registerSessions([session, partyMember, opponent, neutral]);
            for (const member of [session, partyMember, opponent, neutral]) member.actor.session = member;
            try {
                summon.setHp(2000);
                SummonControl.startFollowOwner(session, session.actor, summon);
                const EffectStore = invoke('GameServer/Effects/EffectStore');
                EffectStore.apply(summon, { id: 1064, key: 'silence', type: 'debuff', durationMs: 30000 });
                await cast(1013);
                assert.strictEqual(summon.fetchMp(), 1000, 'A silenced Nightshade cannot cast magic');
                EffectStore.remove(summon, 'silence');

                summon.state.setCasts(true);
                await cast(1014);
                assert.strictEqual(summon.state.fetchCasts(), true, 'A second skill command must preserve the active cast');
                summon.state.setCasts(false);

                const geo = invoke('GameServer/Geodata/GeodataEngine');
                const hasLineOfSight = geo.hasLineOfSight;
                try {
                    geo.hasLineOfSight = () => false;
                    await cast(1013);
                    assert.strictEqual(summon.fetchMp(), 1000, 'Curse of Shade cannot pass through a wall');
                    assert.strictEqual(summon.controlMode, 'follow', 'Rejected line of sight must preserve follow');
                } finally {
                    geo.hasLineOfSight = hasLineOfSight;
                }

                EffectStore.apply(summon, { id: 1201, key: 'root', type: 'debuff', durationMs: 30000 });
                session.actor.setDestId(distant.fetchId());
                await cast(1013);
                assert.strictEqual(summon.fetchMp(), 1000, 'A rooted Nightshade cannot approach an out-of-range target');
                assert.strictEqual(summon.controlMode, 'follow', 'A failed approach must resume follow');
                EffectStore.remove(summon, 'root');

                BasicAction(session, session.actor, { actionId: 1013 });
                await new Promise(resolve => setImmediate(resolve));
                assert(summon.state.inMotion(), 'The ranged cast must approach an out-of-range monster');
                const root = EffectStore.apply(summon, { id: 1201, key: 'root', type: 'debuff', durationMs: 30000 });
                invoke('GameServer/Effects/EffectRestrictions').interruptOnApply(session, summon, root);
                await new Promise(resolve => setTimeout(resolve, 550));
                assert.strictEqual(summon.controlMode, 'follow', 'Interrupting the approach must restore follow');
                assert.strictEqual(summon.fetchMp(), 1000, 'An interrupted approach must not cast');
                EffectStore.remove(summon, 'root');

                const peace = utils.isInPeaceZone;
                try {
                    utils.isInPeaceZone = x => x === summon.fetchLocX();
                    const massCurse = NpcSkills.forId(4706, 3);
                    const targets = summon.attack.resolveSkillTargets(session, summon, summon, massCurse);
                    assert(targets.includes(nearby), 'The summon peace check only filters PvP targets');
                    assert(!targets.includes(opponent.actor), 'Mass Curse of Shade must exclude PvP targets when the caster is in peace');
                    assert(summon.attack.blockedPvpDefense(session, summon, opponent.actor, massCurse),
                        'A summon entering peace before impact cannot land the spell on a player');
                } finally {
                    utils.isInPeaceZone = peace;
                }

                session.actor.setDestId(target.fetchId());
                await cast(1013);
                assert.strictEqual(EffectStats.multiplier(target, 'pDefMul'), 0.90);
                assert.strictEqual(EffectStats.multiplier(target, 'mDefMul'), 0.90);
                assert.strictEqual(target.getHating(summon), 101, 'Curse of Shade must add 100 hate to the initial combat entry');
                assert(!nearby.effects?.curse_of_shade, 'Curse of Shade must be single-target');
                assert.strictEqual(summon.fetchMp(), 931);

                session.actor.setDestId(null);
                await cast(1014);
                assert(nearby.effects?.curse_of_shade, 'Mass Curse of Shade must work without a selected target');
                assert.strictEqual(nearby.getHating(summon), 101);
                assert(!distant.effects?.curse_of_shade, 'Mass Curse of Shade must respect the 200-unit radius');
                assert.strictEqual(EffectStats.multiplier(target, 'pDefMul'), 0.90, 'The curses must share one stack');
                assert(opponent.actor.effects?.curse_of_shade, 'Mass Curse of Shade must affect an eligible PvP target');
                assert.strictEqual(opponent.actor.fetchDestId(), summon.fetchId());
                assert.strictEqual(session.actor.fetchPvpFlag(), 1, 'Nightshade aggression must flag its owner');
                assert(!neutral.actor.effects?.curse_of_shade, 'Mass Curse of Shade must exclude neutral players');
                assert(!partyMember.actor.effects?.curse_of_shade, 'Mass Curse of Shade must exclude party members');
                assert.strictEqual(summon.fetchMp(), 827);

                session.actor.setDestId(target.fetchId());
                await cast(1015);
                assert.strictEqual(summon.fetchHp(), 2000, 'Shade Sacrifice must reject a monster target');
                session.actor.setDestId(partyMember.actor.fetchId());
                await cast(1015);
                assert.strictEqual(partyMember.actor.fetchHp(), 759, 'Shade Sacrifice must heal the selected party member');
                assert.strictEqual(summon.fetchHp(), 1054, 'Shade Sacrifice rank three must spend 946 HP');
                assert.strictEqual(summon.fetchMp(), 827, 'Shade Sacrifice has no MP cost');

                summon.skillReuseUntil.delete(4707);
                summon.setHp(946);
                await cast(1015);
                assert.strictEqual(partyMember.actor.fetchHp(), 759, 'Shade Sacrifice must fail when its cost would kill Nightshade');
                assert.strictEqual(summon.fetchHp(), 946);
            } finally {
                clearTimeout(session.pvpFlagTimer);
                invoke('GameServer/Effects/EffectTicker').clearAll(opponent.actor);
            }
        } else {
            await cast(0x24);
            for (const enemy of [target, nearby]) {
                assert(enemy.effects.toxic_smoke, 'Toxic Smoke must poison enemies in its area');
                assert.deepStrictEqual(enemy.effects.toxic_smoke.dot, { count: 10, intervalMs: 3000, damage: 48 });
                assert(enemy.effectTimers.toxic_smoke, 'Toxic Smoke must schedule damage ticks');
            }
            assert(!distant.effects?.toxic_smoke, 'Toxic Smoke must respect its 200-unit radius');
            assert.strictEqual(summon.fetchMp(), 902, 'Toxic Smoke rank 7 must consume 98 MP');
            await new Promise(resolve => setTimeout(resolve, 3100));
            for (const enemy of [target, nearby]) {
                assert.strictEqual(enemy.fetchMaxHp() - enemy.fetchHp(), 48, 'Toxic Smoke must deal its first real damage tick');
                invoke('GameServer/Effects/EffectTicker').clearAll(enemy);
                enemy.automation.stopReplenish();
            }
            const hpBeforeBurst = target.fetchHp();
            const nearbyHpBeforeBurst = nearby.fetchHp();
            const mpBeforeBurst = summon.fetchMp();
            const corpse = npc(1, 195003, loc);
            corpse.setHp(0);
            corpse.state.setDead(true);
            World.npc.spawns.push(corpse);
            World.indexSpawnsInGrid?.();
            session.actor.setDestId(corpse.fetchId());
            try {
                await cast(0x27);
                assert(target.fetchHp() < hpBeforeBurst, 'Parasite Burst must damage living enemies around the corpse');
                assert(nearby.fetchHp() < nearbyHpBeforeBurst, 'Parasite Burst must hit nearby enemies');
                assert.strictEqual(distant.fetchHp(), distant.fetchMaxHp(), 'Parasite Burst must respect its radius');
                assert.strictEqual(corpse.fetchHp(), 0, 'Parasite Burst must use the corpse as its center, not damage it');
                assert(!World.npc.spawns.includes(corpse), 'Parasite Burst must consume its corpse');
                assert.strictEqual(corpse.corpseDecayState, 'removed');
                assert.strictEqual(summon.fetchMp(), mpBeforeBurst - 98, 'Parasite Burst rank 7 must consume 98 MP');
            } finally {
                corpse.destructor(session);
            }
        }
    } finally {
        Math.random = savedRandom;
        for (const enemy of [target, nearby, distant]) {
            invoke('GameServer/Effects/EffectTicker').clearAll(enemy);
            enemy.destructor(session);
        }
    }
}

(async () => {
    const summonKat = buildSkill(1111, 1);
    const backpack = new Backpack({ paperdoll: Array.from({ length: 16 }, () => ({})), items: [] });
    backpack.items = [item(1, 1458, 3)];
    const session = sessionFor(backpack, summonKat);
    const attack = new Attack();
    World.npc = { spawns: [], grid: {}, nextId: 9000000 };

    await withFastTimers((realSetTimeout) => new Promise((resolve) => {
        attack.remoteHit(session, session.actor, summonKat);
        realSetTimeout(resolve, 20);
    }));

    assert.strictEqual(World.npc.spawns.length, 1, 'Summon Kat should spawn one servitor NPC');
    assert.strictEqual(World.npc.spawns[0].fetchSelfId(), 12006, 'Summon Kat level 1 should spawn sourced npcId 12006');
    assert.strictEqual(World.npc.spawns[0].fetchOwnerId(), session.actor.fetchId(), 'summoned servitor should keep owner id');
    assert.strictEqual(World.npc.spawns[0].fetchIsSummon(), true, 'summoned servitor should be marked as summon');
    assert.strictEqual(World.npc.spawns[0].fetchIsKillable(), true, 'an active servitor can take damage');
    assert.strictEqual(session.actor.summon, World.npc.spawns[0], 'actor should retain active summon reference');
    assert.strictEqual(World.npc.spawns[0].controlMode, 'follow', 'summoned servitor should enter native follow mode on spawn');
    assert.strictEqual(World.npc.spawns[0].followOwner, true, 'summoned servitor should follow owner by default');
    assert.strictEqual(World.npc.spawns[0].fetchStateRun(), true, 'summoned servitor should run rather than use its sourced walk speed');
    assert.strictEqual(backpack.fetchItemFromSelfId(1458), undefined, 'Summon Kat should consume sourced D crystal count');
    assert.strictEqual(session.actor.fetchMp(), 61, 'Summon Kat should consume sourced MP');
    assert(session.packets.some((packet) => packet[0] === 0x16), 'Summon Kat should broadcast NpcInfo for the servitor');
    World.npc.spawns[0].destructor(session);

    const botBackpack = new Backpack({ paperdoll: Array.from({ length: 16 }, () => ({})), items: [] });
    const botSummonSession = sessionFor(botBackpack, summonKat);
    botSummonSession.accountId = 'bot_summoner_test';
    botSummonSession.botSession = true;
    World.npc = { spawns: [], grid: {}, nextId: 9000001 };
    await withFastTimers((realSetTimeout) => new Promise((resolve) => {
        attack.remoteHit(botSummonSession, botSummonSession.actor, summonKat);
        realSetTimeout(resolve, 20);
    }));
    assert.strictEqual(World.npc.spawns.length, 1, 'a bot should summon without carrying crystals');
    assert.strictEqual(botBackpack.fetchItemFromSelfId(1458), undefined, 'a bot summon should not consume crystals');
    assert.strictEqual(botSummonSession.actor.fetchMp(), 61, 'a bot summon should still consume MP');
    World.npc.spawns[0].destructor(botSummonSession);

    const spoofedBackpack = new Backpack({ paperdoll: Array.from({ length: 16 }, () => ({})), items: [] });
    const spoofedBotNameSession = sessionFor(spoofedBackpack, summonKat);
    spoofedBotNameSession.accountId = 'bot_spoofed_player';
    World.npc = { spawns: [], grid: {}, nextId: 9000002 };
    await withFastTimers((realSetTimeout) => new Promise((resolve) => {
        attack.remoteHit(spoofedBotNameSession, spoofedBotNameSession.actor, summonKat);
        realSetTimeout(resolve, 20);
    }));
    assert.strictEqual(World.npc.spawns.length, 0,
        'a real session whose username starts with bot_ must not bypass summon crystal validation');
    assert.strictEqual(spoofedBotNameSession.actor.fetchMp(), 100,
        'a rejected spoofed bot summon must not consume MP');

    const actionPet = npc(12077, 9000007);
    actionPet.model.isPet = true;
    actionPet.model.isSummon = true;
    actionPet.model.ownerId = session.actor.fetchId();
    session.actor.summon = null;
    session.actor.pet = actionPet;
    World.npc = { spawns: [actionPet], grid: {}, nextId: 9000008 };
    BasicAction(session, session.actor, { actionId: 0x0f });
    assert.strictEqual(actionPet.controlMode, 'follow', 'legacy pet follow action 15 should be handled');
    BasicAction(session, session.actor, { actionId: 0x11 });
    assert.strictEqual(actionPet.controlMode, 'idle', 'legacy pet cancel action 17 should be handled');
    session.actor.summon = { state: { fetchDead: () => true } };
    assert.strictEqual(SummonControl.activeSummon(session.actor), actionPet, 'live pet should remain controllable when a stale dead summon reference exists');

    const disconnectedLifetimeSummon = { timer: {}, state: { fetchDead: () => false } };
    assert.doesNotThrow(() => SummonControl.tickLifetime({ actor: null }, session.actor, disconnectedLifetimeSummon),
        'a queued summon lifetime tick must be harmless after its owner disconnects');

    const originalNpcSkillsForNpc = NpcSkills.forNpc;
    let clearedCooldownSummonTimers = 0;
    NpcSkills.forNpc = () => [{ fetchSelfId: () => 4230 }];
    try {
        session.packets.length = 0;
        SummonControl.useSkillAction(session, session.actor, {
            canUseSkill: () => false,
            attack: { clearTimers() { clearedCooldownSummonTimers += 1; } },
            automation: { abortAll() { throw new Error('a skill on reuse must not abort summon automation'); } }
        }, 0x20);
        assert.strictEqual(clearedCooldownSummonTimers, 0, 'a summon skill on reuse must preserve the active cast timers');
        assert(session.packets.some((packet) => packet[0] === 0x25), 'a summon skill on reuse should return ActionFailed');
    } finally {
        NpcSkills.forNpc = originalNpcSkillsForNpc;
    }

    actionPet.destructor(session);
    session.actor.pet = null;

    session.actor.summon = null;
    session.summon = null;
    session.pet = null;
    const striderItem = item(990059, 4422, 1);
    session.actor.backpack.items.push(striderItem);
    const oldPersistenceMode = session.persistenceMode;
    session.persistenceMode = 'ephemeral';
    World.npc = { spawns: [], grid: {}, nextId: 990060 };
    session.actor.backpack.spawnPetFromItem(session, { itemObjectId: 990059, npcId: 12526 });
    const strider = session.actor.pet;
    assert(strider, 'persistent strider spawned');
    session.actor.state.setCasts(false);
    BasicAction(session, session.actor, { actionId: 0x26 });
    assert.strictEqual(session.actor.mounted, true, 'strider mount action should set mounted state');
    assert.strictEqual(World.npc.spawns.includes(strider), false, 'mounted strider should be removed from the visible NPC world');
    assert.strictEqual(SummonControl.activeSummon(session.actor), null, 'mounted strider should not accept off-world pet control actions');
    BasicAction(session, session.actor, { actionId: 0x26 });
    assert.strictEqual(session.actor.mounted, false, 'second mount action should dismount');
    assert.strictEqual(World.npc.spawns.includes(strider), false, 'dismount returns the strider to its control item');
    assert.strictEqual(session.actor.pet, null);
    await strider.teardownTail;
    assert.strictEqual(striderItem.petInUse, false);
    session.persistenceMode = oldPersistenceMode;

    const corpseBackpack = new Backpack({ paperdoll: Array.from({ length: 16 }, () => ({})), items: [] });
    corpseBackpack.items = [item(9, 1459, 2)];
    const corpseSession = sessionFor(corpseBackpack, buildSkill(1129, 1));
    const corpse = npc(1, 9000008);
    corpse.state.setDead(true);
    World.npc = { spawns: [corpse], grid: {}, nextId: 9000009 };
    const corpseSummon = SkillEffects.execute(corpseSession, corpseSession.actor, corpse, buildSkill(1129, 1), { attack });
    assert(corpseSummon.summon, 'Summon Reanimated Man should create a servitor from a dead NPC');
    assert.strictEqual(World.npc.spawns.some((spawn) => spawn.fetchId() === corpse.fetchId()), false, 'corpse summon should consume the source corpse');
    corpseSummon.summon.destructor(corpseSession);

    const deadPet = npc(12077, 9000009);
    deadPet.model.isPet = true;
    deadPet.model.isSummon = true;
    deadPet.model.ownerId = session.actor.fetchId();
    deadPet.state.setDead(true);
    deadPet.setHp(0);
    World.npc.spawns = [deadPet];
    World.user = { sessions: [session] };
    assert.strictEqual(SummonControl.revivePet(session, deadPet), true, 'dead pet should revive through the native summon lifecycle');
    assert.strictEqual(deadPet.state.fetchDead(), false, 'pet revival should clear its dead state');
    assert.strictEqual(deadPet.fetchHp(), deadPet.fetchMaxHp(), 'pet revival should restore its HP before resuming control');
    assert.strictEqual(deadPet.controlMode, 'follow', 'revived pet should resume following its owner');
    deadPet.destructor(session);

    const hungryPet = npc(12077, 9000011);
    hungryPet.model.isPet = true;
    hungryPet.model.isSummon = true;
    hungryPet.model.ownerId = session.actor.fetchId();
    hungryPet.fetchCurrentFeed = () => 100;
    hungryPet.fetchMaxFeed = () => 248;
    session.actor.pet = hungryPet;
    World.npc = { spawns: [hungryPet], grid: {}, nextId: 9000012 };
    BasicAction(session, session.actor, { actionId: 0x13 });
    assert.strictEqual(session.actor.pet, hungryPet, 'hungry pet should not be returned to its control item');
    hungryPet.fetchCurrentFeed = () => 248;
    BasicAction(session, session.actor, { actionId: 0x13 });
    assert.strictEqual(session.actor.pet, null, 'fed pet should return to its control item through action 19');

    const feedingPet = npc(12077, 9000013);
    feedingPet.model.isPet = true;
    feedingPet.model.isSummon = true;
    feedingPet.model.ownerId = session.actor.fetchId();
    feedingPet.petData = { currentFeed: 100, maxFeed: 248, feedNormal: 2, feedBattle: 5 };
    feedingPet.fetchCurrentFeed = () => feedingPet.petData.currentFeed;
    feedingPet.fetchMaxFeed = () => feedingPet.petData.maxFeed;
    feedingPet.setCurrentFeed = (value) => { feedingPet.petData.currentFeed = value; };
    session.actor.pet = feedingPet;
    World.npc = { spawns: [feedingPet], grid: {}, nextId: 9000014 };
    SummonControl.tickPetFeed(session, session.actor, feedingPet);
    assert.strictEqual(feedingPet.fetchCurrentFeed(), 98, 'idle pet hunger should decrease by its sourced normal-feed cost every tick');
    assert.strictEqual(feedingPet.fetchStateRun(), false, 'hungry pet should switch to walking');
    feedingPet.controlMode = 'attack';
    feedingPet.state.setHits(true);
    SummonControl.tickPetFeed(session, session.actor, feedingPet);
    assert.strictEqual(feedingPet.fetchCurrentFeed(), 93, 'pet hunger should use its sourced battle-feed cost while attacking');
    feedingPet.destructor(session);

    const noCrystalBackpack = new Backpack({ paperdoll: Array.from({ length: 16 }, () => ({})), items: [] });
    noCrystalBackpack.items = [item(2, 1458, 2)];
    const noCrystalSession = sessionFor(noCrystalBackpack, summonKat);
    World.npc = { spawns: [], grid: {}, nextId: 9000010 };

    await withFastTimers((realSetTimeout) => new Promise((resolve) => {
        attack.remoteHit(noCrystalSession, noCrystalSession.actor, summonKat);
        realSetTimeout(resolve, 20);
    }));
    assert.strictEqual(World.npc.spawns.length, 0, 'summon should not spawn without required crystals');
    assert.strictEqual(noCrystalBackpack.fetchItemFromSelfId(1458).fetchAmount(), 2, 'failed summon should not consume crystals');
    assert.strictEqual(noCrystalSession.actor.fetchMp(), 100, 'failed summon should not consume MP');

    const classSummonIds = [13, 25, 283, 299, 301, 1111, 1128, 1129, 1154, 1225, 1226, 1227, 1228, 1276, 1277, 1278, 1331, 1332, 1333, 1334, 7030, 7031, 7032];
    for (const selfId of classSummonIds) {
        const summonSkill = buildSkill(selfId, 1);
        const itemId = summonSkill.fetchItemConsumeId();
        const itemCount = summonSkill.fetchItemConsumeCount();
        const summonBackpack = new Backpack({ paperdoll: Array.from({ length: 16 }, () => ({})), items: [] });
        if (itemId && itemCount) summonBackpack.items = [item(10000 + selfId, itemId, itemCount)];
        const summonSession = sessionFor(summonBackpack, summonSkill, { mp: 10000 });
        const corpseTarget = [1129, 1154, 1334].includes(selfId) ? npc(1, 110000 + selfId) : summonSession.actor;
        corpseTarget.state?.setDead?.(true);
        World.npc = { spawns: corpseTarget === summonSession.actor ? [] : [corpseTarget], grid: {}, nextId: 120000 + selfId };
        const outcome = SkillEffects.execute(summonSession, summonSession.actor, corpseTarget, summonSkill, { attack });
        assert(outcome.summon, `${summonSkill.fetchName()} should spawn through the summon template fallback when needed`);
        outcome.summon.destructor(summonSession);
    }

    // Issue #113: a fallback keeps the requested NPC id but silently copies a
    // weaker template's stats. Check both exact data coverage and real spawns.
    // Anchors: Lisvus fdc7e33, datapack/sql/npc.sql (level, HP, MP, P.Atk, P.Def, M.Atk, M.Def).
    const phantomStatAnchors = new Map([
        [12447, [60, 4887, 1327, 860, 368, 478, 345]],
        [12455, [76, 6876, 1972, 1614, 534, 994, 500]],
        [12456, [60, 4887, 1327, 860, 368, 478, 345]],
        [12464, [76, 6876, 1972, 1614, 534, 994, 500]],
        [12503, [42, 1992, 679, 342, 215, 152, 202]],
        [12538, [76, 5157, 1972, 1775, 534, 994, 500]],
        [13165, [58, 5778, 1251, 313, 349, 428, 327]],
        [13174, [76, 8595, 1972, 577, 534, 994, 500]]
    ]);
    const phantomSkills = [
        [1128, 18, [4233]], [1228, 18, [4260]], [1278, 14, [4138, 4259]], [1333, 10, [4705, 4706, 4707]]
    ];
    for (const [selfId, rankCount, expectedSkills] of phantomSkills) {
        const skillData = DataCache.skills.find((entry) => entry.selfId === selfId);
        assert.strictEqual(skillData.levels.length, rankCount);
        for (const levelData of skillData.levels) {
            const label = `summon skill ${selfId} level ${levelData.level}`;
            const templates = DataCache.npcs.filter((entry) => entry.selfId === levelData.npcId);
            assert.strictEqual(templates.length, 1, `${label} must have exactly one matching NPC template`);
            const template = templates[0];
            const summonSkill = buildSkill(selfId, levelData.level);
            const summonBackpack = new Backpack({ paperdoll: Array.from({ length: 16 }, () => ({})), items: [] });
            summonBackpack.items = [item(20000 + selfId, summonSkill.fetchItemConsumeId(), summonSkill.fetchItemConsumeCount())];
            // The owner's level is deliberately 40; summon stats come from the learned skill.
            const summonSession = sessionFor(summonBackpack, summonSkill, { mp: 10000 });
            World.npc = { spawns: [], grid: {}, nextId: 130000 + selfId };
            const outcome = SkillEffects.execute(summonSession, summonSession.actor, summonSession.actor, summonSkill, { attack });
            const summoned = outcome.summon;
            assert(summoned, `${label} must spawn`);
            try {
                assert.strictEqual(summoned.fetchSelfId(), levelData.npcId, label);
                assert.strictEqual(summoned.fetchName(), template.template.name, label);
                const skills = NpcSkills.forNpc(summoned);
                for (const id of expectedSkills) {
                    const ability = skills.find(entry => entry.fetchSelfId() === id);
                    assert(ability, `${label} must have skill ${id}`);
                    let expectedRank = id === 4233 ? 1 : Math.floor(summoned.fetchLevel() / 10);
                    if (selfId === 1333) expectedRank = Math.min(3, Math.ceil(levelData.level / 3));
                    assert.strictEqual(ability.fetchLevel(), expectedRank,
                        `${label} must have the sourced rank of skill ${id}`);
                }
                if (selfId === 1333) assert.strictEqual(summoned.fetchLevel(), 56 + 2 * levelData.level, label);
                if (selfId === 1128) assert.strictEqual(EffectStats.add(summoned, 'absorbDam'), 15, label);
                const stats = [summoned.fetchLevel(), summoned.fetchMaxHp(), summoned.fetchMaxMp(),
                    summoned.fetchPAtk(), summoned.fetchPDef(), summoned.fetchMAtk(), summoned.fetchMDef()];
                assert.deepStrictEqual(stats, [template.template.level, Math.round(template.vitals.maxHp), template.vitals.maxMp,
                    template.stats.pAtk, template.stats.pDef, template.stats.mAtk, template.stats.mDef], label);
                if (phantomStatAnchors.has(levelData.npcId)) {
                    assert.deepStrictEqual(stats, phantomStatAnchors.get(levelData.npcId), `${label} must retain sourced C4 stats`);
                }
                if (levelData.level === skillData.levels.length) await checkPhantomActions(summonSession, summoned, selfId);
            } finally {
                summoned.destructor(summonSession);
            }
        }
    }

    const upkeepBackpack = new Backpack({ paperdoll: Array.from({ length: 16 }, () => ({})), items: [] });
    upkeepBackpack.items = [item(29, 1458, 2)];
    const upkeepSkill = buildSkill(1111, 3);
    const upkeepSession = sessionFor(upkeepBackpack, upkeepSkill);
    World.npc = { spawns: [], grid: {}, nextId: 9000015 };
    await withFastTimers((realSetTimeout) => new Promise((resolve) => {
        attack.remoteHit(upkeepSession, upkeepSession.actor, upkeepSkill);
        realSetTimeout(resolve, 20);
    }));
    const upkeepSummon = upkeepSession.actor.summon;
    clearInterval(upkeepSummon.timer.summonLifetime);
    upkeepSummon.summonTimeRemaining = 1000;
    upkeepSummon.summonNextItemConsumeTime = 500;
    SummonControl.tickLifetime(upkeepSession, upkeepSession.actor, upkeepSummon);
    assert.strictEqual(upkeepBackpack.fetchItemFromSelfId(1458), undefined, 'servitor upkeep should consume the sourced ongoing crystal count at its lifetime checkpoint');
    assert.strictEqual(upkeepSession.actor.summon, upkeepSummon, 'servitor should remain active while the ongoing crystal cost can be paid');
    upkeepSummon.summonTimeRemaining = 100;
    SummonControl.tickLifetime(upkeepSession, upkeepSession.actor, upkeepSummon);
    assert.strictEqual(upkeepSession.actor.summon, null, 'servitor should auto-unsummon when its sourced lifetime expires');

    const cubicBackpack = new Backpack({ paperdoll: Array.from({ length: 16 }, () => ({})), items: [] });
    cubicBackpack.items = [item(30, 1458, 5)];
    const cubicSkill = buildSkill(1279, 1);
    const cubicSession = sessionFor(cubicBackpack, cubicSkill);
    SkillEffects.execute(cubicSession, cubicSession.actor, cubicSession.actor, cubicSkill);
    assert.strictEqual(cubicSession.actor.cubics.size, 1, 'Summon Binding Cubic should create a cubic instance instead of a servitor NPC');
    assert.strictEqual(cubicSession.actor.cubics.get(6).skillId, 1279, 'Binding Cubic should retain its sourced cubic id and summon skill');
    assert.strictEqual(cubicBackpack.fetchItemFromSelfId(1458), undefined, 'Summon Binding Cubic should consume sourced crystals');
    clearTimeout(cubicSession.actor.cubics.get(6).expireTimer);
    clearInterval(cubicSession.actor.cubics.get(6).actionTimer);

    const lifeCubicBackpack = new Backpack({ paperdoll: Array.from({ length: 16 }, () => ({})), items: [] });
    lifeCubicBackpack.items = [item(31, 1458, 6)];
    const lifeCubicSkill = buildSkill(67, 1);
    const lifeCubicSession = sessionFor(lifeCubicBackpack, lifeCubicSkill);
    let lifeCubicHp = 20;
    lifeCubicSession.actor.fetchHp = () => lifeCubicHp;
    lifeCubicSession.actor.setHp = (value) => { lifeCubicHp = value; };
    SkillEffects.execute(lifeCubicSession, lifeCubicSession.actor, lifeCubicSession.actor, lifeCubicSkill);
    const lifeCubic = lifeCubicSession.actor.cubics.get(3);
    CubicControl.act(lifeCubicSession, lifeCubicSession.actor, lifeCubic);
    await new Promise((resolve) => setImmediate(resolve));
    assert(lifeCubicHp > 20, 'Life Cubic should periodically heal its owner with sourced Cubic Heal power');
    const healAnimation = lifeCubicSession.packets.find((packet) => packet[0] === 0x48 && packet.readInt32LE(9) === 4051);
    assert(healAnimation, 'Life Cubic must broadcast MagicSkillUse to animate its heal');
    assert.strictEqual(healAnimation.readInt32LE(1), lifeCubicSession.actor.fetchId());
    assert.strictEqual(healAnimation.readInt32LE(5), lifeCubicSession.actor.fetchId());
    assert.strictEqual(healAnimation.readInt32LE(17), 0, 'Cubic effects cast instantly');
    assert.strictEqual(healAnimation.readInt32LE(21), 0, 'Cubic proc must not show an owner skill cooldown');
    assert(lifeCubicSession.packets.some((packet) => packet[0] === 0x76), 'Life Cubic proc should broadcast MagicSkillLaunched');
    clearTimeout(lifeCubic.expireTimer);
    clearInterval(lifeCubic.actionTimer);

    const massCubicBackpack = new Backpack({ paperdoll: Array.from({ length: 16 }, () => ({})), items: [] });
    massCubicBackpack.items = [item(32, 1458, 20)];
    const massCubicSkill = buildSkill(1328, 1);
    const massCubicSession = sessionFor(massCubicBackpack, massCubicSkill);
    const massCubicCompanion = sessionFor(new Backpack({ paperdoll: Array.from({ length: 16 }, () => ({})), items: [] }), massCubicSkill);
    massCubicCompanion.actor.fetchId = () => 2000093;
    massCubicCompanion.followPlayerSession = massCubicSession;
    massCubicCompanion.partyCompanion = true;
    registerSessions([massCubicSession, massCubicCompanion]);
    SkillEffects.execute(massCubicSession, massCubicSession.actor, massCubicSession.actor, massCubicSkill);
    assert.strictEqual(massCubicSession.actor.cubics.get(1).sourceId, massCubicSession.actor.fetchId(), 'Mass Storm Cubic should retain the caster as cubic source');
    assert.strictEqual(massCubicCompanion.actor.cubics.get(1).sourceId, massCubicSession.actor.fetchId(), 'Mass Storm Cubic should apply the cubic to each active party companion');
    assert.strictEqual(massCubicBackpack.fetchItemFromSelfId(1458), undefined, 'Mass Storm Cubic should consume the sourced crystals only once for the whole party');
    [massCubicSession.actor, massCubicCompanion.actor].forEach((member) => {
        clearTimeout(member.cubics.get(1).expireTimer);
        clearInterval(member.cubics.get(1).actionTimer);
    });

    const cubicPvpSession = sessionFor(new Backpack({ paperdoll: Array.from({ length: 16 }, () => ({})), items: [] }), summonKat, { destId: 3000002 });
    const cubicPvpTargetSession = sessionFor(new Backpack({ paperdoll: Array.from({ length: 16 }, () => ({})), items: [] }), summonKat);
    cubicPvpTargetSession.actor.fetchId = () => 3000002;
    cubicPvpTargetSession.actor.fetchPvpFlag = () => 1;
    World.user = { sessions: [cubicPvpSession, cubicPvpTargetSession] };
    assert.strictEqual(await CubicControl.selectedEnemy(cubicPvpSession, cubicPvpSession.actor), cubicPvpTargetSession.actor, 'offensive cubic should accept a flagged PvP target inside the sourced 900 range');
    const originalExecute = SkillEffects.execute;
    try {
        SkillEffects.execute = () => ({ damage: 0 });
        for (const [id, procId] of [[1, 4049], [2, 4050], [4, 4052], [5, 4053], [6, 4164], [7, 4165], [8, 4166]]) {
            const cubic = { id, level: 1, activationChance: 100, power: 282 };
            cubicPvpSession.actor.cubics = new Map([[id, cubic]]);
            cubicPvpSession.packets.length = 0;
            CubicControl.act(cubicPvpSession, cubicPvpSession.actor, cubic);
            await new Promise((resolve) => setImmediate(resolve));
            const [animation, launched] = cubicPvpSession.packets;
            assert.strictEqual(animation[0], 0x48, `Cubic ${id} must start its animation before launch`);
            assert.strictEqual(animation.readInt32LE(1), cubicPvpSession.actor.fetchId());
            assert.strictEqual(animation.readInt32LE(5), cubicPvpTargetSession.actor.fetchId());
            const actualProcId = animation.readInt32LE(9);
            assert(id === 5 ? [4053, 4054, 4055].includes(actualProcId) : actualProcId === procId);
            assert.strictEqual(animation.readInt32LE(13), 1);
            assert.strictEqual(animation.readInt32LE(17), 0);
            assert.strictEqual(animation.readInt32LE(21), 0);
            assert.strictEqual(launched[0], 0x76);
            assert.strictEqual(launched.readInt32LE(5), actualProcId);
        }
    } finally {
        SkillEffects.execute = originalExecute;
    }
    cubicPvpTargetSession.actor.setLocXYZ({ locX: 2500, locY: 2000, locZ: -50 });
    assert.strictEqual(await CubicControl.selectedEnemy(cubicPvpSession, cubicPvpSession.actor), null, 'offensive cubic should reject targets outside the sourced 900 range');

    const queenCat = buildSkill(1331, 1);
    const queenBackpack = new Backpack({ paperdoll: Array.from({ length: 16 }, () => ({})), items: [] });
    queenBackpack.items = [item(3, 1459, 1)];
    const queenSession = sessionFor(queenBackpack, queenCat);
    World.npc = { spawns: [], grid: {}, nextId: 9000020 };

    await withFastTimers((realSetTimeout) => new Promise((resolve) => {
        attack.remoteHit(queenSession, queenSession.actor, queenCat);
        realSetTimeout(resolve, 20);
    }));

    assert.strictEqual(World.npc.spawns.length, 1, 'third-class cat servitor should spawn even when exact stats template is missing');
    assert.strictEqual(World.npc.spawns[0].fetchSelfId(), 13137, 'Summon Queen of Cat should preserve sourced requested npcId');
    assert.strictEqual(World.npc.spawns[0].fetchName(), 'Queen of Cat', 'fallback summon should use skill-derived display name');
    assert.strictEqual(queenBackpack.fetchItemFromSelfId(1459), undefined, 'Summon Queen of Cat should consume sourced B crystal count');
    World.npc.spawns[0].destructor(queenSession);

    const controlBackpack = new Backpack({ paperdoll: Array.from({ length: 16 }, () => ({})), items: [] });
    controlBackpack.items = [item(4, 1458, 3)];
    const controlSession = sessionFor(controlBackpack, summonKat);
    World.user = { sessions: [controlSession] };
    World.npc = { spawns: [], grid: {}, nextId: 9000030 };
    World.items = { spawns: [], nextId: 9500000 };

    await withFastTimers((realSetTimeout) => new Promise((resolve) => {
        attack.remoteHit(controlSession, controlSession.actor, summonKat);
        realSetTimeout(resolve, 20);
    }));

    const summon = controlSession.actor.summon;
    Select(controlSession, controlSession.actor, { id: summon.fetchId() });
    await new Promise((resolve) => setTimeout(resolve, 10));
    Select(controlSession, controlSession.actor, { id: summon.fetchId() });
    await new Promise((resolve) => setTimeout(resolve, 10));
    assert(controlSession.packets.some((packet) => packet[0] === 0xb0), 'second click on owned servitor should open PetStatusShow');
    assert(controlSession.packets.some((packet) => packet[0] === 0xb1), 'owned servitor window should receive PetInfo before opening');
    assert(controlSession.packets.some((packet) => packet[0] === 0xb5), 'owned servitor window should receive PetStatusUpdate before opening');
    controlSession.packets = [];
    summon.setHp(summon.fetchHp() - 1);
    summon.broadcastVitals();
    assert(controlSession.packets.some((packet) => packet[0] === 0xb5), 'summon vitality changes should refresh the owner PetStatusUpdate');

    summon.setCollectiveAtkSpd(2000);
    summon.setCollectivePAtk(40);
    const target = npc(1, 9100000, { locX: summon.fetchLocX(), locY: summon.fetchLocY(), locZ: summon.fetchLocZ() });
    target.setMaxHp(100000);
    target.setHp(100000);
    target.setCollectivePDef(1);
    World.npc.spawns.push(target);
    World.indexSpawnsInGrid?.();
    summon.controlMode = 'attack';
    summon.followOwner = false;
    assert.doesNotThrow(() => SummonControl.attackTick(controlSession, summon, null),
        'a queued summon attack with a missing target must stop safely');
    assert.strictEqual(summon.controlMode, 'idle', 'a missing summon target must stop the attack mode');
    controlSession.actor.setDestId(target.fetchId());
    const targetHp = target.fetchHp();
    const savedRandom = Math.random;
    Math.random = () => 0.5;

    await new Promise((resolve) => {
        BasicAction(controlSession, controlSession.actor, { actionId: 0x16 });
        setTimeout(resolve, 700);
    });
    Math.random = savedRandom;

    assert(target.fetchHp() < targetHp, 'servitor attack action should damage selected attackable NPC');
    assert(controlSession.packets.some((packet) => packet[0] === 0x05), 'servitor attack should broadcast an Attack packet');

    target.state.setDead(true);
    SummonControl.attackTick(controlSession, summon, target);
    assert.strictEqual(summon.controlMode, 'follow', 'servitor should return to follow mode when its target dies');
    assert.strictEqual(summon.followOwner, true, 'servitor should resume following its owner after target death');

    target.state.setDead(false);
    target.setLocXYZ({ locX: summon.fetchLocX() + 900, locY: summon.fetchLocY(), locZ: summon.fetchLocZ() });
    SummonControl.attack(controlSession, controlSession.actor, summon);
    await new Promise(resolve => setImmediate(resolve));
    assert.strictEqual(summon.automation.moveInterpolation?.followTarget, target,
        'native summon attack must chase the live target');
    SummonControl.startFollowOwner(controlSession, controlSession.actor, summon);
    assert.strictEqual(summon.automation.moveInterpolation, null,
        'returning to a nearby owner must cancel the previous chase immediately');
    assert.strictEqual(summon.state.fetchHits(), false, 'returning to follow must release the previous attack state');
    assert.strictEqual(summon.state.inMotion(), false, 'a nearby owner must not leave stale attack movement running');
    assert(controlSession.packets.at(-1)[0] === 0x47,
        'cancelling a chase near the owner must also stop the client movement');

    BasicAction(controlSession, controlSession.actor, { actionId: 0x17 });
    assert.strictEqual(summon.controlMode, 'idle', 'servitor cancel action should stop attack mode');

    BasicAction(controlSession, controlSession.actor, { actionId: 0x34 });
    assert.strictEqual(controlSession.actor.summon, null, 'servitor unsummon action should clear owner summon reference');
    assert.strictEqual(World.npc.spawns.some((spawn) => spawn.fetchId() === summon.fetchId()), false, 'servitor unsummon action should remove summon from world');
    target.destructor(controlSession);

    const rechargeBackpack = new Backpack({ paperdoll: Array.from({ length: 16 }, () => ({})), items: [] });
    rechargeBackpack.items = [item(5, 1458, 3)];
    const boxerSession = sessionFor(rechargeBackpack, buildSkill(1226, 1), { mp: 100 });
    World.user = { sessions: [boxerSession] };
    World.npc = { spawns: [], grid: {}, nextId: 9000040 };

    await withFastTimers((realSetTimeout) => new Promise((resolve) => {
        attack.remoteHit(boxerSession, boxerSession.actor, buildSkill(1226, 1));
        realSetTimeout(resolve, 20);
    }));

    const boxer = boxerSession.actor.summon;
    boxerSession.actor.setMp(20);
    boxer.setCollectiveCastSpd(2000);
    boxer.setMp(1000);
    await withFastTimers((realSetTimeout) => new Promise((resolve) => {
        BasicAction(boxerSession, boxerSession.actor, { actionId: 0x2d });
        realSetTimeout(resolve, 20);
    }));
    assert(boxerSession.actor.fetchMp() > 20, 'Unicorn Boxer pet action should recharge owner MP with npc skill 4025');
    assert(boxerSession.packets.some((packet) => packet[0] === 0x48), 'servitor skill action should broadcast MagicSkillUse');
    BasicAction(boxerSession, boxerSession.actor, { actionId: 0x34 });

    const hatchling = npc(12311, 9100010, { locX: 1000, locY: 2000, locZ: -50 });
    hatchling.model.isPet = true;
    hatchling.model.isSummon = true;
    hatchling.model.ownerId = boxerSession.actor.fetchId();
    hatchling.setCollectiveCastSpd(2000);
    hatchling.setMp(1000);
    const hatchlingTarget = npc(1, 9100011, { locX: 1010, locY: 2000, locZ: -50 });
    hatchlingTarget.setMaxHp(100000);
    hatchlingTarget.setHp(100000);
    assert.deepStrictEqual(
        NpcSkills.forNpc(hatchling).map((skill) => skill.fetchSelfId()).filter((id) => [4710, 4711].includes(id)),
        [4710, 4711],
        'Wind Hatchling should load both sourced special skills'
    );
    boxerSession.actor.pet = hatchling;
    boxerSession.actor.setDestId(hatchlingTarget.fetchId());
    World.npc = { spawns: [hatchling, hatchlingTarget], grid: {}, nextId: 9100012 };
    World.indexSpawnsInGrid?.();
    const packetCount = boxerSession.packets.length;
    await withFastTimers((realSetTimeout) => new Promise((resolve) => {
        BasicAction(boxerSession, boxerSession.actor, { actionId: 1003 });
        realSetTimeout(resolve, 20);
    }));
    assert(boxerSession.packets.slice(packetCount).some((packet) => packet[0] === 0x48), 'Wind Hatchling Wild Stun action should resolve to sourced NPC skill 4710');
    hatchling.destructor(boxerSession);
    hatchlingTarget.destructor(boxerSession);

    const merrow = npc(12490, 9100020, { locX: 1000, locY: 2000, locZ: -50 });
    merrow.model.isSummon = true;
    merrow.model.ownerId = boxerSession.actor.fetchId();
    merrow.model.summonSkillId = 1277;
    merrow.setCollectiveCastSpd(2000);
    merrow.setCollectiveMAtk(1000);
    merrow.setMp(1000);
    const merrowTarget = npc(1, 9100021, { locX: 1010, locY: 2000, locZ: -50 });
    merrowTarget.setMaxHp(100000);
    merrowTarget.setHp(100000);
    merrowTarget.setCollectiveMDef(1);
    const merrowAreaTarget = npc(1, 9100022, { locX: 1020, locY: 2000, locZ: -50 });
    merrowAreaTarget.setMaxHp(100000);
    merrowAreaTarget.setHp(100000);
    merrowAreaTarget.setCollectiveMDef(1);
    assert(NpcSkills.forNpc(merrow).some((skill) => skill.fetchSelfId() === 4137), 'Unicorn Merrow should gain Hydro Screw from its originating summon skill');
    boxerSession.actor.summon = merrow;
    boxerSession.actor.pet = null;
    boxerSession.actor.setDestId(merrowTarget.fetchId());
    World.npc = { spawns: [merrow, merrowTarget, merrowAreaTarget], grid: {}, nextId: 9100023 };
    World.indexSpawnsInGrid?.();
    const merrowPacketCount = boxerSession.packets.length;
    const savedMerrowRandom = Math.random;
    Math.random = () => 0;
    await withFastTimers((realSetTimeout) => new Promise((resolve) => {
        BasicAction(boxerSession, boxerSession.actor, { actionId: 0x2b });
        realSetTimeout(resolve, 20);
    }));
    Math.random = savedMerrowRandom;
    assert(boxerSession.packets.slice(merrowPacketCount).some((packet) => packet[0] === 0x48), 'Unicorn Merrow Hydro Screw action should cast the fallback summon skill');
    assert(merrowTarget.fetchHp() < merrowTarget.fetchMaxHp(), 'Hydro Screw should damage its selected primary target');
    assert(merrowAreaTarget.fetchHp() < merrowAreaTarget.fetchMaxHp(), 'Hydro Screw should damage nearby NPCs in its sourced 200 radius');
    merrow.destructor(boxerSession);
    merrowTarget.destructor(boxerSession);
    merrowAreaTarget.destructor(boxerSession);

    const bigBoom = npc(12187, 9100030);
    bigBoom.model.isSummon = true;
    bigBoom.model.summonSkillId = 301;
    bigBoom.setCollectiveMAtk(1000);
    bigBoom.setCollectiveCastSpd(2000);
    bigBoom.setMp(1000);
    const bigBoomTarget = npc(1, 9100031);
    bigBoomTarget.setMaxHp(100000);
    bigBoomTarget.setHp(100000);
    bigBoomTarget.setCollectiveMDef(1);
    boxerSession.actor.summon = bigBoom;
    boxerSession.actor.setDestId(bigBoomTarget.fetchId());
    World.npc = { spawns: [bigBoom, bigBoomTarget], grid: {}, nextId: 9100032 };
    World.indexSpawnsInGrid?.();
    BasicAction(boxerSession, boxerSession.actor, { actionId: 0x16 });
    assert.notStrictEqual(bigBoom.controlMode, 'attack', 'Big Boom should reject generic pet attack and use only Boom Attack');
    const bigBoomHp = bigBoom.fetchHp();
    const savedBigBoomRandom = Math.random;
    Math.random = () => 0;
    await withFastTimers((realSetTimeout) => new Promise((resolve) => {
        BasicAction(boxerSession, boxerSession.actor, { actionId: 0x2c });
        realSetTimeout(resolve, 20);
    }));
    Math.random = savedBigBoomRandom;
    assert(bigBoomTarget.fetchHp() < bigBoomTarget.fetchMaxHp(), 'Boom Attack should damage nearby enemies through its aura target');
    assert.strictEqual(bigBoom.fetchHp(), bigBoomHp, 'Boom Attack should not damage the summoner itself');
    bigBoom.destructor(boxerSession);
    bigBoomTarget.destructor(boxerSession);

    const soulless = npc(12070, 990050);
    soulless.model.isSummon = true;
    soulless.model.summonSkillId = 1278;
    soulless.setCollectiveMAtk(1000);
    soulless.setCollectiveCastSpd(2000);
    soulless.setMp(1000);
    const smokeTarget = npc(1, 990051);
    smokeTarget.setCollectiveMDef(1);
    boxerSession.actor.summon = soulless;
    boxerSession.actor.setDestId(smokeTarget.fetchId());
    World.npc = { spawns: [soulless, smokeTarget], grid: {}, nextId: 990052 };
    World.indexSpawnsInGrid?.();
    const savedSmokeRandom = Math.random;
    Math.random = () => 0;
    await withFastTimers((realSetTimeout) => new Promise((resolve) => {
        BasicAction(boxerSession, boxerSession.actor, { actionId: 0x24 });
        realSetTimeout(resolve, 20);
    }));
    Math.random = savedSmokeRandom;
    assert(smokeTarget.effects.toxic_smoke, 'Soulless Toxic Smoke should apply its poison DOT effect to the selected target');

    // Native summon skill landing must attribute zero-damage hostility to the
    // owner, including resisted debuffs, and wake the victim's defending party.
    {
        const Threats = invoke('GameServer/Bot/AI/BotPvpThreats');
        const Memory = invoke('GameServer/Bot/AI/BotEnemyMemory');
        const Life = invoke('GameServer/Bot/Population/BotLifeState');
        const BotAI = invoke('GameServer/Bot/BotAI');
        const Flag = invoke('GameServer/Actor/PvpFlag');
        const saved = { execute: SkillEffects.execute, remember: Life.rememberEnemies,
            promote: BotAI.promoteForPlayerInteraction, mark: Flag.mark, peace: utils.isInPeaceZone };
        const victim = sessionFor(new Backpack({ items: [] }), null);
        victim.actor.fetchId = () => 2000091;
        victim.actor.fetchPvpFlag = () => 1;
        victim.accountId = 'bot_summon_pvp_victim';
        victim.actor.session = victim;
        victim.aiActive = true;
        const ally = sessionFor(new Backpack({ items: [] }), null);
        ally.actor.fetchId = () => 2000092;
        ally.actor.session = ally;
        ally.accountId = 'bot_summon_pvp_ally';
        ally.aiActive = true;
        ally.partyCompanion = true;
        ally.followPlayerSession = victim;
        boxerSession.actor.session = boxerSession;
        soulless.fetchOwnerId = () => boxerSession.actor.fetchId();
        boxerSession.actor.setDestId(victim.actor.fetchId());
        const previousPvpWorld = World.user;
        // Canonical registration is the native owner/party source. Assigning
        // an array alone intentionally cannot resurrect an actor membership.
        registerSessions([boxerSession, victim, ally]);
        for (const member of [boxerSession, victim, ally]) {
            assert.strictEqual(World.registeredActorById(member.actor.fetchId()).actor, member.actor);
            assert.strictEqual(World.registeredActorById(member.actor.fetchId()).session, member);
        }
        const wakes = [], flags = [], landings = [];
        try {
            utils.isInPeaceZone = () => false;
            Life.rememberEnemies = () => Promise.resolve(true);
            BotAI.promoteForPlayerInteraction = member => { wakes.push(member); return true; };
            Flag.mark = (ownerSession, owner) => { flags.push({ ownerSession, owner }); };
            for (const resisted of [false, true]) {
                soulless.skillReuseUntil.delete(4259);
                victim.pvpAggressors = new Map(); ally.pvpAggressors = new Map();
                victim.pvpEnemyMemory = []; victim.lastPvpWakeAt = ally.lastPvpWakeAt = 0;
                wakes.length = flags.length = landings.length = 0;
                SkillEffects.execute = (_s, source, target, skill) => {
                    landings.push({ source, target, skillId: skill.fetchSelfId() });
                    return { damage: 0, applied: !resisted, resisted };
                };
                await withFastTimers(realSetTimeout => new Promise(resolve => {
                    assert(SummonControl.useSkillAction(boxerSession, boxerSession.actor, soulless, 0x24));
                    realSetTimeout(resolve, 20);
                }));
                assert.deepStrictEqual(landings, [{ source: soulless, target: victim.actor, skillId: 4259 }]);
                assert.deepStrictEqual(flags, [{ ownerSession: boxerSession, owner: boxerSession.actor }],
                    'a summon debuff must flag its owner through the real skill landing path');
                assert(victim.pvpAggressors.has(boxerSession.actor.fetchId()));
                assert(ally.pvpAggressors.has(boxerSession.actor.fetchId()));
                assert(wakes.includes(victim) && wakes.includes(ally));
                assert.strictEqual(Memory.entries(victim)[0].id, boxerSession.actor.fetchId());
                assert.strictEqual(Memory.entries(victim)[0].kills, 0);
            }
            const neutralNpc = npc(1, 990053);
            assert.strictEqual(attack.recordPlayerAggression(boxerSession, neutralNpc, victim.actor), false,
                'an unowned NPC must not flag the player whose session transported its action');
            neutralNpc.destructor(boxerSession);
            assert.strictEqual(Threats.character(soulless), boxerSession.actor);
        } finally {
            SkillEffects.execute = saved.execute; Life.rememberEnemies = saved.remember;
            BotAI.promoteForPlayerInteraction = saved.promote; Flag.mark = saved.mark;
            utils.isInPeaceZone = saved.peace;
            World.user = previousPvpWorld;
        }
    }
    // A servitor's poison is its hit while its owner, in the world, has it out;
    // after the unsummon its next tick is nobody's: the servitor gains no hate,
    // the monster still loses the HP (C4: the effect outlives its caster).
    {
        const EffectTicker = invoke('GameServer/Effects/EffectTicker');
        const EffectStore = invoke('GameServer/Effects/EffectStore');
        const previousWorld = World.user;
        registerSessions([boxerSession]);
        const poisoned = npc(1, 990055);
        poisoned.setHp(1000);
        // The cast relay SummonControl.useSkillAction builds: its body is the servitor.
        const relay = { actor: soulless, dataSendToMe() {}, dataSendToMeAndOthers() {} };
        const smoke = (key) => EffectTicker.applyDot(relay, soulless, poisoned, EffectStore.apply(poisoned, {
            key, id: 4259, level: 1, type: 'debuff', dot: { damage: 10, count: 1, intervalMs: 5 }, durationMs: 50 }));
        const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
        try {
            smoke('held_smoke');
            await wait(30);
            const held = poisoned.getHating(soulless);
            assert(held > 0, 'a held servitor\'s poison tick is its hit');
            SummonControl.unsummon(boxerSession, boxerSession.actor, soulless);
            smoke('gone_smoke');
            await wait(30);
            assert.strictEqual(poisoned.getHating(soulless), held, 'an unsummoned servitor\'s tick gains it no hate');
            assert.strictEqual(poisoned.fetchHp(), 980, 'the poison still takes its HP');
        } finally {
            poisoned.destructor(boxerSession);
            World.user = previousWorld;
        }
    }
    soulless.destructor(boxerSession);
    smokeTarget.destructor(boxerSession);

    const kai = npc(12187, 990040);
    kai.model.isSummon = true;
    kai.model.summonSkillId = 1276;
    const kaiShield = NpcSkills.forNpc(kai).find((skill) => skill.fetchSelfId() === 4378);
    assert(kaiShield, 'Kai the Cat should resolve Self Damage Shield from its originating summon skill');
    SkillEffects.execute(boxerSession, kai, kai, kaiShield, { attack });
    assert.strictEqual(EffectStats.add(kai, 'reflectDam'), 20, 'Self Damage Shield should grant sourced 20% reflected damage');
    const reflectedAttacker = npc(1, 990041);
    reflectedAttacker.setHp(1000);
    kai.setHp(1000);
    World.npc = { spawns: [kai, reflectedAttacker], grid: {}, nextId: 990042 };
    attack.hit(boxerSession, reflectedAttacker, kai, 100);
    assert.strictEqual(reflectedAttacker.fetchHp(), 980, 'Self Damage Shield should reflect sourced damage to an NPC attacker');
    kai.destructor(boxerSession);
    reflectedAttacker.destructor(boxerSession);

    // Targeted summon skills (e.g. 0x2f Steal Blood) must enforce cast range and
    // schedule approach when out of range, cancelling cleanly on stop/unsummon.
    {
        const State = invoke('GameServer/Model/State');
        const savedFetchNpc = World.fetchNpc;
        const corruptedTpl = DataCache.npcs.find((n) => n.selfId === 12194);
        assert.ok(corruptedTpl, 'Corrupted Man (12194) template exists');
        const rangedSummon = new Npc(990040, {
            ...utils.crushOb(corruptedTpl),
            locX: 0, locY: 0, locZ: 0,
            ownerId: 2000040,
            isSummon: true
        });
        rangedSummon.setMp(500);
        const targetMob = {
            x: 400, y: 0, z: 0,
            dead: false,
            state: new State(),
            effects: {},
            fetchId: () => 1000040,
            fetchLocX() { return this.x; },
            fetchLocY() { return this.y; },
            fetchLocZ() { return this.z; },
            fetchRadius: () => 10,
            fetchAttackable: () => true,
            isDead() { return this.dead; }
        };
        let remoteHits = 0;
        let approachCalls = 0;
        let lastApproachCallback = null;
        rangedSummon.attack = {
            clearTimers() {},
            remoteHit: () => { remoteHits += 1; }
        };
        rangedSummon.automation = {
            abortAll() {},
            stopReplenish() {},
            destructor() {},
            scheduleAction(_session, _src, _dst, _range, cb) {
                approachCalls += 1;
                lastApproachCallback = cb;
                return true;
            }
        };
        const owner = {
            summon: rangedSummon,
            fetchId: () => 2000040,
            fetchDestId: () => targetMob.fetchId(),
            fetchLocX: () => 0, fetchLocY: () => 0, fetchLocZ: () => 0,
            isDead: () => false
        };
        const packets = [];
        const testSession = {
            actor: owner,
            accountId: 'headless_1',
            dataSendToMe(p) { packets.push(p); },
            dataSendToMeAndOthers() {}
        };
        owner.session = testSession;
        World.fetchNpc = async () => targetMob;
        try {
            // Positive control: target within Steal Blood cast range (400u <= 600u) casts immediately.
            targetMob.x = 400;
            assert.strictEqual(SummonControl.useSkillAction(testSession, owner, rangedSummon, 0x2f), true);
            await new Promise((resolve) => setImmediate(resolve));
            assert.strictEqual(remoteHits, 1, 'Steal Blood (0x2f) must cast when target is within 600u range');

            // Pre-resolve stop() race: stopping before target lookup resolves cancels cast completely.
            remoteHits = 0;
            approachCalls = 0;
            assert.strictEqual(SummonControl.useSkillAction(testSession, owner, rangedSummon, 0x2f), true);
            SummonControl.stop(testSession, rangedSummon);
            await new Promise((resolve) => setImmediate(resolve));
            assert.strictEqual(remoteHits, 0, 'pre-resolve stop() must prevent immediate cast');
            assert.strictEqual(approachCalls, 0, 'pre-resolve stop() must prevent scheduling approach');

            // Out of range: target at 1800u (> 600u) must schedule approach instead of immediate remoteHit.
            remoteHits = 0;
            approachCalls = 0;
            lastApproachCallback = null;
            targetMob.x = 1800;
            assert.strictEqual(SummonControl.useSkillAction(testSession, owner, rangedSummon, 0x2f), true);
            await new Promise((resolve) => setImmediate(resolve));
            assert.strictEqual(remoteHits, 0,
                'Steal Blood (0x2f) must not call remoteHit immediately at 1800u');
            assert.ok(approachCalls >= 1,
                'Steal Blood (0x2f) must schedule approach via automation.scheduleAction when out of range');

            // Arrival while still out of range must reject with ActionFailed instead of casting.
            packets.length = 0;
            assert.strictEqual(typeof lastApproachCallback, 'function');
            lastApproachCallback();
            assert.strictEqual(remoteHits, 0, 'arrival while still out of cast range must not cast');
            assert.ok(packets.some((p) => p[0] === 0x25), 'out-of-range arrival must send ActionFailed');

            // Arrival after stepping into cast range (1300 -> 1800 = 500u <= 600u) casts cleanly.
            approachCalls = 0;
            lastApproachCallback = null;
            rangedSummon.setLocXYZ({ locX: 0, locY: 0, locZ: 0 });
            assert.strictEqual(SummonControl.useSkillAction(testSession, owner, rangedSummon, 0x2f), true);
            await new Promise((resolve) => setImmediate(resolve));
            rangedSummon.setLocXYZ({ locX: 1300, locY: 0, locZ: 0 });
            lastApproachCallback();
            assert.strictEqual(remoteHits, 1, 'arrival within cast range must execute remoteHit');

            // Cancelling via stop/new command before arrival must prevent stale approach callback from casting.
            remoteHits = 0;
            approachCalls = 0;
            lastApproachCallback = null;
            rangedSummon.setLocXYZ({ locX: 0, locY: 0, locZ: 0 });
            assert.strictEqual(SummonControl.useSkillAction(testSession, owner, rangedSummon, 0x2f), true);
            await new Promise((resolve) => setImmediate(resolve));
            SummonControl.stop(testSession, rangedSummon);
            rangedSummon.setLocXYZ({ locX: 1300, locY: 0, locZ: 0 });
            lastApproachCallback();
            assert.strictEqual(remoteHits, 0, 'cancelled summon skill approach must not cast on late arrival');

            // Target dying before arrival (even within cast range) must not cast on arrival.
            approachCalls = 0;
            lastApproachCallback = null;
            rangedSummon.setLocXYZ({ locX: 0, locY: 0, locZ: 0 });
            assert.strictEqual(SummonControl.useSkillAction(testSession, owner, rangedSummon, 0x2f), true);
            await new Promise((resolve) => setImmediate(resolve));
            rangedSummon.setLocXYZ({ locX: 1300, locY: 0, locZ: 0 });
            targetMob.dead = true;
            targetMob.state.setDead(true);
            lastApproachCallback();
            assert.strictEqual(remoteHits, 0, 'summon skill approach must not cast if target died before arrival');
        } finally {
            World.fetchNpc = savedFetchNpc;
            rangedSummon.destructor(testSession);
        }
    }

    // Servitors broadcasting Attack (0x05) via SummonControl must schedule
    // AutoAttackStop (0x2c) on idle expiry and cancel it cleanly on unsummon/destructor.
    {
        const State = invoke('GameServer/Model/State');
        const Formulas = invoke('GameServer/Formulas');
        const saved = {
            now: Date.now,
            setTimeout: global.setTimeout,
            clearTimeout: global.clearTimeout,
            hitChance: Formulas.calcHitChance,
            worldNpc: World.npc
        };
        const timers = new Map();
        let now = 5000;
        const advance = (ms) => {
            const end = now + ms;
            const nextDue = () => [...timers].filter(([, t]) => t.at <= end).sort((a, b) => a[1].at - b[1].at)[0];
            for (let next = nextDue(); next; next = nextDue()) {
                const [id, timer] = next;
                now = timer.at;
                timers.delete(id);
                timer.fn();
            }
            now = end;
        };
        try {
            Date.now = () => now;
            global.setTimeout = (fn, ms) => {
                const id = { unref() {} };
                timers.set(id, { fn, at: now + ms });
                return id;
            };
            global.clearTimeout = (id) => timers.delete(id);
            Formulas.calcHitChance = () => true;

            const summonTpl = DataCache.npcs.find((n) => n.selfId === 12194)
                || DataCache.npcs.find((n) => n.template?.kind === 'Summon');
            assert.ok(summonTpl, 'Summon template exists');
            const stanceSummon = new Npc(990042, {
                ...utils.crushOb(summonTpl),
                locX: 0, locY: 0, locZ: 0,
                ownerId: 2000042,
                isSummon: true
            });
            stanceSummon.automation = { abortAll() {}, stopReplenish() {}, destructor() {} };
            stanceSummon.attack = { clearTimers() {}, queueTimer(fn, ms) { setTimeout(fn, ms); }, hit() {} };
            const packets = [];
            const owner = {
                summon: stanceSummon,
                fetchId: () => 2000042,
                fetchLocX: () => 0, fetchLocY: () => 0, fetchLocZ: () => 0,
                isDead: () => false
            };
            const stanceSession = {
                actor: owner,
                accountId: 'headless_1',
                dataSendToMe: (p) => packets.push(p),
                dataSendToMeAndOthers: (p) => packets.push(p)
            };
            owner.session = stanceSession;
            stanceSummon.session = stanceSession;
            World.npc = { spawns: [stanceSummon], grid: {}, nextId: 990043 };

            const mob = {
                dead: false,
                hp: 500,
                state: new State(),
                effects: {},
                fetchId: () => 1000042,
                fetchLocX: () => 25, fetchLocY: () => 0, fetchLocZ: () => 0,
                fetchRadius: () => 10,
                fetchAttackable: () => true,
                fetchHp() { return this.hp; },
                fetchCollectivePDef: () => 50,
                fetchLevel: () => 20,
                isDead() { return this.dead; },
                receiveDamage() {}
            };

            // Positive control: active attack emits Attack (0x05) without premature AutoAttackStop (0x2c).
            stanceSummon.controlMode = 'attack';
            stanceSummon.attackTarget = mob;
            SummonControl.attackTick(stanceSession, stanceSummon, mob);
            assert.ok(packets.some((p) => p[0] === 0x05 && p.readInt32LE(1) === stanceSummon.fetchId()),
                'servitor attack emits 0x05 Attack');
            assert.strictEqual(
                packets.filter((p) => p[0] === 0x2c && p.readInt32LE(1) === stanceSummon.fetchId()).length,
                0,
                'no premature AutoAttackStop while fighting living target'
            );

            // Target dies, servitor stops, and 16s pass -> AutoAttackStop (0x2c) must be broadcast.
            mob.dead = true;
            mob.hp = 0;
            mob.state.setDead(true);
            SummonControl.attackTick(stanceSession, stanceSummon, mob);
            SummonControl.stop(stanceSession, stanceSummon);
            advance(16000);
            const stopCount = packets.filter((p) => p[0] === 0x2c && p.readInt32LE(1) === stanceSummon.fetchId()).length;
            assert.strictEqual(stopCount, 1,
                'servitor must broadcast AutoAttackStop (0x2c) after leaving combat');

            // Relayed mob attack through a bystander session that later disconnects still delivers 0x2c via live owner session.
            const savedWorldUser = World.user;
            try {
                const relayedSummon = new Npc(990044, {
                    ...utils.crushOb(summonTpl),
                    locX: 0, locY: 0, locZ: 0,
                    ownerId: owner.fetchId(),
                    isSummon: true
                });
                const bystanderPackets = [];
                const bystanderSession = {
                    actor: { fetchId: () => 2000099 },
                    socket: { destroyed: false },
                    dataSendToMeAndOthers: (p) => bystanderPackets.push(p)
                };
                registerSessions([stanceSession]);
                const packetsBeforeRelay = packets.length;
                invoke('GameServer/Actor/CombatStance').scheduleIdleStop(bystanderSession, relayedSummon);
                bystanderSession.socket.destroyed = true;
                advance(16000);
                assert.strictEqual(
                    packets.slice(packetsBeforeRelay).filter((p) => p[0] === 0x2c && p.readInt32LE(1) === relayedSummon.fetchId()).length,
                    1,
                    'disconnecting a relayed bystander session must not drop servitor AutoAttackStop for the live owner'
                );
                assert.strictEqual(bystanderPackets.length, 0, 'destroyed bystander session must not receive AutoAttackStop');
                relayedSummon.destructor(stanceSession);
            } finally {
                World.user = savedWorldUser;
            }

            // Unsummoning before idle stance expiry cancels the timer so no post-DeleteOb 0x2c fires.
            mob.dead = false;
            mob.hp = 500;
            mob.state.setDead(false);
            stanceSummon.controlMode = 'attack';
            SummonControl.attackTick(stanceSession, stanceSummon, mob);
            SummonControl.unsummon(stanceSession, owner, stanceSummon);
            const packetsAfterUnsummon = packets.length;
            advance(16000);
            assert.strictEqual(
                packets.slice(packetsAfterUnsummon).filter((p) => p[0] === 0x2c && p.readInt32LE(1) === stanceSummon.fetchId()).length,
                0,
                'unsummoning servitor must cancel pending idle AutoAttackStop timer'
            );
        } finally {
            Date.now = saved.now;
            global.setTimeout = saved.setTimeout;
            global.clearTimeout = saved.clearTimeout;
            Formulas.calcHitChance = saved.hitChance;
            World.npc = saved.worldNpc;
        }
    }

    // Npc.hit must report post-Transfer-Pain damage in monsterHit (36), send
    // summon/pet hit messages instead of monsterHit (36) when a summon/pet is hit,
    // and never send monsterHit (36) to the player when a confused NPC hits another NPC.
    {
        const EffectStore = invoke('GameServer/Effects/EffectStore');
        const ConsoleText = invoke('GameServer/ConsoleText');
        const State = invoke('GameServer/Model/State');
        const readSystemDamage = (packet) => packet.readInt32LE(21);
        const mobTpl = DataCache.npcs.find((n) => n.selfId === 93);
        const mob = new Npc(1000041, { ...utils.crushOb(mobTpl), locX: 0, locY: 0, locZ: 0 });
        const setupPair = (withTransferPain, { isPet = false } = {}) => {
            const packets = [];
            const pairSummon = {
                hp: 500,
                maxHp: 500,
                effects: {},
                state: new State(),
                fetchId: () => 990041,
                fetchOwnerId: () => 2000041,
                fetchIsSummon: () => !isPet,
                fetchIsPet: () => isPet,
                fetchKind: () => (isPet ? 'Pet' : 'Summon'),
                fetchLocX: () => 20, fetchLocY: () => 0, fetchLocZ: () => 0,
                fetchHp() { return this.hp; },
                fetchMaxHp() { return this.maxHp; },
                setHp(v) { this.hp = v; },
                isDead() { return this.hp <= 0; },
                broadcastVitals() {}
            };
            const master = {
                hp: 1000,
                maxHp: 1000,
                cp: 0,
                maxCp: 0,
                effects: {},
                state: new State(),
                summon: isPet ? null : pairSummon,
                pet: isPet ? pairSummon : null,
                fetchId: () => 2000041,
                fetchName: () => 'headless-char-41',
                fetchLocX: () => 0, fetchLocY: () => 0, fetchLocZ: () => 0,
                fetchHp() { return this.hp; },
                fetchMaxHp() { return this.maxHp; },
                setHp(v) { this.hp = v; },
                fetchCp() { return this.cp; },
                fetchMaxCp() { return this.maxCp; },
                setCp(v) { this.cp = v; },
                fetchPvpFlag: () => 0,
                setPvpFlag() {},
                fetchKarma: () => 0,
                fetchClanId: () => 0,
                isDead() { return this.hp <= 0; },
                statusUpdateVitals() {},
                automation: { replenishVitals() {}, abortAll() {} },
                attack: {}
            };
            const pairSession = {
                actor: master,
                accountId: 'headless_1',
                dataSendToMe: (pkt) => packets.push(pkt),
                dataSendToOthers: () => {},
                dataSendToMeAndOthers: (pkt) => packets.push(pkt)
            };
            master.session = pairSession;
            if (withTransferPain) {
                EffectStore.apply(master, { key: 'transfer_pain', id: 1262, type: 'buff', stats: { transDam: 50 }, durationMs: 60000 });
            }
            return { master, summon: pairSummon, session: pairSession, packets };
        };

        try {
            // Positive control: without Transfer Pain, monsterHit reports full 100 damage.
            const plain = setupPair(false);
            mob.hit(plain.session, plain.master, 100);
            assert.strictEqual(plain.master.hp, 900, 'master loses full 100 HP without Transfer Pain');
            const plainMsgs = plain.packets.filter((p) => p[0] === 0x64 && p.readInt32LE(1) === ConsoleText.caption.monsterHit);
            assert.strictEqual(plainMsgs.length, 1, 'monsterHit sent without Transfer Pain');
            assert.strictEqual(readSystemDamage(plainMsgs[0]), 100, 'monsterHit reports 100 without Transfer Pain');

            // With 50% Transfer Pain, master loses 50 HP and monsterHit reports 50.
            const tp = setupPair(true);
            mob.hit(tp.session, tp.master, 100);
            assert.strictEqual(tp.master.hp, 950, 'Transfer Pain splits 50 HP to master');
            assert.strictEqual(tp.summon.hp, 450, 'Transfer Pain splits 50 HP to summon');
            const tpMsgs = tp.packets.filter((p) => p[0] === 0x64 && p.readInt32LE(1) === ConsoleText.caption.monsterHit);
            assert.strictEqual(tpMsgs.length, 1, 'master receives monsterHit under Transfer Pain');
            assert.strictEqual(readSystemDamage(tpMsgs[0]), 50,
                'monsterHit (36) must report post-Transfer-Pain damage received by master');

            // Direct hit on servitor: sends summonHit (1027) instead of monsterHit (36).
            const sumCase = setupPair(false);
            mob.hit(sumCase.session, sumCase.summon, 80);
            assert.strictEqual(sumCase.summon.hp, 420, 'summon takes 80 damage');
            assert.strictEqual(sumCase.master.hp, 1000, 'master takes 0 damage on direct summon hit');
            assert.strictEqual(
                sumCase.packets.filter((p) => p[0] === 0x64 && p.readInt32LE(1) === ConsoleText.caption.monsterHit).length,
                0,
                'owner must not receive monsterHit (36) when a summon is hit'
            );
            const summonMsgs = sumCase.packets.filter((p) => p[0] === 0x64 && p.readInt32LE(1) === 1027);
            assert.strictEqual(summonMsgs.length, 1, 'owner receives summonHit (1027) on direct summon hit');
            assert.strictEqual(readSystemDamage(summonMsgs[0]), 80, 'summonHit (1027) reports 80 damage');

            // Direct hit on pet: sends petHit (1016) instead of monsterHit (36).
            const petCase = setupPair(false, { isPet: true });
            mob.hit(petCase.session, petCase.summon, 60);
            assert.strictEqual(petCase.summon.hp, 440, 'pet takes 60 damage');
            assert.strictEqual(
                petCase.packets.filter((p) => p[0] === 0x64 && p.readInt32LE(1) === ConsoleText.caption.monsterHit).length,
                0,
                'owner must not receive monsterHit (36) when a pet is hit'
            );
            const petMsgs = petCase.packets.filter((p) => p[0] === 0x64 && p.readInt32LE(1) === 1016);
            assert.strictEqual(petMsgs.length, 1, 'owner receives petHit (1016) on direct pet hit');
            assert.strictEqual(readSystemDamage(petMsgs[0]), 60, 'petHit (1016) reports 60 damage');

            // Confused mob hitting another mob must not send monsterHit (36) to the player session.
            const confusedCase = setupPair(false);
            const victimMob = new Npc(1000042, { ...utils.crushOb(mobTpl), locX: 15, locY: 0, locZ: 0 });
            victimMob.setHp(500);
            EffectStore.apply(mob, { key: 'confusion', id: 1163, type: 'debuff', durationMs: 30000, confusionMobOnly: true });
            mob.confusionTarget = victimMob;
            mob.hit(confusedCase.session, victimMob, 40);
            assert.strictEqual(victimMob.fetchHp(), 460, 'confused mob damages other mob');
            assert.strictEqual(
                confusedCase.packets.filter((p) => p[0] === 0x64 && p.readInt32LE(1) === ConsoleText.caption.monsterHit).length,
                0,
                'player session must not receive monsterHit (36) on confused-NPC hit'
            );
            EffectStore.remove(mob, 'confusion');
            delete mob.confusionTarget;
            victimMob.destructor(confusedCase.session);
            invoke('GameServer/Actor/CombatStance').clear(plain.master);
            invoke('GameServer/Actor/CombatStance').clear(tp.master);
        } finally {
            mob.destructor({ dataSendToMeAndOthers() {} });
        }
    }

    // C4 servitor EXP penalty in NpcDied (active servitor consumes configured share; dead/siege/none take 0%).
    {
        const NpcDied = invoke('GameServer/Actor/Generics/NpcDied');
        const Generics = invoke('GameServer/Actor/Generics');
        const savedExpReward = Generics.experienceReward;
        const savedRemoveNpc = World.removeNpc;
        const savedSessions = World.user.sessions;
        const awarded = [];
        Generics.experienceReward = (_session, _actor, exp, sp) => { awarded.push({ exp, sp }); };
        World.removeNpc = () => {};
        const makeKillCase = (summon) => {
            awarded.length = 0;
            const killer = {
                summon,
                pet: null,
                automation: { abortAll() {} },
                fetchId: () => 500001,
                fetchName: () => 'headless-char-summoner',
                fetchLevel: () => 40,
                fetchLocX: () => 100,
                fetchLocY: () => 100,
                fetchLocZ: () => 0,
                fetchIsOnline: () => true,
                isDead: () => false
            };
            const killerSession = {
                actor: killer,
                dataSendToMe() {},
                dataSendToMeAndOthers() {}
            };
            const mob = {
                fetchId: () => 600001,
                fetchTemplateId: () => 20001,
                fetchName: () => 'TestMob',
                fetchLevel: () => 40,
                fetchLocX: () => 120,
                fetchLocY: () => 100,
                fetchLocZ: () => 0,
                fetchAcquiredExp: () => 1000,
                fetchRewardSp: () => 100,
                fetchIsPet: () => false,
                fetchIsSummon: () => false,
                fetchIsRaidBoss: () => false
            };
            World.user.sessions = [killerSession];
            NpcDied(killerSession, killer, mob);
            return awarded[0];
        };
        try {
            const baseline = makeKillCase(null);
            assert.ok(baseline && baseline.exp > 0, 'positive control: no-servitor kill awards positive EXP');

            const katSummon = { fetchSummonSkillId: () => 1111, isDead: () => false, state: { fetchDead: () => false } };
            const withKat = makeKillCase(katSummon);
            assert.ok(Math.abs(withKat.exp - baseline.exp * 0.7) < 1e-6,
                `Summon Kat the Cat (1111) must apply 30% EXP penalty (got ${withKat.exp} vs ${baseline.exp * 0.7})`);
            assert.strictEqual(withKat.sp, baseline.sp, 'servitor EXP penalty must not reduce SP');

            const deadKat = { fetchSummonSkillId: () => 1111, isDead: () => true, state: { fetchDead: () => true } };
            const withDeadKat = makeKillCase(deadKat);
            assert.strictEqual(withDeadKat.exp, baseline.exp, 'dead servitor must apply 0% EXP penalty');

            const siegeGolem = { fetchSummonSkillId: () => 13, isDead: () => false, state: { fetchDead: () => false } };
            const withSiege = makeKillCase(siegeGolem);
            assert.strictEqual(withSiege.exp, baseline.exp, 'Summon Siege Golem (13) must apply 0% EXP penalty');
        } finally {
            Generics.experienceReward = savedExpReward;
            World.removeNpc = savedRemoveNpc;
            World.user.sessions = savedSessions;
        }
    }

    console.log('Summon runtime checks passed');
})().then(() => {
    fs.rmSync(fixture.directory, { recursive: true, force: true });
}).catch((err) => {
    fs.rmSync(fixture.directory, { recursive: true, force: true });
    console.error(err);
    process.exit(1);
});
