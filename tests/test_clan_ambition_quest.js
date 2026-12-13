const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { DatabaseSync } = require('node:sqlite');
process.env.L2NODE_PROGRESSION_RATE = 'x1';
require('../src/Global');

const Database = invoke('Database');
const World = invoke('GameServer/World/World');
const Clan = invoke('GameServer/Clan/ClanService');
const Quests = invoke('GameServer/Quest/QuestService');
const Ambition = invoke('GameServer/Clan/ClanAmbitionService');
const Bot = invoke('GameServer/Bot/AI/ClanAmbitionQuestAI');
const PartyAwareness = invoke('GameServer/Bot/AI/PartyAwareness');
const Rules = require('../src/GameServer/Clan/ClanAmbitionRules');
const { ID, NPC, MOB, ITEM } = Rules;
const cost = require('../src/GameServer/Clan/ClanRules').LEVEL_REQUIREMENTS[4].sp;
const reward = Math.round(Rules.SP_REWARD * Quests.questRates().questSp);
const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'l2-clan-ambition-'));
const filename = path.join(directory, 'world.sqlite');
let nextObjectId = 1000000;

function npc(selfId, location = 0) {
    const objectId = nextObjectId++;
    return {
        x: location, dead: false, hp: 100,
        fetchId: () => objectId, fetchSelfId: () => selfId, fetchName: () => String(selfId),
        fetchLocX() { return this.x; }, fetchLocY: () => 0, fetchLocZ: () => 0,
        isDead() { return this.dead; }, fetchHp() { return this.hp; }, fetchMaxHp: () => 100
    };
}

function makeSession(id, clanId, sp) {
    const actor = {
        ...npc(0), fetchId: () => id, fetchClanId: () => clanId,
        fetchLevel: () => 69, fetchExp: () => 100, fetchClassId: () => 2, fetchMp: () => 100, fetchMaxMp: () => 100,
        fetchIsOnline: () => true, fetchSp: () => sp, setSp: value => { sp = value; },
        state: { fetchSeated: () => false },
        automation: { replenishVitals() {} },
        backpack: {
            items: [], fetchItems() { return this.items; },
            insertItem(objectId, selfId, { amount }) {
                this.items.push({ fetchId: () => objectId, fetchSelfId: () => selfId,
                    fetchAmount: () => amount, setAmount: n => { amount = n; } });
            }
        }
    };
    return { actor, pages: [], dataSendToMe(packet) { if (typeof packet === 'string') this.pages.push(packet); }, dataSendToOthers() {} };
}

const player = makeSession(1000001, 1, 0);
const helper = { ...makeSession(1000002, 1, 0), botSession: true };
const bot = { ...makeSession(1000003, 2, cost - reward + 17), botSession: true };
const precollectedMaterials = [[ITEM.thunder, 2], [ITEM.broken, 3], [ITEM.stone, 1], [ITEM.key, 2]];
const npcIds = [...Object.values(NPC), ...Object.values(MOB), 7191];
const staticNpcs = new Map(npcIds.filter(id => !Rules.DYNAMIC_NPCS.includes(id)).map((id, i) => [id, npc(id, i * 120)]));
const find = id => staticNpcs.get(id);
const count = (session, id) => Ambition.inventoryCounts(session)[id] || 0;
const step = session => Ambition.state(session).cond;
const encounter = (session, name) => Ambition.encounters(session, Ambition.state(session).attempt, name);

function moveTo(session, target) { session.actor.x = target.x; }
async function event(session, name, target = find(Rules.TALK[name].npc)) {
    moveTo(session, target);
    session.activeNpcTalk = { selfId: target.fetchSelfId(), objectId: target.fetchId() };
    return Quests.onEvent(session, { questId: ID, name });
}
async function kill(session, target, material = 0) {
    moveTo(session, target);
    target.dead = true;
    const random = Math.random;
    const rolls = [0, material];
    Math.random = () => rolls.shift() ?? 0;
    try { await Quests.onKill(session, target, session.actor); } finally { Math.random = random; }
}
const freshMob = id => npc(id, find(id).x);

async function discardSeal(session) {
    const bag = session.actor.backpack;
    const seal = bag.items.find(item => item.fetchSelfId() === ITEM.seal);
    assert(seal);
    await Database.execute(['DELETE FROM items WHERE id = ?', [seal.fetchId()]], 'test:ambition:discard-seal');
    bag.items = bag.items.filter(item => item !== seal);
}

async function seed() {
    const db = new DatabaseSync(filename);
    db.exec(fs.readFileSync(path.resolve(__dirname, '../database/sql/sqlite.sql'), 'utf8'));
    const account = db.prepare('INSERT INTO accounts(username,password) VALUES (?,?)');
    const character = db.prepare(`INSERT INTO characters (id,username,name,classId,race,level,exp,sp,maxHp,maxMp,sex,face,hair,hairColor,locX,locY,locZ,clanId)
        VALUES (?,?,?,2,0,69,100,?,500,500,0,0,0,0,0,0,0,?)`);
    const clans = db.prepare('INSERT INTO clans(id,name,leaderId,level) VALUES (?,?,?,4)');
    clans.run(1, 'PlayerClan', player.actor.fetchId());
    clans.run(2, 'BotClan', bot.actor.fetchId());
    db.prepare(`INSERT INTO clan_simulation_clans(clanId, mode, createdAt, updatedAt, stateJson)
        VALUES (2, 'autonomous', 0, 0, ?)`).run(JSON.stringify({ mode: 'autonomous', level: 4 }));
    for (const [session, username] of [[player, 'player'], [helper, 'bot_clan_helper'], [bot, 'bot_clan_ambition']]) {
        account.run(username, 'test');
        character.run(session.actor.fetchId(), username, username, session.actor.fetchSp(), session.actor.fetchClanId());
        session.accountId = username;
    }
    db.prepare('UPDATE characters SET title = ? WHERE id = ?').run('Clan Leader', bot.actor.fetchId());
    const insertItem = db.prepare('INSERT INTO items(selfId, name, amount, characterId) VALUES (?, ?, ?, ?)');
    for (const [id, amount] of precollectedMaterials) {
        const row = insertItem.run(id, Rules.NAMES[id], amount, player.actor.fetchId());
        player.actor.backpack.insertItem(Number(row.lastInsertRowid), id, { amount });
    }
    db.prepare(`INSERT INTO bot_life_state(characterId, accountName, characterName, level, sp, phase)
        VALUES (?, ?, ?, 69, ?, 'cold')`).run(bot.actor.fetchId(), bot.accountId, bot.accountId, bot.actor.fetchSp());
    db.close();
    options.default.Database.path = filename;
    Database.init();
    World.user = { sessions: [player, helper, bot] };
    World.npc = { spawns: [...staticNpcs.values()] };
    World.spawnQuestNpc = ({ selfId, locX, ownerId, questId }) => {
        const target = npc(selfId, locX);
        target.questSpawn = { ownerId, questId };
        World.npc.spawns.push(target);
        return target;
    };
    const spawns = invoke('GameServer/World/Generics/SpawnNpcs');
    spawns.despawnQuestNpc = (_, target) => { World.npc.spawns = World.npc.spawns.filter(n => n !== target); };
    const packets = invoke('GameServer/Network/Response');
    for (const key of ['itemsList', 'statusUpdate', 'userInfo', 'pledgeShowInfoUpdate']) packets[key] = () => Buffer.alloc(0);
    packets.npcHtml = (_, html) => html;
    invoke('GameServer/Clan/ClanSocialRuntime').syncMemberships = () => {};
    PartyAwareness.partySessions = leader => leader === player ? [player, helper] : [leader];
    PartyAwareness.npcThreateningActor = () => null;
    await Clan.reload();
}

function verifyKeeperBanishment(keeper) {
    moveTo(helper, keeper);
    const teleports = [];
    const originalInvoke = global.invoke;
    const random = Math.random;
    global.invoke = key => key === 'GameServer/Actor/Generics/TeleportTo'
        ? (session, actor, coords) => {
            teleports.push({ session, coords });
            actor.x = coords.locX;
            return true;
        } : originalInvoke(key);
    Math.random = () => 0;
    try {
        Ambition.onAttack(player, keeper);
        assert.deepEqual(teleports, [], 'the player is immune even when the teleport roll would succeed');
        Ambition.onAttack(helper, keeper);
        moveTo(helper, keeper);
        Ambition.onAttack(helper, keeper);
        assert.deepEqual(teleports, [{ session: helper, coords: Rules.KEEPER_BANISHMENT }]);
        assert.equal(player.actor.x, keeper.x, 'banishing the bot leaves the player in range');
    } finally {
        global.invoke = originalInvoke;
        Math.random = random;
    }
}

async function play() {
    assert.equal(await Quests.hasTalk(helper, find(NPC.gustav)), false);
    await event(helper, 'start');
    assert.equal(count(helper, ITEM.first), 0);
    await Quests.onTalk(player, find(NPC.gustav));
    assert(player.pages.at(-1).includes('Accept the commission'));
    await event(player, 'start');
    assert.equal(step(player), 1);
    for (const [id, amount] of precollectedMaterials) {
        assert.equal(count(player, id), amount, 'starting the quest keeps materials in the backpack');
    }
    const savedMaterials = await Database.execute([
        'SELECT selfId, amount FROM items WHERE characterId = ? AND selfId <> ? ORDER BY selfId',
        [player.actor.fetchId(), ITEM.first]
    ], 'test:ambition:precollected-materials');
    assert.deepEqual(savedMaterials.map(({ selfId, amount }) => [selfId, amount]), precollectedMaterials);
    await player.questStates.get(ID).quest.onAbort(player.questStates.get(ID));
    assert.equal(count(player, ITEM.first), 0);
    assert.equal(step(player), undefined);
    await event(player, 'restore_seal');
    assert.equal(count(player, ITEM.seal), 0);
    await Promise.all([event(player, 'start'), event(player, 'start')]);
    assert.equal(count(player, ITEM.first), 1);
    assert.equal(await event(player, 'meet_martien', find(NPC.gustav)), false);
    await event(player, 'meet_martien');
    await event(player, 'eggs');
    assert.equal(step(player), 2, 'an early hand-in must leave the stage unchanged');

    const thunder = freshMob(MOB.thunder);
    await kill(helper, thunder);
    await kill(helper, thunder);
    assert.equal(count(player, ITEM.thunder), 1, 'one nearby clan party kill credits the leader once');
    assert.equal(count(helper, ITEM.thunder), 0);
    for (let i = 0; i < 10; i++) {
        await kill(player, freshMob(MOB.thunder));
        await kill(player, freshMob(MOB.drake));
    }
    assert.equal(count(player, ITEM.thunder), 10);
    await event(player, 'fritz');
    await event(player, 'fritz');
    assert.equal(count(player, ITEM.blitz), 3);
    assert.equal(encounter(player, 'fritz').length, 2);
    await kill(player, encounter(player, 'fritz')[0]);
    const savedAttempt = Ambition.state(player).attempt;
    World.npc.spawns = World.npc.spawns.filter(n => n.ambition?.attempt !== savedAttempt);
    player.questStates = new Map();
    player.questStatesLoaded = false;
    await Quests.ensureLoaded(player);
    await event(player, 'fritz');
    assert.equal(encounter(player, 'fritz').length, 1, 'recovery resummons only the outstanding wyrm');
    await kill(player, encounter(player, 'fritz')[0]);
    await event(player, 'lutz');
    for (const target of encounter(player, 'lutz')) await kill(player, target);
    await event(player, 'kurtz');
    await event(player, 'coin');
    await event(player, 'eggs');
    await event(player, 'second');
    await event(player, 'meet_smith');
    await event(player, 'recipe');
    assert.equal(count(player, ITEM.recipe), 1);
    await kill(player, freshMob(MOB.scout), 0.9);
    assert.equal(count(player, ITEM.broken), 1);
    for (let i = 0; i < 10; i++) {
        await kill(player, freshMob(MOB.soldier));
        await kill(player, freshMob(MOB.scout), 0.5);
    }
    for (const name of ['research', 'third', 'meet_rodemai', 'riddle', 'cemetery']) await event(player, name);
    await kill(player, freshMob(MOB.keeper));
    assert.equal(encounter(player, 'coffer').length, 0);
    for (let i = 0; i < Rules.KEYS; i++) {
        await kill(player, freshMob(MOB.guard));
        await kill(player, encounter(player, 'keymaster')[0]);
    }
    const keeper = freshMob(MOB.keeper);
    keeper.hp = 51;
    moveTo(player, keeper);
    Ambition.onAttack(player, keeper);
    assert.equal(encounter(player, 'keeper_guards').length, 0);
    keeper.hp = 50;
    Ambition.onAttack(player, keeper);
    assert.equal(encounter(player, 'keeper_guards').length, 4);
    verifyKeeperBanishment(keeper);
    await kill(helper, keeper);
    await kill(helper, keeper);
    const coffers = encounter(player, 'coffer');
    assert.equal(coffers.length, 1, 'the nearby leader gets one coffer when the companion kills the keeper');
    const [coffer] = coffers;
    assert.equal(coffer.x, keeper.x);
    assert.equal(await event(bot, 'coffer', coffer), false);
    await event(player, 'coffer', coffer);
    assert.equal(count(player, ITEM.key), 0);
    assert.equal(count(player, ITEM.scepter), 1);
    await event(player, 'discuss');
    await Promise.all([event(player, 'finish'), event(player, 'finish')]);
    assert.equal(count(player, ITEM.seal), 1);
    assert.equal(count(player, ITEM.recipe), 0);
    assert.equal(player.actor.fetchSp(), reward);
    const seal = player.actor.backpack.items.find(item => item.fetchSelfId() === ITEM.seal);
    const Backpack = invoke('GameServer/Actor/Backpack');
    Backpack.prototype.dropItem.call({
        fetchItemRaw: () => seal, deleteItem: () => assert.fail('the seal must not be transferable by dropping it')
    }, player, seal.fetchId(), 1, player.actor.x, 0, 0);
    const trade = invoke('GameServer/Bot/TradeService');
    assert.equal(trade.isSellableInventoryItem({ ...seal, fetchEquipped: () => false }), false);

    await discardSeal(player);
    await Quests.onTalk(player, find(NPC.gustav));
    assert.match(player.pages.at(-1), /Replace my lost Seal of Aspiration/);
    const completedAttempt = Ambition.state(player).attempt;
    await event(helper, 'restore_seal');
    assert.equal(count(helper, ITEM.seal), 0);
    await Promise.all([event(player, 'restore_seal'), event(player, 'restore_seal')]);
    assert.equal(count(player, ITEM.seal), 1);
    assert.equal(Ambition.state(player).attempt, completedAttempt);
    assert.equal(player.actor.fetchSp(), reward);
    const [savedLeader] = await Database.execute(['SELECT sp FROM characters WHERE id = ?', [player.actor.fetchId()]], 'test:ambition:restore-sp');
    assert.equal(savedLeader.sp, reward);

    const manager = invoke('GameServer/World/Generics/NpcBypasses/Clan');
    assert.equal((await manager(player, ['clan', 'level-up'])).code, 'not_enough_sp');
    assert.equal(count(player, ITEM.seal), 1);
    player.actor.setSp(cost + 42);
    const results = await Promise.all([manager(player, ['clan', 'level-up']), manager(player, ['clan', 'level-up'])]);
    assert.equal(results.filter(result => result.ok).length, 1);
    assert.equal(player.actor.fetchSp(), 42);
    assert.equal(count(player, ITEM.seal), 0);
    await event(player, 'restore_seal');
    assert.equal(count(player, ITEM.seal), 0);
}

async function activateBot() {
    const life = { phase: 'cold', activity: 'traveling', sp: bot.actor.fetchSp(), characterId: bot.actor.fetchId(),
        accountName: bot.accountId, stats: {} };
    const goalService = invoke('GameServer/Clan/ClanGoalService');
    const actions = invoke('GameServer/Clan/ClanActionService');
    const lifeState = invoke('GameServer/Bot/Population/BotLifeState');
    const population = invoke('GameServer/Bot/Population/PopulationService');
    const pvpRuntime = invoke('GameServer/Bot/Population/PvpEncounterRuntime');
    const strategy = require('../src/GameServer/Clan/ClanStrategyService');
    const projection = await goalService.clanProjectionById(2);
    const { cachedState } = lifeState;
    const { requestActivation } = population;
    const { review } = strategy;
    const now = Date.now;
    let timestamp = now();
    const encounterKey = 'ambition-activation-test';
    const pendingReviews = () => Database.execute(["SELECT id, availableAt FROM clan_actions WHERE clanId = 2 AND actionType = 'goal_plan' AND status = 'pending'"]);
    const activations = [];
    lifeState.cachedState = () => life;
    strategy.review = async () => ({ ok: true, pending: true });
    Date.now = () => timestamp;
    population.requestActivation = async (state, reason) => {
        assert.equal(state, life);
        assert.equal(reason, 'clan_ambition');
        const result = life.activity === 'traveling' || life.stats.pvpEncounter
            ? await requestActivation.call(population, state, reason) : { ok: true };
        activations.push(result.reason || 'ok');
        if (result.ok) life.phase = 'hot';
        return result;
    };
    try {
        await Promise.all([goalService.resolveClan(projection), goalService.resolveClan(projection)]);
        assert.deepEqual(activations, ['in_transit']);
        const retries = await pendingReviews();
        assert.equal(retries.length, 1);
        const [retry] = retries;
        assert(retry.availableAt > timestamp);
        assert.deepEqual(await Database.claimClanActions({ at: retry.availableAt - 1 }), []);
        timestamp = retry.availableAt;
        const [firstRetry] = await Database.claimClanActions({ at: timestamp });
        assert.equal(firstRetry.id, retry.id);
        await actions.resolveAction(firstRetry);
        assert.deepEqual(activations, ['in_transit', 'in_transit']);
        const [nextRetry] = await pendingReviews();
        assert(nextRetry.availableAt > timestamp);
        life.activity = 'hunting';
        timestamp = nextRetry.availableAt;
        life.stats.pvpEncounter = { key: encounterKey, expiresAt: timestamp + 60000 };
        pvpRuntime.pending.add(encounterKey);
        const [pvpRetry] = await Database.claimClanActions({ at: timestamp });
        await actions.resolveAction(pvpRetry);
        assert.deepEqual(activations, ['in_transit', 'in_transit', 'encounter_transition_pending']);
        const afterPvp = await pendingReviews();
        assert.equal(afterPvp.length, 1, 'a busy PvP encounter must leave a durable activation retry');
        assert(afterPvp[0].availableAt > timestamp);

        pvpRuntime.pending.delete(encounterKey);
        delete life.stats.pvpEncounter;
        timestamp = afterPvp[0].availableAt;
        const [ready] = await Database.claimClanActions({ at: timestamp });
        assert.equal(ready?.id, afterPvp[0].id, `expected the queued PvP retry, got ${ready?.actionType}`);
        await actions.resolveAction(ready);
        assert.deepEqual(activations, ['in_transit', 'in_transit', 'encounter_transition_pending', 'ok']);
        assert.deepEqual(await pendingReviews(), []);
    } finally {
        pvpRuntime.pending.delete(encounterKey);
        lifeState.cachedState = cachedState;
        population.requestActivation = requestActivation;
        strategy.review = review;
        Date.now = now;
    }
    await Database.execute(['UPDATE bot_life_state SET phase = ? WHERE characterId = ?', ['hot', bot.actor.fetchId()]], 'test:ambition:hot');
}

async function botPlays() {
    await activateBot();
    const movement = invoke('GameServer/Bot/AI/ClanAllianceQuestAI');
    movement.move = (session, target) => { moveTo(session, target); return true; };
    const pending = [];
    let killed = 0;
    let researched = 0;
    const combat = { executeCombat(session, actor, target) {
        killed++;
        const id = target.fetchSelfId();
        const material = id === MOB.soldier || id === MOB.scout ? (researched++ % 2 ? 0.5 : 0) : 0;
        pending.push(kill(session, target.questSpawn ? target : freshMob(id), material));
    } };
    const settle = async () => {
        await Promise.all(pending.splice(0));
        while (bot.clanAmbitionPending) await new Promise(resolve => setImmediate(resolve));
    };
    let sealLost = false;
    for (let i = 0; i < 150 && Clan.findById(2).level === 4; i++) {
        Bot.tick(bot, bot.actor, {}, combat);
        await settle();
        if (!sealLost && count(bot, ITEM.seal)) {
            sealLost = true;
            await discardSeal(bot);
        }
    }
    assert(sealLost);
    assert(killed >= 50);
    assert.equal(step(bot), 13);
    assert.equal(Clan.findById(2).level, 5);
    assert.equal(bot.actor.fetchSp(), 17);
    assert.equal(count(bot, ITEM.seal), 0);
    const [simulation] = await Database.execute(['SELECT stateJson FROM clan_simulation_clans WHERE clanId = 2'], 'test:ambition:projection');
    assert.equal(JSON.parse(simulation.stateJson).level, 5);
    const [savedBot] = await Database.execute(['SELECT sp FROM bot_life_state WHERE characterId = ?', [bot.actor.fetchId()]], 'test:ambition:bot-sp');
    assert.equal(savedBot.sp, 17);
}

async function botSiegeHotRecall() {
    const Director = require('../src/GameServer/Siege/BotSiege');
    const SiegeRuntime = require('../src/GameServer/Siege/Runtime');
    const BotAI = invoke('GameServer/Bot/BotAI');
    const Cooldown = invoke('GameServer/Bot/Population/Cooldown');
    const Population = invoke('GameServer/Bot/Population/PopulationService');
    const Life = invoke('GameServer/Bot/Population/BotLifeState');
    const Parties = invoke('GameServer/Bot/Population/BackgroundPartyState');
    const Manager = invoke('GameServer/Bot/BotManager');
    const HotPartyAI = invoke('GameServer/Bot/AI/HotBackgroundParty');
    const DataCache = invoke('GameServer/DataCache');
    const old = {
        started: Population.started,
        cooldownSession: Population.cooldownSession,
        realPlayerSessions: Population.realPlayerSessions,
        requestActivation: Population.requestActivation,
        cachedState: Life.cachedState,
        findParty: Parties.find,
        sessions: Manager.sessions,
        fetchNpcsInRadius: World.fetchNpcsInRadius,
        registeredActorById: World.registeredActorById,
        worldNpc: World.npc,
        npcs: DataCache.npcs,
        findClan: Clan.findById
    };

    const clanId = 9054;
    const leaderId = 2054001;
    const mateId = 2054002;
    const defenderId = 2054003;
    const raidDefId = 2054004;
    const soloId = 2054005;
    const exClanDefId = 2054006;
    const pvpBotId = 2054007;
    const hotPartyId = 'bgp_siege_recall_54';
    const raidPartyId = 'bgp_siege_raid_54';
    const defPartyId = 'bgp_siege_def_54';
    const now = Date.now();
    const startsAt = now + 5 * 60000;
    const endsAt = startsAt + 7200000;
    let siegeClock = startsAt - 4 * 60000;

    const makeActor = (id, { actorClanId = clanId, combats = false, hits = false, locX = 50000, locY = 50000, locZ = -3000 } = {}) => {
        let inCombat = combats;
        let hitting = hits;
        return {
            fetchId: () => id,
            fetchName: () => `headless-char-${id}`,
            fetchClanId: () => actorClanId,
            fetchLevel: () => 65,
            fetchHp: () => 1000,
            fetchMaxHp: () => 1000,
            fetchMp: () => 500,
            fetchMaxMp: () => 500,
            fetchSp: () => 500000,
            fetchLocX: () => locX,
            fetchLocY: () => locY,
            fetchLocZ: () => locZ,
            fetchIsOnline: () => true,
            isDead: () => false,
            unselect() {},
            moveTo() {},
            backpack: { fetchItems: () => [] },
            attack: { abortCast() {}, clear() {} },
            automation: { replenishVitals() {}, stopReplenish() {} },
            state: {
                fetchCombats: () => inCombat,
                setCombats(v) { inCombat = v; },
                fetchHits: () => hitting,
                setHits(v) { hitting = v; },
                fetchCasts: () => false,
                fetchDead: () => false,
                fetchSeated: () => false,
                fetchTowards: () => false
            }
        };
    };

    // Leader stays in post-kill 15s CombatStance (combats: true) with no live threat;
    // mate starts mid-swing (hits: true) so first advance arms holds and waits, then clears hits
    // while keeping combats: true (proving post-kill CombatStance does not livelock pulls or cooldown).
    const leaderSession = {
        accountId: 'bot_headless_54a',
        actor: makeActor(leaderId, { combats: true }),
        clanAmbitionActive: true,
        questStatesLoaded: true,
        questStates: new Map(),
        hotBackgroundPartyId: hotPartyId
    };
    const mateSession = {
        accountId: 'bot_headless_54b',
        actor: makeActor(mateId, { combats: true, hits: true }),
        clanAmbitionActive: true,
        hotBackgroundPartyId: hotPartyId
    };
    const defSession = {
        accountId: 'bot_headless_54c',
        actor: makeActor(defenderId, { combats: true }),
        clanAmbitionActive: true,
        hotBackgroundPartyId: defPartyId
    };
    const raidDefSession = {
        accountId: 'bot_headless_54d',
        actor: makeActor(raidDefId),
        hotBackgroundPartyId: raidPartyId
    };
    const soloSession = {
        accountId: 'bot_headless_54e',
        actor: makeActor(soloId, { combats: true }),
        clanAmbitionActive: true
    };
    const exClanDefSession = {
        accountId: 'bot_headless_54f',
        actor: makeActor(exClanDefId, { actorClanId: 0 })
    };
    const pvpBotSession = {
        accountId: 'bot_headless_54g',
        actor: makeActor(pvpBotId),
        pvpEncounter: { key: 'enc_54' }
    };
    const allSessions = [leaderSession, mateSession, defSession, raidDefSession, soloSession, exClanDefSession, pvpBotSession];
    const partiesMap = new Map([
        [hotPartyId, { partyId: hotPartyId, status: 'hot', leaderId, memberIds: [leaderId, mateId], stats: {} }],
        [defPartyId, { partyId: defPartyId, status: 'hot', leaderId: defenderId, memberIds: [defenderId], stats: {} }],
        [raidPartyId, { partyId: raidPartyId, status: 'hot', leaderId: raidDefId, memberIds: [raidDefId], stats: { objective: { sourceKind: 'raid', raidBoss: true, raidBossTemplateId: 10131, npcId: 10131 } } }]
    ]);

    try {
        const fakeClan = {
            id: clanId,
            name: 'headless-clan-54',
            level: 4,
            leaderId,
            members: [leaderId, soloId, pvpBotId].map(id => ({ id, characterId: id, level: 65, accountName: `bot_headless_${id}`, inventory: {} }))
        };
        Clan.findById = (id) => (Number(id) === clanId ? fakeClan : old.findClan.call(Clan, id));
        Population.started = true;
        Population.realPlayerSessions = () => [];
        World.fetchNpcsInRadius = () => [];
        World.registeredActorById = (id) => {
            const found = allSessions.find(s => s.actor.fetchId() === Number(id));
            return found ? { session: found, actor: found.actor } : null;
        };
        Manager.sessions = allSessions;
        Parties.find = (pid) => partiesMap.get(pid) || null;

        DataCache.npcs = [];
        DataCache.init();
        World.npc = { ...(World.npc || {}), spawns: [...(World.npc?.spawns || [])], grid: {}, gridKeys: new Map() };

        const attack = { clanId, leaderId, memberIds: [leaderId, soloId, pvpBotId], parties: [[leaderId, soloId, pvpBotId]], engineers: [] };
        const runtimeStore = {
            loadCastleSiege: (castleId) => (castleId === 1
                ? { startsAt, endsAt, owner: 0, registrations: { [clanId]: 'attacker' }, battle: null, botAttacks: { [clanId]: attack } }
                : { startsAt: startsAt + 86400000, endsAt: startsAt + 93600000, owner: 0, registrations: {}, battle: null }),
            saveCastleSiege() {},
            saveCastleSiegeHistory() {}
        };
        SiegeRuntime.start(World, runtimeStore, { botSieges: 'true' }, () => siegeClock);
        const gludioSiege = SiegeRuntime.battlefield(1);

        const cooldownCalls = [];
        const lifeStates = new Map([
            [leaderId, { characterId: leaderId, phase: 'hot', accountName: 'bot_headless_54a', sp: 1000000, stats: { clanId }, loc: { locX: 50000, locY: 50000, locZ: -3000 } }],
            [mateId, { characterId: mateId, phase: 'hot', accountName: 'bot_headless_54b', sp: 1000000, stats: { clanId }, loc: { locX: 50000, locY: 50000, locZ: -3000 } }],
            [defenderId, { characterId: defenderId, phase: 'hot', accountName: 'bot_headless_54c', sp: 1000000, stats: { clanId }, loc: { locX: 50000, locY: 50000, locZ: -3000 } }],
            [raidDefId, { characterId: raidDefId, phase: 'hot', accountName: 'bot_headless_54d', sp: 1000000, stats: { clanId }, loc: { locX: 50000, locY: 50000, locZ: -3000 } }],
            [soloId, { characterId: soloId, phase: 'hot', accountName: 'bot_headless_54e', sp: 1000000, stats: { clanId }, loc: { locX: 50000, locY: 50000, locZ: -3000 } }],
            [exClanDefId, { characterId: exClanDefId, phase: 'hot', accountName: 'bot_headless_54f', sp: 1000000, stats: { clanId: 0 }, loc: { locX: 50000, locY: 50000, locZ: -3000 } }],
            [pvpBotId, { characterId: pvpBotId, phase: 'hot', accountName: 'bot_headless_54g', sp: 1000000, stats: { clanId, pvpEncounter: { key: 'enc_54' } }, loc: { locX: 50000, locY: 50000, locZ: -3000 } }]
        ]);
        Life.cachedState = (id) => lifeStates.get(Number(id)) || null;
        let failNextCooldown = false;
        Population.cooldownSession = async (session, reason, opts) => {
            cooldownCalls.push({ id: session.actor.fetchId(), reason, opts });
            assert.equal(opts?.pauseClanAmbition, true, 'siege recall must pass pauseClanAmbition: true');
            assert.equal(opts?.ignoreCooldownGrace, true, 'siege recall must pass ignoreCooldownGrace: true');
            if (failNextCooldown) {
                failNextCooldown = false;
                return { ok: false, reason: 'party_member_busy_or_visible' };
            }
            const pid = session.hotBackgroundPartyId;
            if (pid) {
                const party = partiesMap.get(pid);
                const cooledStates = party.memberIds.map(memberId => {
                    const st = { ...lifeStates.get(memberId), phase: 'cold' };
                    lifeStates.set(memberId, st);
                    return st;
                });
                return { ok: true, party, states: cooledStates, count: cooledStates.length };
            }
            const id = session.actor.fetchId();
            const st = { ...lifeStates.get(id), phase: 'cold' };
            lifeStates.set(id, st);
            return { ok: true, state: st };
        };

        const director = new Director(gludioSiege, clanId);

        // 1. Staging advance: soloId attaches & releases clanAmbitionActive; leader's party has mate mid-swing (hits=true)
        //    -> arms siegeRecall on BOTH party members and waits; pvpBotId (in pvpEncounter) is skipped.
        await director.advance(siegeClock);
        assert.equal(director.sessions.has(soloSession), true, 'solo hot member attaches to siege');
        assert.equal(soloSession.clanAmbitionActive, false, 'syncParties releases clanAmbitionActive on attach');
        assert(leaderSession.siegeRecall, 'staging recall arms siegeRecall on leader');
        assert(mateSession.siegeRecall && mateSession.siegeRecall.partyId === hotPartyId,
            'staging recall arms party-scoped siegeRecall on hot party mate');
        assert.equal(leaderSession.clanAmbitionActive, false, 'leader clanAmbitionActive released');
        assert.equal(mateSession.clanAmbitionActive, false, 'party mate clanAmbitionActive released');
        assert.equal(cooldownCalls.length, 0, 'does not cool while mate is mid-swing and skips pvpEncounter bot');
        assert.equal(pvpBotSession.siegeRecall, undefined, 'pvpEncounter bot is never armed or recalled');

        // 2. Non-vacuous ClanAmbitionQuestAI.tick yield check:
        //    leaderSession has questStatesLoaded=true, level=65, Lv 4 clan -> WITHOUT siegeRecall, tick() returns true
        //    and sets clanAmbitionActive=true; WITH active siegeRecall it yields (returns false & releases).
        const savedRecall = leaderSession.siegeRecall;
        leaderSession.siegeRecall = null;
        assert.equal(Bot.tick(leaderSession, leaderSession.actor, {}, {}), true,
            'baseline: eligible Lv 4 leader enters ClanAmbitionQuestAI when no siege recall is active');
        assert.equal(leaderSession.clanAmbitionActive, true);
        leaderSession.siegeRecall = savedRecall;
        assert.equal(Bot.tick(leaderSession, leaderSession.actor, {}, {}), false,
            'ClanAmbitionQuestAI yields during active siegeRecall');
        assert.equal(leaderSession.clanAmbitionActive, false);
        // Expired hold must NOT keep blocking ClanAmbitionQuestAI even while siege order is still current (&& not ||).
        while (leaderSession.clanAmbitionPending) await new Promise(resolve => setImmediate(resolve));
        leaderSession.clanAmbitionRetryAt = 0;
        leaderSession.siegeRecall = { ...savedRecall, expiresAt: Date.now() - 1 };
        assert.equal(Bot.tick(leaderSession, leaderSession.actor, {}, {}), true,
            'expired siegeRecall clears itself and allows ClanAmbitionQuestAI to resume');
        assert.equal(leaderSession.siegeRecall, undefined);
        while (leaderSession.clanAmbitionPending) await new Promise(resolve => setImmediate(resolve));
        leaderSession.clanAmbitionRetryAt = 0;
        leaderSession.siegeRecall = savedRecall;
        leaderSession.clanAmbitionActive = false;

        // 3. Post-kill 15s CombatStance (combats=true, hits=false, no npcThreateningActor):
        //    HotBackgroundParty halts new pulls immediately AND BotSiege cools down immediately (no 15s livelock!).
        mateSession.actor.state.setHits(false);
        assert.equal(mateSession.actor.state.fetchCombats(), true, 'post-kill CombatStance remains true');
        assert.equal(HotPartyAI.tick(mateSession, mateSession.actor, {}, {}), true);
        assert.equal(mateSession.lastDecision?.action, 'party_siege_recall',
            'HotBackgroundParty halts new pulls even while post-kill fetchCombats() is still true');

        // Failed cooldown must clear armed holds on all party members so no party stays frozen.
        failNextCooldown = true;
        await director.advance(siegeClock + 5000);
        assert.equal(cooldownCalls.length, 1);
        assert.equal(leaderSession.siegeRecall, undefined, 'failed cooldown clears leader siegeRecall');
        assert.equal(mateSession.siegeRecall, undefined, 'failed cooldown clears mate siegeRecall');

        // Retry after backoff cools the party cleanly even with post-kill fetchCombats() === true.
        await director.advance(siegeClock + 11000);
        assert.equal(cooldownCalls.length, 2, 'staging cools hot-party leader despite post-kill fetchCombats()');
        assert.equal(cooldownCalls[1].reason, 'castle_siege');
        assert.equal(lifeStates.get(leaderId).phase, 'cold', 'leader transitioned to cold');
        assert.equal(leaderSession.siegeRecall, undefined, 'siegeRecall cleared after cooldown');
        assert.equal(mateSession.siegeRecall, undefined, 'mate siegeRecall cleared after cooldown');
        assert.equal(director.retryAt.has(leaderId), false, 'successful recall clears retryAt for immediate activation');

        // 4. BotAI.tick solo recall halts pulls during post-kill CombatStance and clears both siegeRecall & siegeSupply on expiry.
        const soloRecallHold = { id: `1:${startsAt}:${clanId}`, requesterId: soloId, expiresAt: Date.now() + 30000 };
        soloSession.botSiegeParty = undefined;
        soloSession.botSiegeCastleId = undefined;
        soloSession.siegeRecall = soloRecallHold;
        soloSession.siegeSupply = soloRecallHold;
        soloSession.clanAmbitionActive = true;
        soloSession.currentTargetId = 7777;
        BotAI.tick(soloSession);
        assert.equal(soloSession.clanAmbitionActive, false, 'BotAI releases clanAmbitionActive on solo siegeRecall');
        assert.equal(soloSession.currentTargetId, undefined, 'BotAI halts solo pulls even with post-kill fetchCombats() === true');
        soloRecallHold.expiresAt = Date.now() - 1;
        assert.equal(SiegeRuntime.hasActiveSiegeRecall(soloSession), false);
        assert.equal(soloSession.siegeRecall, undefined, 'expired hold clears siegeRecall');
        assert.equal(soloSession.siegeSupply, undefined, 'expired hold clears siegeSupply');

        // 5. Real SiegeRuntime.isBotSiegeRecallCurrent / isBotSiegeRecallActive + ClanAmbitionQuestAI.requestLeader deferral
        //    + expiry past endsAt / garrison until + string requesterId coercion.
        let ambitionActivations = 0;
        Population.requestActivation = async () => { ambitionActivations += 1; return { ok: true }; };
        assert.equal(SiegeRuntime.isBotSiegeRecallCurrent(String(leaderId), `1:${startsAt}:${clanId}`), true,
            'real SiegeRuntime.isBotSiegeRecallCurrent coerces requesterId and recognizes active attack order');
        assert.equal(SiegeRuntime.isBotSiegeRecallCurrent(leaderId, `1:${startsAt + 1}:${clanId}`), false,
            'real SiegeRuntime.isBotSiegeRecallCurrent rejects stale startsAt');
        assert.equal(SiegeRuntime.isBotSiegeRecallActive(leaderId), true,
            'real SiegeRuntime.isBotSiegeRecallActive returns true for enlisted attacker in prep/staging');
        assert.equal(SiegeRuntime.isBotSiegeRecallActive(9999999), false,
            'real SiegeRuntime.isBotSiegeRecallActive returns false for unrelated bot');
        const deferredUntil = await Bot.requestLeader(fakeClan);
        assert(typeof deferredUntil === 'number' && deferredUntil > Date.now(),
            'requestLeader returns retry timestamp when leader is under real siege recall');
        assert.equal(ambitionActivations, 0, 'requestLeader must not re-activate leader for clan_ambition during siege recall');

        // Past endsAt, attack order is no longer current or active.
        const savedClock = siegeClock;
        siegeClock = endsAt + 1;
        assert.equal(SiegeRuntime.isBotSiegeRecallCurrent(leaderId, `1:${startsAt}:${clanId}`), false,
            'attack order expires at endsAt');
        assert.equal(SiegeRuntime.isBotSiegeRecallActive(leaderId), false,
            'isBotSiegeRecallActive returns false past endsAt');
        siegeClock = savedClock;

        // 6. !staging supply recall on hot party extracts state from cooled.states and calls prepare().
        lifeStates.set(leaderId, { ...lifeStates.get(leaderId), phase: 'hot' });
        lifeStates.set(mateId, { ...lifeStates.get(mateId), phase: 'hot' });
        leaderSession.clanAmbitionActive = true;
        mateSession.clanAmbitionActive = true;
        const supplyPrepared = [];
        const supplyDirector = new Director({
            definition: gludioSiege.definition,
            world: World,
            config: { botAssemblyLead: 20 * 60000 },
            state: { startsAt: siegeClock + 45 * 60000, endsAt: siegeClock + 165 * 60000, owner: 0, botAttacks: { [clanId]: attack }, registrations: { [clanId]: 'attacker' } },
            active: () => false,
            clock: () => siegeClock,
            withdrawBots(id) { delete this.state.botAttacks[id]; }
        }, clanId);
        supplyDirector.prepare = async (state) => { supplyPrepared.push(state.characterId); };
        cooldownCalls.length = 0;
        await supplyDirector.advance(siegeClock);
        assert.equal(cooldownCalls.length, 1, '!staging recalls hot-party member with pauseClanAmbition');
        assert.equal(cooldownCalls[0].reason, 'siege_supply');
        assert.deepEqual(supplyPrepared, [leaderId], '!staging extracts member state from cooled.states and calls prepare');

        // 7. assembleDefenders recalls unattached hot-party defender (even when siege is active),
        //    skips raid-boss hot party AND ex-clan defender, and defend: order expires at garrison.until.
        fakeClan.members.push(
            { id: defenderId, characterId: defenderId, level: 65, accountName: `bot_headless_${defenderId}`, inventory: {} },
            { id: raidDefId, characterId: raidDefId, level: 65, accountName: `bot_headless_${raidDefId}`, inventory: {} }
        );
        gludioSiege.state.owner = clanId;
        gludioSiege.state.botGarrison = { clanId, until: endsAt, parties: [[raidDefId, exClanDefId, defenderId]] };
        assert.equal(SiegeRuntime.isBotSiegeRecallCurrent(String(defenderId), `defend:1:${endsAt}:${clanId}`), true,
            'real SiegeRuntime.isBotSiegeRecallCurrent recognizes active defender garrison');
        assert.equal(SiegeRuntime.isBotSiegeRecallActive(defenderId), true,
            'real SiegeRuntime.isBotSiegeRecallActive returns true for active garrison defender');
        siegeClock = endsAt + 1;
        assert.equal(SiegeRuntime.isBotSiegeRecallCurrent(defenderId, `defend:1:${endsAt}:${clanId}`), false,
            'defend: recall order expires at garrison.until');
        siegeClock = savedClock;

        // Baseline: Cooldown.canCooldown rejects defSession without pauseClanAmbition, allows with pauseClanAmbition.
        assert.equal(Cooldown.canCooldown(defSession, {}).ok, false);
        assert.equal(Cooldown.canCooldown(defSession, { pauseClanAmbition: true }).ok, true);

        cooldownCalls.length = 0;
        const defDirector = new Director(Object.assign(Object.create(gludioSiege), {
            active: () => true,
            clock: () => siegeClock
        }), clanId);
        defDirector.syncParties(gludioSiege.state.botGarrison);
        assert.equal(defDirector.sessions.has(defSession), false, 'hot-party defender not yet attached');
        await defDirector.assembleDefenders(gludioSiege.state.botGarrison, Life, Population, siegeClock);
        assert.equal(cooldownCalls.length, 1, 'assembleDefenders skips raid party and ex-clan defender, recalling hot-party defender');
        assert.equal(cooldownCalls[0].id, defenderId);
        assert.equal(lifeStates.get(defenderId).phase, 'cold');
        assert.equal(lifeStates.get(raidDefId).phase, 'hot', 'raid-boss hot party is not disrupted');
        assert.equal(lifeStates.get(exClanDefId).phase, 'hot', 'ex-clan defender is never recalled/thrashed');
        assert.equal(defDirector.retryAt.has(defenderId), false);

        // 7b. Attached solo off-field hot defender IS recalled even while siege.active() is true;
        //     positive control: attached solo ON-FIELD hot defender is NOT recalled.
        const onFieldDefId = 900988;
        const onFieldPos = gludioSiege.definition.defenderRestart;
        const onFieldDefSession = {
            accountId: 'bot_headless_54h',
            actor: makeActor(onFieldDefId, { locX: onFieldPos.locX, locY: onFieldPos.locY, locZ: onFieldPos.locZ })
        };
        allSessions.push(onFieldDefSession);
        fakeClan.members.push({ id: onFieldDefId, characterId: onFieldDefId, level: 65, accountName: `bot_headless_${onFieldDefId}`, inventory: {} });
        lifeStates.set(onFieldDefId, { characterId: onFieldDefId, phase: 'hot', accountName: 'bot_headless_54h', sp: 1000000, stats: { clanId }, loc: onFieldPos });
        lifeStates.set(soloId, { ...lifeStates.get(soloId), phase: 'hot' });
        delete soloSession.botSiegeCastleId;
        delete soloSession.botSiegeParty;
        gludioSiege.state.botGarrison = { clanId, until: endsAt, parties: [[onFieldDefId, soloId]] };
        cooldownCalls.length = 0;
        defDirector.syncParties(gludioSiege.state.botGarrison);
        assert.equal(defDirector.sessions.has(soloSession), true, 'solo off-field defender attaches via syncParties');
        assert.equal(defDirector.sessions.has(onFieldDefSession), true, 'solo on-field defender attaches via syncParties');
        await defDirector.assembleDefenders(gludioSiege.state.botGarrison, Life, Population, siegeClock);
        assert.equal(cooldownCalls.length, 1, 'assembleDefenders recalls attached off-field defender while siege is active');
        assert.equal(cooldownCalls[0].id, soloId);
        assert.equal(lifeStates.get(soloId).phase, 'cold', 'off-field defender cooled for siegeRallyPlacement');
        assert.equal(defDirector.sessions.has(soloSession), false, 'recalled defender detached from director sessions');
        // Positive control: next pass activates the cooled off-field defender onto the battlefield without recalling the on-field defender.
        const savedRequestActivation = Population.requestActivation;
        const defenderActivations = [];
        Population.requestActivation = async (member, reason, opts) => {
            defenderActivations.push({ id: member.characterId, reason, opts });
            return { ok: true };
        };
        try {
            await defDirector.assembleDefenders(gludioSiege.state.botGarrison, Life, Population, siegeClock);
        } finally {
            Population.requestActivation = savedRequestActivation;
        }
        assert.equal(cooldownCalls.length, 1, 'positive control: attached on-field defender is not recalled during active siege');
        assert.equal(defenderActivations.length, 1, 'cooled off-field defender activates onto battlefield defense post');
        assert.equal(defenderActivations[0].id, soloId);
        assert.equal(typeof defenderActivations[0].opts?.siegeRallyPlacement, 'function');
        assert.equal(lifeStates.get(onFieldDefId).phase, 'hot');
        assert.equal(defDirector.sessions.has(onFieldDefSession), true);
        gludioSiege.state.botGarrison = { clanId, until: endsAt, parties: [[raidDefId, exClanDefId, defenderId]] };

        // If real player approaches while party holds siegeRecall, subsequent skip clears holds so party isn't frozen.
        leaderSession.siegeRecall = { id: `1:${startsAt}:${clanId}`, requesterId: leaderId, expiresAt: Date.now() + 30000 };
        mateSession.siegeRecall = { ...leaderSession.siegeRecall, partyId: hotPartyId };
        Population.realPlayerSessions = () => [{ actor: { fetchLocX: () => 50000, fetchLocY: () => 50000 } }];
        const skippedNearPlayer = await director.recallHotMember(leaderSession, {
            id: leaderId, orderId: `1:${startsAt}:${clanId}`, reason: 'castle_siege',
            at: siegeClock, deadlineAt: endsAt, ttlMs: 30000, retryMs: 5000, life: Life, population: Population
        });
        assert.equal(skippedNearPlayer.skipped, true);
        assert.equal(leaderSession.siegeRecall, undefined, 'skipped recall clears armed leader hold');
        assert.equal(mateSession.siegeRecall, undefined, 'skipped recall clears armed mate hold');
        assert.equal(director.retryAt.get(leaderId), siegeClock + 5000, 'skipped recall sets retryAt backoff');

        // Early skip (Cooldown.canCooldown fails on leader, e.g. pvpDefense or player <= 6000u)
        // must STILL clear armed siegeRecall on ALL hot-party mates too!
        Population.realPlayerSessions = () => [];
        leaderSession.siegeRecall = { id: `1:${startsAt}:${clanId}`, requesterId: leaderId, expiresAt: Date.now() + 30000 };
        mateSession.siegeRecall = { ...leaderSession.siegeRecall, partyId: hotPartyId };
        leaderSession.pvpDefense = true;
        try {
            const earlySkipped = await director.recallHotMember(leaderSession, {
                id: leaderId, orderId: `1:${startsAt}:${clanId}`, reason: 'castle_siege',
                at: siegeClock + 6000, deadlineAt: endsAt, ttlMs: 30000, retryMs: 5000, life: Life, population: Population
            });
            assert.equal(earlySkipped.skipped, true);
            assert.equal(leaderSession.siegeRecall, undefined, 'early skip clears leader hold');
            assert.equal(mateSession.siegeRecall, undefined, 'early skip clears party mate hold too');
        } finally {
            delete leaderSession.pvpDefense;
        }

        // 8. Staging critical Gemstone C supply for solo hot attached clan leader + positive controls.
        const critClanId = 9055;
        const critLeaderId = 2054008;
        const critMateId = 2054009;
        const makeBackpack = (adena, gemCount) => ({
            fetchItems: () => [],
            fetchTotalAdena: () => adena,
            fetchItemFromSelfId: (selfId) => {
                if (selfId === 57) return adena > 0 ? { fetchAmount: () => adena } : null;
                if (selfId === 2131) return gemCount > 0 ? { fetchAmount: () => gemCount } : null;
                return null;
            }
        });
        const critLeaderActor = makeActor(critLeaderId, { actorClanId: critClanId });
        const critLeaderSession = {
            accountId: 'bot_headless_55a',
            actor: critLeaderActor
        };
        allSessions.push(critLeaderSession);
        const critClan = {
            id: critClanId,
            name: 'headless-clan-55',
            level: 4,
            leaderId: critLeaderId,
            members: [critMateId, critLeaderId].map(id => ({ id, characterId: id, level: 65, accountName: `bot_headless_${id}`, inventory: {} }))
        };
        const prevFindClan = Clan.findById;
        Clan.findById = (id) => (Number(id) === critClanId ? critClan : prevFindClan(id));
        const critAttack = {
            clanId: critClanId,
            leaderId: critLeaderId,
            fixedRoster: true,
            memberIds: [critMateId, critLeaderId],
            parties: [[critMateId, critLeaderId]],
            engineers: []
        };
        const critBaseState = {
            characterId: critLeaderId,
            phase: 'hot',
            accountName: 'bot_headless_55a',
            sp: 1000000,
            adena: 15600000,
            inventory: { 57: { selfId: 57, amount: 15600000 } },
            stats: { clanId: critClanId },
            loc: { locX: 50000, locY: 50000, locZ: -3000 }
        };
        lifeStates.set(critLeaderId, { ...critBaseState });
        lifeStates.set(critMateId, {
            characterId: critMateId,
            phase: 'cold',
            accountName: 'bot_headless_55b',
            sp: 1000000,
            adena: 1000000,
            inventory: { 57: { selfId: 57, amount: 1000000 } },
            stats: { clanId: critClanId },
            loc: { locX: 50000, locY: 50000, locZ: -3000 }
        });
        const makeCritSiege = () => ({
            definition: gludioSiege.definition,
            world: World,
            config: { botAssemblyLead: 20 * 60000 },
            state: { startsAt, endsAt, owner: 0, botAttacks: { [critClanId]: critAttack }, registrations: { [critClanId]: 'attacker' } },
            active: () => false,
            clock: () => siegeClock,
            withdrawBots(id) { delete this.state.botAttacks[id]; }
        });

        const critActivations = [];
        Population.requestActivation = async (member, reason, options) => {
            critActivations.push({ id: member.characterId, reason, options });
            return { ok: true };
        };
        const critDirector = new Director(makeCritSiege(), critClanId);
        const critPrepareCalls = [];
        let critPrepareOutcome = 'acted';
        critDirector.prepare = async (state, _atk, _lifeArg, opts) => {
            critPrepareCalls.push({ id: state.characterId, opts });
            return critPrepareOutcome;
        };

        // 8a. Positive control: solo hot leader WITH 300 Gemstone C stays attached.
        critLeaderActor.backpack = makeBackpack(15600000, 300);
        critDirector.syncParties(critAttack, true);
        assert.equal(critDirector.sessions.has(critLeaderSession), true);
        cooldownCalls.length = 0;
        critPrepareCalls.length = 0;
        await critDirector.advance(siegeClock);
        assert.equal(critDirector.sessions.has(critLeaderSession), true,
            'leader with 300 Gemstone C stays attached during staging');
        assert.equal(cooldownCalls.length, 0);
        assert.equal(critPrepareCalls.length, 0);

        // 8b. Positive control: solo hot leader with 0 Gemstone C and 0 Adena stays attached.
        critLeaderActor.backpack = makeBackpack(0, 0);
        critDirector.retryAt.clear();
        await critDirector.advance(siegeClock);
        assert.equal(critDirector.sessions.has(critLeaderSession), true,
            'leader with 0 Adena stays attached instead of recalling futilely');
        assert.equal(cooldownCalls.length, 0);
        assert.equal(critPrepareCalls.length, 0);

        // 8c. Regression: solo hot attached leader with 0 Gemstone C and 15.6M Adena (timeLeft > 3 min)
        //     is detached, recalled via recallHotMember, clears stale rally arrival, and calls prepare(criticalOnly).
        critLeaderActor.backpack = makeBackpack(15600000, 0);
        critDirector.rallies.set(critLeaderId, { arrived: true });
        critDirector.retryAt.clear();
        critDirector.cursor = 0; // cold mate is at index 0; leader must still be recalled on this tick
        critActivations.length = 0;
        await critDirector.advance(siegeClock);
        assert.equal(critDirector.sessions.has(critLeaderSession), false,
            'syncParties detaches hot leader needing critical Gemstone C');
        assert.equal(cooldownCalls.length, 1, 'critical hot leader is recalled immediately');
        assert.equal(cooldownCalls[0].id, critLeaderId);
        assert.equal(cooldownCalls[0].reason, 'castle_siege');
        assert.equal(critPrepareCalls.length, 1, 'recalled hot leader runs cold prepare immediately');
        assert.equal(critPrepareCalls[0].id, critLeaderId);
        assert.equal(critPrepareCalls[0].opts?.criticalOnly, true);
        assert.equal(critDirector.rallies.has(critLeaderId), false,
            'stale arrived rally is cleared so leader can re-rally after town purchase');
        assert.equal(critDirector.retryAt.get(critLeaderId), siegeClock + 10000);
        assert.equal(Boolean(critDirector.progress.criticalSupplyFailed?.has(critLeaderId)), false);

        // 8d. Positive control: when Cooldown.canCooldown refuses (e.g. player visible nearby),
        //     attached leader is NOT detached into ordinary BotAI.
        lifeStates.set(critLeaderId, { ...critBaseState, phase: 'hot' });
        critDirector.retryAt.clear();
        critDirector.syncParties(critAttack, true);
        assert.equal(critDirector.sessions.has(critLeaderSession), true);
        const origCanCooldown = Cooldown.canCooldown;
        try {
            Cooldown.canCooldown = () => ({ ok: false, reason: 'visible_to_player' });
            cooldownCalls.length = 0;
            await critDirector.advance(siegeClock);
            assert.equal(critDirector.sessions.has(critLeaderSession), true,
                'attached leader stays attached when cooldown is blocked by visible player');
            assert.equal(cooldownCalls.length, 0);
        } finally {
            Cooldown.canCooldown = origCanCooldown;
        }

        // 8e. prepare() returning 'unavailable' marks criticalSupplyFailed: cold leader activates next tick
        //     and once back hot stays attached without recall thrash.
        critPrepareOutcome = 'unavailable';
        critPrepareCalls.length = 0;
        cooldownCalls.length = 0;
        critActivations.length = 0;
        critDirector.retryAt.clear();
        await critDirector.advance(siegeClock);
        assert.equal(cooldownCalls.length, 1);
        assert.equal(critPrepareCalls.length, 1);
        assert.equal(critDirector.progress.criticalSupplyFailed?.has(critLeaderId), true,
            'unavailable prepare outcome marks criticalSupplyFailed');
        critDirector.cursor = 1;
        await critDirector.advance(siegeClock + 10000);
        assert.equal(critPrepareCalls.length, 1, 'criticalSupplyFailed prevents cold prepare spin');
        assert(critActivations.some(entry => entry.id === critLeaderId && entry.reason === 'castle_siege'),
            'leader with criticalSupplyFailed activates to camp');
        lifeStates.set(critLeaderId, { ...critBaseState, phase: 'hot' });
        cooldownCalls.length = 0;
        await critDirector.advance(siegeClock + 20000);
        assert.equal(critDirector.sessions.has(critLeaderSession), true,
            'hot leader with criticalSupplyFailed re-attaches without recall thrash');
        assert.equal(cooldownCalls.length, 0);

        // 8f. Cold unaffordable leader directly hitting criticalOnly sets criticalSupplyFailed and activates next tick.
        const coldDirector = new Director(makeCritSiege(), critClanId);
        let coldPrepareCount = 0;
        coldDirector.prepare = async (_state, _atk, _lifeArg, opts) => {
            assert.equal(opts?.criticalOnly, true);
            coldPrepareCount += 1;
            return 'unavailable';
        };
        lifeStates.set(critLeaderId, {
            ...critBaseState,
            phase: 'cold',
            adena: 100000,
            inventory: { 57: { selfId: 57, amount: 100000 } }
        });
        critActivations.length = 0;
        coldDirector.cursor = 1;
        await coldDirector.advance(siegeClock);
        assert.equal(coldPrepareCount, 1);
        assert.equal(coldDirector.progress.criticalSupplyFailed?.has(critLeaderId), true);
        assert.equal(critActivations.filter(entry => entry.id === critLeaderId).length, 0);
        coldDirector.cursor = 1;
        await coldDirector.advance(siegeClock + 10000);
        assert.equal(coldPrepareCount, 1, 'unaffordable cold leader does not re-enter prepare');
        assert(critActivations.some(entry => entry.id === critLeaderId && entry.reason === 'castle_siege'),
            'unaffordable cold leader activates to camp on next tick');

        // 8g. Inside final 3 minutes (timeLeft <= 3 min), hot leader with 0 Gemstone C stays attached.
        const lateDirector = new Director(makeCritSiege(), critClanId);
        lifeStates.set(critLeaderId, { ...critBaseState, phase: 'hot' });
        critLeaderActor.backpack = makeBackpack(15600000, 0);
        lateDirector.syncParties(critAttack, true);
        cooldownCalls.length = 0;
        await lateDirector.advance(startsAt - 2 * 60000);
        assert.equal(lateDirector.sessions.has(critLeaderSession), true,
            'leader stays attached inside the final 3 minutes before battle');
        assert.equal(cooldownCalls.length, 0);

        // 8h. Multi-key-member staging: when leader AND engineer are both hot & missing critical materials,
        //     only 1 non-held key member is detached/recalled per tick while the second stays attached.
        const critEngId = 2054010;
        const critEngActor = makeActor(critEngId, { actorClanId: critClanId });
        critEngActor.backpack = makeBackpack(15600000, 0);
        const critEngSession = { accountId: 'bot_headless_55c', actor: critEngActor };
        allSessions.push(critEngSession);
        critClan.members.push({ id: critEngId, characterId: critEngId, level: 65, accountName: `bot_headless_${critEngId}`, inventory: {} });
        const multiAttack = {
            clanId: critClanId,
            leaderId: critLeaderId,
            fixedRoster: true,
            memberIds: [critLeaderId, critEngId],
            parties: [[critLeaderId, critEngId]],
            engineers: [critEngId]
        };
        const critEngBaseState = {
            characterId: critEngId,
            phase: 'hot',
            accountName: 'bot_headless_55c',
            classId: 57,
            level: 65,
            sp: 1000000,
            adena: 15600000,
            inventory: { 57: { selfId: 57, amount: 15600000 } },
            stats: { clanId: critClanId, classId: 57, coldCombat: { skills: [{ selfId: 13, level: 1 }] } },
            loc: { locX: 50000, locY: 50000, locZ: -3000 }
        };
        lifeStates.set(critLeaderId, { ...critBaseState, phase: 'hot' });
        lifeStates.set(critEngId, { ...critEngBaseState });
        const multiSiege = {
            ...makeCritSiege(),
            state: { startsAt, endsAt, owner: 0, botAttacks: { [critClanId]: multiAttack }, registrations: { [critClanId]: 'attacker' } }
        };
        const multiDirector = new Director(multiSiege, critClanId);
        const multiPrepared = [];
        multiDirector.prepare = async (state, _atk, _lifeArg, opts) => {
            multiPrepared.push({ id: state.characterId, opts });
            return 'acted';
        };
        multiDirector.syncParties(multiAttack, true);
        assert.equal(multiDirector.sessions.has(critLeaderSession), true);
        assert.equal(multiDirector.sessions.has(critEngSession), true);
        cooldownCalls.length = 0;
        await multiDirector.advance(siegeClock);
        assert.equal(multiDirector.sessions.has(critLeaderSession), false, 'first key member is detached on tick 1');
        assert.equal(multiDirector.sessions.has(critEngSession), true,
            'second hot key member stays attached in botSiegeParty instead of leaking detached');
        assert.equal(Boolean(critEngSession.botSiegeParty), true);
        assert.equal(cooldownCalls.length, 1);
        assert.equal(cooldownCalls[0].id, critLeaderId);
        assert.equal(multiPrepared.length, 1);
        assert.equal(multiPrepared[0].id, critLeaderId);

        // Next tick recalls the second key member cleanly.
        await multiDirector.advance(siegeClock);
        assert.equal(multiDirector.sessions.has(critEngSession), false, 'second key member is detached on its own tick');
        assert.equal(cooldownCalls.length, 2);
        assert.equal(cooldownCalls[1].id, critEngId);
        assert.equal(multiPrepared.length, 2);
        assert.equal(multiPrepared[1].id, critEngId);

        // 8i. Cold criticalOnly with stale rallies.arrived === true and off-field town loc clears stale rally
        //     and sets siegeRallyPlacement on re-activation; transient 'deferred' outcome does NOT set criticalSupplyFailed.
        const rallyDirector = new Director(makeCritSiege(), critClanId);
        let rallyOutcome = 'deferred';
        rallyDirector.prepare = async (state, _atk, _lifeArg, opts) => {
            assert.equal(opts?.criticalOnly, true);
            if (rallyOutcome === 'acted') {
                lifeStates.set(state.characterId, {
                    ...state,
                    inventory: { 57: { selfId: 57, amount: 14600000 }, 2131: { selfId: 2131, amount: 300 } }
                });
            }
            return rallyOutcome;
        };
        const giranTownLoc = { locX: 83400, locY: 148600, locZ: -3400 };
        lifeStates.set(critLeaderId, { ...critBaseState, phase: 'cold', loc: giranTownLoc });
        rallyDirector.rallies.set(critLeaderId, { arrived: true });
        rallyDirector.cursor = 1;
        await rallyDirector.advance(siegeClock);
        assert.equal(rallyDirector.rallies.has(critLeaderId), false,
            'cold criticalOnly clears stale arrived rally entry');
        assert.equal(Boolean(rallyDirector.progress.criticalSupplyFailed?.has(critLeaderId)), false,
            'transient deferred prepare outcome does not permanently set criticalSupplyFailed');

        // Stock leader in Giran and re-seed a stale arrived rally to verify off-field activation invalidation too.
        rallyOutcome = 'acted';
        rallyDirector.cursor = 1;
        await rallyDirector.advance(siegeClock + 10000);
        rallyDirector.rallies.set(critLeaderId, { arrived: true });
        critActivations.length = 0;
        rallyDirector.cursor = 1;
        await rallyDirector.advance(siegeClock + 20000);
        assert.equal(rallyDirector.rallies.has(critLeaderId), false,
            'off-field cold activation invalidates stale arrived rally entry');
        const activated = critActivations.find(entry => entry.id === critLeaderId);
        assert(activated && typeof activated.options?.siegeRallyPlacement === 'function',
            're-activating from town restores siegeRallyPlacement instead of stranding leader');

        multiDirector.stop();
        rallyDirector.stop();
        critDirector.stop();
        coldDirector.stop();
        lateDirector.stop();
        director.stop();
        supplyDirector.stop();
        defDirector.stop();
    } finally {
        SiegeRuntime.stop(World);
        DataCache.npcs = old.npcs;
        World.npc = old.worldNpc;
        Clan.findById = old.findClan;
        Population.started = old.started;
        Population.cooldownSession = old.cooldownSession;
        Population.realPlayerSessions = old.realPlayerSessions;
        Population.requestActivation = old.requestActivation;
        Life.cachedState = old.cachedState;
        Parties.find = old.findParty;
        Manager.sessions = old.sessions;
        World.fetchNpcsInRadius = old.fetchNpcsInRadius;
        World.registeredActorById = old.registeredActorById;
    }
}

async function botClanAmbitionSoloActivation() {
    const Life = invoke('GameServer/Bot/Population/BotLifeState');
    const Parties = invoke('GameServer/Bot/Population/BackgroundPartyState');
    const Population = invoke('GameServer/Bot/Population/PopulationService');
    const HotActivation = invoke('GameServer/Bot/Population/HotActivation');
    const HotPartyLifecycle = invoke('GameServer/Bot/Population/HotPartyLifecycle');
    const PvpEncounterLifecycle = invoke('GameServer/Bot/Population/PvpEncounterLifecycle');
    const TradeMeetings = invoke('GameServer/AfkTrade/TradeMeetingService');
    const Placement = invoke('GameServer/Bot/Population/ActivationPlacement');
    const Coordinator = invoke('GameServer/Bot/Population/ColdSimulationCoordinator');
    const Manager = invoke('GameServer/Bot/BotManager');
    const at = Date.now();
    await Database.execute(['UPDATE bot_life_state SET phase = ? WHERE characterId = ?', ['cold', bot.actor.fetchId()]],
        'test:ambition:cold-before-init');
    await Life.init();
    await Parties.init();

    const old = {
        hotPartyActivate: HotPartyLifecycle.activate,
        pvpLifecycleActivate: PvpEncounterLifecycle.activate,
        hasPreparation: TradeMeetings.hasPreparation,
        resolvePlacement: Placement.resolve,
        fenceBot: Coordinator.fenceBot,
        acceptColdState: Coordinator.acceptColdState,
        loadAndSpawnBot: Manager.loadAndSpawnBot,
        commitMembership: Database.commitBackgroundPartyMembership
    };

    const hotPartyCalls = [];
    const pvpLifecycleCalls = [];
    const spawnedAccounts = [];
    const acceptedColdFences = [];
    let fenceHook = null;
    let fenceSeq = 1;
    let preparationBlockedId = null;

    const seedColdBot = async (id, account, name, clanId) => {
        await Database.execute(['INSERT INTO accounts(username,password) VALUES (?,?)', [account, 'test']]);
        await Database.execute([`INSERT INTO characters (id,username,name,classId,race,level,exp,sp,maxHp,maxMp,sex,face,hair,hairColor,locX,locY,locZ,clanId)
            VALUES (?,?,?,2,0,66,100,?,500,500,0,0,0,0,83400,148600,-3400,?)`,
        [id, account, name, cost + 1000, clanId]]);
        await Life.upsertState({
            characterId: id,
            accountName: account,
            name,
            phase: 'cold',
            activity: 'hunting',
            spotId: 'ambition_party_spot',
            level: 66,
            sp: cost + 1000,
            loc: { locX: 83400, locY: 148600, locZ: -3400 },
            vitals: { hp: 500, maxHp: 500, mp: 500, maxMp: 500 },
            stats: { clanId, role: 'fighter' },
            timing: { nextResolveAt: at + 60000 }
        }, 'test_ambition_solo_seed');
    };

    const formColdParty = async (partyId, memberIds, objective = { npcId: 10 }, extraStats = {}) => {
        const prepared = Parties.prepareCommit({
            partyId,
            leaderId: memberIds[0],
            memberIds,
            spotId: 'ambition_party_spot',
            status: 'active',
            startedAt: at,
            nextResolveAt: at + 60000,
            stats: { objective, ...extraStats }
        });
        assert(prepared, `party ${partyId} must prepare cleanly`);
        const assigned = memberIds.map((memberId, idx) => Life.preparePartyAssignment(
            Life.cachedState(memberId),
            partyId,
            idx === 0 ? 'fighter' : 'healer',
            memberIds[0],
            at + 60000
        ));
        const committed = await Database.commitBackgroundPartyMembership({ party: prepared.row, members: assigned });
        assert(committed.ok, `party ${partyId} must commit cleanly`);
        Life.acceptPartyAssignments(assigned, committed.lifeRows);
        return Parties.acceptRow(committed.partyRow);
    };

    const makeClan = (clanId, leaderId, account) => ({
        id: clanId,
        leaderId,
        level: 4,
        members: [{ characterId: leaderId, level: 66, accountName: account, inventory: {} }]
    });

    try {
        HotPartyLifecycle.activate = async (...args) => {
            hotPartyCalls.push(args);
            return { ok: true };
        };
        PvpEncounterLifecycle.activate = async (...args) => {
            pvpLifecycleCalls.push(args);
            return { ok: true };
        };
        TradeMeetings.hasPreparation = (characterId) => (
            preparationBlockedId !== null && Number(characterId) === preparationBlockedId
                ? true : old.hasPreparation.call(TradeMeetings, characterId)
        );
        Placement.resolve = (state) => ({ loc: { ...state.loc }, spot: { id: state.spotId || 'ambition_party_spot' } });
        Coordinator.fenceBot = async (characterId) => {
            if (fenceHook) await fenceHook(characterId);
            return { ok: true, fenceToken: `fence-${characterId}-${fenceSeq++}` };
        };
        Coordinator.acceptColdState = async (state, timeoutMs, fence) => {
            acceptedColdFences.push({ characterId: state?.characterId, fenceToken: fence?.fenceToken || null });
            return { ok: true };
        };
        Manager.loadAndSpawnBot = async (accountName, data) => {
            spawnedAccounts.push({ accountName, characterId: data.coldLifeState?.characterId });
            return { accountId: accountName, actor: { fetchId: () => data.coldLifeState?.characterId } };
        };

        // 1. 3-bot ordinary cold hunting party: releases ONLY clan leader, keeps 2 mates active & cold.
        await seedColdBot(2060001, 'bot_headless_amb1', 'headless-char-amb1', 9061);
        await seedColdBot(2060002, 'bot_headless_amb2', 'headless-char-amb2', 9062);
        await seedColdBot(2060003, 'bot_headless_amb3', 'headless-char-amb3', 9062);
        await formColdParty('bgp_ambition_three', [2060001, 2060002, 2060003]);
        await Bot.requestLeader(makeClan(9061, 2060001, 'bot_headless_amb1'));
        assert.equal(hotPartyCalls.length, 0, 'clan_ambition must never activate the whole cold hunting party');
        assert.deepEqual(spawnedAccounts.map(s => s.accountName), ['bot_headless_amb1'],
            'only the clan leader activates hot');
        assert.equal(Life.cachedState(2060001).party?.partyId || null, null, 'leader left ordinary hunting party');
        const keptParty = Parties.find('bgp_ambition_three');
        assert(keptParty && keptParty.status === 'active', 'remaining 2 party members keep their active cold party');
        assert.deepEqual(keptParty.memberIds.sort((a, b) => a - b), [2060002, 2060003]);
        assert(keptParty.memberIds.includes(keptParty.leaderId), 'remaining party elects a surviving leader');
        for (const mateId of [2060002, 2060003]) {
            assert.equal(Life.cachedState(mateId).phase, 'cold', 'bystander stays cold');
            assert.equal(Life.cachedState(mateId).party?.partyId, 'bgp_ambition_three');
        }

        // 2. 2-bot ordinary cold hunting party: releases leader, dissolves 1-bot remnant cleanly, bystander stays cold solo.
        spawnedAccounts.length = 0;
        await seedColdBot(2060004, 'bot_headless_amb4', 'headless-char-amb4', 9063);
        await seedColdBot(2060005, 'bot_headless_amb5', 'headless-char-amb5', 9064);
        await formColdParty('bgp_ambition_two', [2060004, 2060005]);
        await Bot.requestLeader(makeClan(9063, 2060004, 'bot_headless_amb4'));
        assert.equal(hotPartyCalls.length, 0, '2-bot ordinary party must not activate into hot state');
        assert.deepEqual(spawnedAccounts.map(s => s.accountName), ['bot_headless_amb4']);
        assert.equal(Parties.find('bgp_ambition_two'), null, '1-member remnant party dissolves cleanly');
        assert.equal(Life.cachedState(2060005).phase, 'cold', 'remaining bystander stays cold');
        assert.equal(Life.cachedState(2060005).party?.partyId || null, null, 'bystander returns to solo cold hunting');

        // 3. Negative controls: raid party and clan-goal party are NEVER split or activated by clan_ambition.
        spawnedAccounts.length = 0;
        await seedColdBot(2060006, 'bot_headless_amb6', 'headless-char-amb6', 9065);
        await seedColdBot(2060007, 'bot_headless_amb7', 'headless-char-amb7', 9065);
        await formColdParty('bgp_ambition_raid', [2060006, 2060007],
            { sourceKind: 'raid', raidBoss: true, raidBossTemplateId: 10131, npcId: 10131 });
        const raidRetry = await Bot.requestLeader(makeClan(9065, 2060006, 'bot_headless_amb6'));
        assert(typeof raidRetry === 'number' && raidRetry > Date.now(), 'raid party defers clan_ambition with retry');
        assert.equal(hotPartyCalls.length, 0);
        assert.equal(spawnedAccounts.length, 0);
        assert.equal(Parties.find('bgp_ambition_raid')?.status, 'active');
        assert.equal(Life.cachedState(2060006).party?.partyId, 'bgp_ambition_raid');

        await seedColdBot(2060008, 'bot_headless_amb8', 'headless-char-amb8', 9066);
        await seedColdBot(2060009, 'bot_headless_amb9', 'headless-char-amb9', 9066);
        await formColdParty('bgp_ambition_clan_goal', [2060008, 2060009],
            { clanGoalKey: 'equip:9066', clanId: 9066, npcId: 10 });
        const goalRetry = await Bot.requestLeader(makeClan(9066, 2060008, 'bot_headless_amb8'));
        assert(typeof goalRetry === 'number' && goalRetry > Date.now(), 'clan-goal party defers clan_ambition with retry');
        assert.equal(hotPartyCalls.length, 0);
        assert.equal(spawnedAccounts.length, 0);
        assert.equal(Parties.find('bgp_ambition_clan_goal')?.status, 'active');
        assert.equal(Life.cachedState(2060008).party?.partyId, 'bgp_ambition_clan_goal');

        // 4. HotActivation solo guard: direct grouped call (pre-fence) and concurrent join during fence (post-fence)
        //    both refuse with already_grouped without activating or dissolving the party.
        const preFence = await HotActivation.activate(Life.cachedState(2060006), 'clan_ambition');
        assert.deepEqual({ ok: preFence.ok, reason: preFence.reason }, { ok: false, reason: 'already_grouped' });
        assert.equal(hotPartyCalls.length, 0);
        assert.equal(Parties.find('bgp_ambition_raid')?.status, 'active');

        await seedColdBot(2060010, 'bot_headless_amb10', 'headless-char-amb10', 9067);
        await seedColdBot(2060011, 'bot_headless_amb11', 'headless-char-amb11', 9067);
        const soloBeforeFence = Life.cachedState(2060010);
        acceptedColdFences.length = 0;
        let expectedGroupedFenceSeq = fenceSeq;
        fenceHook = async (characterId) => {
            if (Number(characterId) === 2060010) {
                fenceHook = null;
                await formColdParty('bgp_ambition_race', [2060010, 2060011],
                    { sourceKind: 'raid', raidBoss: true, raidBossTemplateId: 10131, npcId: 10131 });
            }
        };
        const postFence = await HotActivation.activate(soloBeforeFence, 'clan_ambition');
        assert.deepEqual({ ok: postFence.ok, reason: postFence.reason }, { ok: false, reason: 'already_grouped' });
        assert.equal(hotPartyCalls.length, 0);
        assert.equal(spawnedAccounts.length, 0);
        assert.equal(Parties.find('bgp_ambition_race')?.status, 'active',
            'post-fence already_grouped refusal must not dissolve the concurrently joined party');
        assert.equal(Life.cachedState(2060010).phase, 'cold');
        assert.deepEqual(acceptedColdFences, [{ characterId: 2060010, fenceToken: `fence-2060010-${expectedGroupedFenceSeq}` }],
            'post-fence already_grouped refusal hands back the concrete fenceToken');

        // 5. Travel guards on grouped leader: personal trip defers WITHOUT leaving party;
        //    party_spot_replan leaves ordinary party cleanly and activates leader solo.
        spawnedAccounts.length = 0;
        await seedColdBot(2060012, 'bot_headless_amb12', 'headless-char-amb12', 9068);
        await seedColdBot(2060013, 'bot_headless_amb13', 'headless-char-amb13', 9069);
        await formColdParty('bgp_ambition_travel', [2060012, 2060013]);
        const personalTripState = {
            ...Life.cachedState(2060012),
            activity: 'traveling',
            stats: { ...Life.cachedState(2060012).stats, travel: { reason: 'market_sale_inventory', arrivalAt: at + 60000 } }
        };
        await Life.upsertState(personalTripState, 'test_ambition_personal_trip');
        const travelRetry = await Bot.requestLeader(makeClan(9068, 2060012, 'bot_headless_amb12'));
        assert(typeof travelRetry === 'number' && travelRetry > Date.now(), 'personal trip defers without splitting party');
        assert.equal(Life.cachedState(2060012).party?.partyId, 'bgp_ambition_travel');
        assert.equal(Parties.find('bgp_ambition_travel')?.status, 'active');
        assert.equal(spawnedAccounts.length, 0);

        await seedColdBot(2060014, 'bot_headless_amb14', 'headless-char-amb14', 9070);
        await seedColdBot(2060015, 'bot_headless_amb15', 'headless-char-amb15', 9071);
        await formColdParty('bgp_ambition_replan', [2060014, 2060015]);
        const replanState = {
            ...Life.cachedState(2060014),
            activity: 'traveling',
            stats: { ...Life.cachedState(2060014).stats, travel: { reason: 'party_spot_replan', arrivalAt: at + 60000 } }
        };
        await Life.upsertState(replanState, 'test_ambition_replan_trip');
        await Bot.requestLeader(makeClan(9070, 2060014, 'bot_headless_amb14'));
        assert.equal(hotPartyCalls.length, 0);
        assert.deepEqual(spawnedAccounts.map(s => s.accountName), ['bot_headless_amb14'],
            'party_spot_replan releases leader cleanly and activates solo');
        assert.equal(Life.cachedState(2060014).party?.partyId || null, null);
        assert.equal(Life.cachedState(2060015).phase, 'cold');

        // 6. Atomic rollback under concurrent mate mutation: bumping a mate's updatedAt/simulationRevision
        //    aborts the single commitBackgroundPartyMembership transaction with zero split-brain.
        spawnedAccounts.length = 0;
        await seedColdBot(2060016, 'bot_headless_amb16', 'headless-char-amb16', 9072);
        await seedColdBot(2060017, 'bot_headless_amb17', 'headless-char-amb17', 9073);
        await seedColdBot(2060018, 'bot_headless_amb18', 'headless-char-amb18', 9073);
        await formColdParty('bgp_ambition_atomic', [2060016, 2060017, 2060018]);
        let injectedConflict = false;
        Database.commitBackgroundPartyMembership = async (payload) => {
            if (!injectedConflict && payload?.party?.partyId === 'bgp_ambition_atomic') {
                injectedConflict = true;
                await Database.execute([
                    'UPDATE bot_life_state SET updatedAt = updatedAt + 5, simulationRevision = simulationRevision + 1 WHERE characterId = ?',
                    [2060017]
                ], 'test:ambition:concurrent-mate-bump');
            }
            return old.commitMembership.call(Database, payload);
        };
        const conflictRetry = await Bot.requestLeader(makeClan(9072, 2060016, 'bot_headless_amb16'));
        Database.commitBackgroundPartyMembership = old.commitMembership;
        assert.equal(injectedConflict, true, 'conflict hook ran against the atomic party review commit');
        assert(typeof conflictRetry === 'number' && conflictRetry > Date.now(), 'concurrent mate conflict defers cleanly');
        assert.equal(spawnedAccounts.length, 0);
        assert.equal(hotPartyCalls.length, 0);
        const [dbPartyRow] = await Database.execute(
            ['SELECT status, memberIdsJson FROM bot_background_parties WHERE partyId = ?', ['bgp_ambition_atomic']],
            'test:ambition:atomic-party-check'
        );
        assert.equal(dbPartyRow.status, 'active', 'party stays active after atomic rollback');
        assert.deepEqual(JSON.parse(dbPartyRow.memberIdsJson).sort((a, b) => a - b), [2060016, 2060017, 2060018]);
        const dbMemberRows = await Database.execute(
            ['SELECT characterId, partyId, phase FROM bot_life_state WHERE characterId IN (2060016, 2060017, 2060018) ORDER BY characterId'],
            'test:ambition:atomic-members-check'
        );
        assert(dbMemberRows.every(row => row.partyId === 'bgp_ambition_atomic' && row.phase === 'cold'),
            'leader and mates remain intact in the party with zero split-brain');

        // 7. Party encounter / coldCompetition.wait / PartyMarketBreak guards block releaseOrdinaryPartyMember.
        await seedColdBot(2060019, 'bot_headless_amb19', 'headless-char-amb19', 9074);
        await seedColdBot(2060020, 'bot_headless_amb20', 'headless-char-amb20', 9074);
        await formColdParty('bgp_ambition_pve', [2060019, 2060020], { npcId: 10 }, { pveEncounter: { mobId: 1 } });
        assert.equal(await Population.releaseForClanAmbition(Life.cachedState(2060019)), null,
            'pveEncounter blocks ordinary party release');
        assert.equal(Parties.find('bgp_ambition_pve')?.status, 'active');

        await seedColdBot(2060021, 'bot_headless_amb21', 'headless-char-amb21', 9075);
        await seedColdBot(2060022, 'bot_headless_amb22', 'headless-char-amb22', 9075);
        await formColdParty('bgp_ambition_break', [2060021, 2060022], { npcId: 10 }, {
            marketAbsences: { 2060099: { partyId: 'bgp_ambition_break', characterId: 2060099, until: at + 600000 } }
        });
        assert.equal(await Population.releaseForClanAmbition(Life.cachedState(2060021)), null,
            'active PartyMarketBreak absence blocks ordinary party release');
        assert.equal(Parties.find('bgp_ambition_break')?.status, 'active');

        // 8. PvP encounter non-fanout: solo, grouped, direct HotActivation, and post-fence race never invoke PvpEncounterLifecycle.
        spawnedAccounts.length = 0;
        pvpLifecycleCalls.length = 0;
        await seedColdBot(2060023, 'bot_headless_amb23', 'headless-char-amb23', 9076);
        const activePvp = { key: 'enc_ambition_solo', expiresAt: Date.now() + 60000, sides: [] };
        await Life.upsertState({
            ...Life.cachedState(2060023),
            stats: { ...Life.cachedState(2060023).stats, pvpEncounter: activePvp }
        }, 'test_ambition_pvp_solo');
        const soloPvpRetry = await Bot.requestLeader(makeClan(9076, 2060023, 'bot_headless_amb23'));
        assert(typeof soloPvpRetry === 'number' && soloPvpRetry > Date.now(), 'solo active PvP encounter defers');
        assert.equal(pvpLifecycleCalls.length, 0, 'solo clan_ambition never fans out to PvpEncounterLifecycle');
        assert.equal(spawnedAccounts.length, 0);

        const directPvp = await HotActivation.activate(Life.cachedState(2060023), 'clan_ambition');
        assert.deepEqual({ ok: directPvp.ok, reason: directPvp.reason }, { ok: false, reason: 'encounter_not_ready' });
        assert.equal(pvpLifecycleCalls.length, 0, 'direct HotActivation clan_ambition refuses PvP encounter without fanout');

        await seedColdBot(2060024, 'bot_headless_amb24', 'headless-char-amb24', 9077);
        await seedColdBot(2060025, 'bot_headless_amb25', 'headless-char-amb25', 9077);
        await formColdParty('bgp_ambition_pvp_grp', [2060024, 2060025]);
        await Life.upsertState({
            ...Life.cachedState(2060024),
            stats: { ...Life.cachedState(2060024).stats, pvpEncounter: { key: 'enc_ambition_grp', expiresAt: Date.now() + 60000, sides: [] } }
        }, 'test_ambition_pvp_grp');
        const grpPvpRetry = await Bot.requestLeader(makeClan(9077, 2060024, 'bot_headless_amb24'));
        assert(typeof grpPvpRetry === 'number' && grpPvpRetry > Date.now(), 'grouped active PvP encounter defers without splitting');
        assert.equal(Life.cachedState(2060024).party?.partyId, 'bgp_ambition_pvp_grp');
        assert.equal(pvpLifecycleCalls.length, 0);

        await seedColdBot(2060026, 'bot_headless_amb26', 'headless-char-amb26', 9078);
        const prePvpFenceState = Life.cachedState(2060026);
        acceptedColdFences.length = 0;
        const expectedPvpFenceSeq = fenceSeq;
        fenceHook = async (characterId) => {
            if (Number(characterId) === 2060026) {
                fenceHook = null;
                await Life.upsertState({
                    ...Life.cachedState(2060026),
                    stats: { ...Life.cachedState(2060026).stats, pvpEncounter: { key: 'enc_ambition_post_fence', expiresAt: Date.now() + 60000, sides: [] } }
                }, 'test_ambition_pvp_post_fence');
            }
        };
        const postFencePvp = await HotActivation.activate(prePvpFenceState, 'clan_ambition');
        assert.deepEqual({ ok: postFencePvp.ok, reason: postFencePvp.reason }, { ok: false, reason: 'encounter_not_ready' });
        assert.equal(pvpLifecycleCalls.length, 0);
        assert.deepEqual(acceptedColdFences, [{ characterId: 2060026, fenceToken: `fence-2060026-${expectedPvpFenceSeq}` }],
            'post-fence PvP encounter refusal releases concrete fenceToken');

        // 9. Negative controls for holds checked BEFORE releasing a grouped leader:
        //    partyMeeting, TradeMeetingService.hasPreparation, RaidSupplyPolicy.held, playerInvite hold, crafting activity.
        spawnedAccounts.length = 0;
        const holdCases = [
            {
                label: 'partyMeeting',
                id: 2060027, mateId: 2060028, clanId: 9079, partyId: 'bgp_hold_party_meeting',
                setup: async (id) => Life.upsertState({ ...Life.cachedState(id), stats: { ...Life.cachedState(id).stats, partyMeeting: 55 } }, 'test_hold')
            },
            {
                label: 'TradeMeetingService.hasPreparation',
                id: 2060029, mateId: 2060030, clanId: 9080, partyId: 'bgp_hold_meeting_prep',
                setup: async (id) => { preparationBlockedId = id; },
                teardown: () => { preparationBlockedId = null; }
            },
            {
                label: 'RaidSupplyPolicy.held',
                id: 2060031, mateId: 2060032, clanId: 9081, partyId: 'bgp_hold_raid_supply',
                setup: async (id) => Life.upsertState({
                    ...Life.cachedState(id),
                    stats: { ...Life.cachedState(id).stats, raidSupplyPreparation: { id: 'raid_prep_1', expiresAt: Date.now() + 600000 } }
                }, 'test_hold')
            },
            {
                label: 'playerInvite hold',
                id: 2060033, mateId: 2060034, clanId: 9082, partyId: 'bgp_hold_player_invite',
                setup: async (id) => { holdRelease = HotActivation.holdForPlayerInvite([id]); },
                teardown: () => { holdRelease?.(); holdRelease = null; }
            },
            {
                label: 'crafting activity',
                id: 2060035, mateId: 2060036, clanId: 9083, partyId: 'bgp_hold_crafting',
                setup: async (id) => Life.upsertState({ ...Life.cachedState(id), activity: 'crafting' }, 'test_hold')
            }
        ];
        let holdRelease = null;
        for (const testCase of holdCases) {
            await seedColdBot(testCase.id, `bot_headless_hold_${testCase.id}`, `headless-char-hold-${testCase.id}`, testCase.clanId);
            await seedColdBot(testCase.mateId, `bot_headless_hold_${testCase.mateId}`, `headless-char-hold-${testCase.mateId}`, testCase.clanId + 100);
            await formColdParty(testCase.partyId, [testCase.id, testCase.mateId]);
            await testCase.setup(testCase.id);
            try {
                const retry = await Bot.requestLeader(makeClan(testCase.clanId, testCase.id, `bot_headless_hold_${testCase.id}`));
                assert(typeof retry === 'number' && retry > Date.now(), `${testCase.label} defers with retry`);
                assert.equal(Life.cachedState(testCase.id).party?.partyId, testCase.partyId,
                    `${testCase.label} must not release grouped leader`);
                assert.equal(Parties.find(testCase.partyId)?.status, 'active',
                    `${testCase.label} must leave ordinary party intact`);
                assert.equal(spawnedAccounts.length, 0);
            } finally {
                testCase.teardown?.();
            }
        }
        assert.equal(typeof Population.releaseForClanAmbition, 'function');
    } finally {
        fenceHook = null;
        preparationBlockedId = null;
        Database.commitBackgroundPartyMembership = old.commitMembership;
        HotPartyLifecycle.activate = old.hotPartyActivate;
        PvpEncounterLifecycle.activate = old.pvpLifecycleActivate;
        TradeMeetings.hasPreparation = old.hasPreparation;
        Placement.resolve = old.resolvePlacement;
        Coordinator.fenceBot = old.fenceBot;
        Coordinator.acceptColdState = old.acceptColdState;
        Manager.loadAndSpawnBot = old.loadAndSpawnBot;
    }
}

async function botClanAmbitionDeathBackoff() {
    const ClanAllianceQuestAI = invoke('GameServer/Bot/AI/ClanAllianceQuestAI');
    const NpcObjectIndex = require('../src/GameServer/World/NpcObjectIndex');
    const BotAI = invoke('GameServer/Bot/BotAI');
    const Life = invoke('GameServer/Bot/Population/BotLifeState');
    const Population = invoke('GameServer/Bot/Population/PopulationService');
    const originals = {
        eligible: Ambition.eligible,
        state: Ambition.state,
        inventoryCounts: Ambition.inventoryCounts,
        distance: Ambition.distance,
        npcThreat: PartyAwareness.npcThreateningActor,
        move: ClanAllianceQuestAI.move,
        ofTemplate: NpcObjectIndex.ofTemplate,
        cachedState: Life.cachedState,
        requestActivation: Population.requestActivation,
        fetchNpcsInRadius: World.fetchNpcsInRadius,
        enqueueClanAction: Database.enqueueClanAction,
        dateNow: Date.now
    };

    try {
        const soldierMob = {
            fetchId: () => 990654,
            fetchSelfId: () => 654,
            fetchHp: () => 5000,
            isDead: () => false,
            fetchLocX: () => 185000,
            fetchLocY: () => 45000,
            fetchLocZ: () => -4200
        };
        const gustavNpc = {
            fetchId: () => 997760,
            fetchSelfId: () => 7760,
            fetchHp: () => 5000,
            isDead: () => false,
            fetchLocX: () => 82000,
            fetchLocY: () => 53000,
            fetchLocZ: () => -1500
        };
        let nowMs = originals.dateNow.call(Date);
        Date.now = () => nowMs;

        const moves = [];
        let questState = { cond: 5, attempt: 'attempt-1' };
        let questItems = {};
        Ambition.eligible = () => true;
        Ambition.state = () => questState;
        Ambition.inventoryCounts = () => questItems;
        Ambition.distance = () => 5000;
        PartyAwareness.npcThreateningActor = () => null;
        World.fetchNpcsInRadius = () => [];
        ClanAllianceQuestAI.move = (_session, target, key, prefix) => {
            moves.push(`${prefix}-${key}:${target.fetchId()}`);
            return false; // travelling
        };
        NpcObjectIndex.ofTemplate = (_w, id) => {
            if (id === 654) return [soldierMob];
            if (id === 7760) return [gustavNpc];
            return [];
        };

        const makeLeader = (id, { weapon = null, items = [] } = {}) => {
            const actor = {
                hp: 4000,
                maxHp: 5000,
                mp: 1000,
                maxMp: 1000,
                dead: false,
                fetchId: () => id,
                fetchName: () => `headless-char-${id}`,
                fetchLevel: () => 65,
                fetchClassId: () => 46,
                fetchClanId: () => 6000005,
                fetchSp: () => 1000000,
                fetchLocX: () => 147000,
                fetchLocY: () => 25000,
                fetchLocZ: () => -2000,
                fetchKarma: () => 0,
                fetchHp() { return this.hp; },
                fetchMaxHp() { return this.maxHp; },
                fetchMp() { return this.mp; },
                fetchMaxMp() { return this.maxMp; },
                isDead() { return this.dead; },
                state: {
                    fetchSeated: () => false,
                    setSeated() {},
                    fetchAnimated: () => false,
                    setAnimated() {},
                    fetchDead() { return actor.dead; },
                    fetchCombats: () => false,
                    fetchHits: () => false,
                    fetchCasts: () => false,
                    fetchTowards: () => false,
                    setCasts() {}
                },
                automation: { replenishVitals() {}, abortAll() {} },
                attack: { clearTimers() {}, abortCast() {} },
                backpack: {
                    fetchItems: () => items,
                    fetchEquippedWeapon: () => weapon,
                    fetchItemFromSelfId: (selfId) => items.find(entry => Number(entry.fetchSelfId()) === Number(selfId)) || null
                },
                effects: {},
                unselect() {}
            };
            const session = {
                actor,
                accountId: `bot_headless_${id}`,
                botSession: true,
                questStatesLoaded: true,
                plan: 'hunting',
                dataSendToMe() {},
                dataSendToOthers() {},
                dataSendToMeAndOthers() {}
            };
            actor.session = session;
            return { actor, session };
        };

        const enqueuedWakeups = [];
        Database.enqueueClanAction = async (entry) => {
            enqueuedWakeups.push(entry);
            return { ok: true, created: true };
        };

        // 1. Fresh healthy leader starts on tick 1; repeated Quest 503 deaths trigger backoff.
        const { actor: bot522, session: session522 } = makeLeader(990522);
        const firstTick = Bot.tick(session522, bot522, {}, BotAI);
        assert.strictEqual(firstTick, true, 'positive control: first tick activates Quest 503 travel');
        assert.strictEqual(moves.length, 1, 'positive control: first tick schedules move to ambition-654');

        let consecutiveReentries = 0;
        for (let death = 1; death <= 5; death += 1) {
            bot522.dead = true;
            bot522.hp = 0;
            if (typeof Bot.onDeath === 'function') {
                Bot.onDeath(session522, bot522);
            }
            bot522.dead = false;
            bot522.hp = 3500;
            const beforeMoves = moves.length;
            const active = Bot.tick(session522, bot522, {}, BotAI);
            if (active && moves.length > beforeMoves) consecutiveReentries += 1;
        }
        assert.ok(
            consecutiveReentries < 5,
            `ClanAmbitionQuestAI must back off / release after repeated Quest 503 deaths instead of re-entering ambition-654 on every single revive (re-entered ${consecutiveReentries}/5 times)`
        );
        assert.strictEqual(session522.clanAmbitionActive, false, 'backed-off leader releases clanAmbitionActive');

        // 2. Advancing cond immediately resets death counter and clears backoff so the leader continues.
        questState = { cond: 6, attempt: 'attempt-1' };
        const beforeAdvanceMoves = moves.length;
        assert.strictEqual(Bot.tick(session522, bot522, {}, BotAI), true,
            'advancing cond immediately clears death backoff and resumes Quest 503');
        assert.strictEqual(moves.length, beforeAdvanceMoves + 1, 'resumed leader schedules move for next cond');

        // 3. Repeated dead-tick calls during a SINGLE death must be idempotent (count as 1 death, not 3+).
        questState = { cond: 5, attempt: 'attempt-2' };
        questItems = {};
        const { actor: bot523, session: session523 } = makeLeader(990523);
        assert.strictEqual(Bot.tick(session523, bot523, {}, BotAI), true);
        bot523.dead = true;
        bot523.hp = 0;
        assert.strictEqual(Bot.onDeath(session523, bot523), true, 'first dead tick records death');
        assert.strictEqual(Bot.onDeath(session523, bot523), false, 'second dead tick of same death is idempotent');
        assert.strictEqual(Bot.onDeath(session523, bot523), false, 'third dead tick of same death is idempotent');
        bot523.dead = false;
        bot523.hp = 3500;
        assert.strictEqual(Bot.tick(session523, bot523, {}, BotAI), true,
            'single death spanning multiple dead ticks must not prematurely trigger 3-death backoff');

        // Quest item progress resets the prior death count cleanly.
        questItems = { [ITEM.stone]: 1 };
        assert.strictEqual(Bot.tick(session523, bot523, {}, BotAI), true);
        for (let d = 1; d <= 2; d += 1) {
            bot523.dead = true;
            bot523.hp = 0;
            Bot.onDeath(session523, bot523);
            bot523.dead = false;
            bot523.hp = 3500;
            assert.strictEqual(Bot.tick(session523, bot523, {}, BotAI), true,
                `death ${d}/2 after quest item progress still retries`);
        }

        // 4. BotAI.tick death cleanup calls ClanAmbitionQuestAI.onDeath on dead hot leader;
        //    equipped weapon with 0 compatible shots triggers immediate backoff on Death 1,
        //    while equipped weapon WITH shots tolerates Death 1 and Death 2.
        const bWeapon = { fetchRank: () => 'b', fetchSoulshot: () => 2, fetchSpiritshot: () => 1 };
        const bShots = { fetchSelfId: () => 1465, fetchAmount: () => 500 };

        questState = { cond: 5, attempt: 'attempt-3' };
        questItems = {};
        enqueuedWakeups.length = 0;
        const { actor: botShotless, session: sessionShotless } = makeLeader(990524, { weapon: bWeapon, items: [] });
        assert.strictEqual(Bot.tick(sessionShotless, botShotless, {}, BotAI), true,
            'positive control: equipped leader with 0 deaths starts Quest 503');
        botShotless.dead = true;
        botShotless.hp = 0;
        BotAI.tick(sessionShotless);
        assert.strictEqual(sessionShotless.clanAmbitionActive, false,
            'BotAI.tick death cleanup releases shotless leader immediately on Death 1');
        assert.strictEqual(enqueuedWakeups.length, 1,
            'immediate shotless backoff enqueues a coalesced goal_plan wakeup action');
        assert.strictEqual(enqueuedWakeups[0].clanId, 6000005);
        assert.strictEqual(enqueuedWakeups[0].actionType, 'goal_plan');
        assert.strictEqual(enqueuedWakeups[0].coalescePending, true);
        assert.strictEqual(enqueuedWakeups[0].availableAt, nowMs + 10 * 60 * 1000);
        assert.strictEqual(enqueuedWakeups[0].payload?.reason, 'clan_ambition_death_backoff');
        botShotless.dead = false;
        botShotless.hp = 3500;
        assert.strictEqual(Bot.tick(sessionShotless, botShotless, {}, BotAI), false,
            'shotless leader stays in backoff after Death 1 instead of re-entering Giant Cave');

        // Positive control: equipped leader WITH compatible B-grade soulshots survives Death 1 & 2 (no wakeup enqueued), backs off on Death 3.
        enqueuedWakeups.length = 0;
        const { actor: botStocked, session: sessionStocked } = makeLeader(990525, { weapon: bWeapon, items: [bShots] });
        assert.strictEqual(Bot.tick(sessionStocked, botStocked, {}, BotAI), true);
        for (let d = 1; d <= 2; d += 1) {
            botStocked.dead = true;
            botStocked.hp = 0;
            BotAI.tick(sessionStocked);
            assert.strictEqual(enqueuedWakeups.length, 0,
                `stocked leader death ${d}/2 must NOT enqueue a backoff wakeup action`);
            botStocked.dead = false;
            botStocked.hp = 3500;
            assert.strictEqual(Bot.tick(sessionStocked, botStocked, {}, BotAI), true,
                `stocked leader tolerates death ${d}/2`);
        }
        botStocked.dead = true;
        botStocked.hp = 0;
        BotAI.tick(sessionStocked);
        assert.strictEqual(enqueuedWakeups.length, 1,
            'stocked leader death 3/3 enqueues a coalesced goal_plan wakeup action at backoffUntil');
        assert.strictEqual(enqueuedWakeups[0].clanId, 6000005);
        assert.strictEqual(enqueuedWakeups[0].actionType, 'goal_plan');
        assert.strictEqual(enqueuedWakeups[0].coalescePending, true);
        assert.strictEqual(enqueuedWakeups[0].availableAt, nowMs + 10 * 60 * 1000);
        botStocked.dead = false;
        botStocked.hp = 3500;
        assert.strictEqual(Bot.tick(sessionStocked, botStocked, {}, BotAI), false,
            'stocked leader backs off after 3 consecutive deaths without progress');

        // 5. requestLeader preserves death backoff across hot -> cold transition and defers activation until expiry.
        const backedOffId = 990524;
        const clanMock = {
            id: 6000005,
            leaderId: backedOffId,
            level: 4,
            members: [{ characterId: backedOffId, level: 65, accountName: `bot_headless_${backedOffId}`, inventory: {} }]
        };
        let activationCalls = 0;
        Population.requestActivation = async () => { activationCalls += 1; return { ok: true }; };
        let phase = 'hot';
        Life.cachedState = (charId) => (Number(charId) === backedOffId
            ? { characterId: backedOffId, phase, activity: 'hunting', sp: 1000000, stats: {} }
            : originals.cachedState.call(Life, charId));
        const hotRetryAt = await Bot.requestLeader(clanMock);
        assert.ok(typeof hotRetryAt === 'number' && hotRetryAt > nowMs,
            'requestLeader while hot preserves death backoff and returns retryAt');
        phase = 'cold';
        const coldRetryAt = await Bot.requestLeader(clanMock);
        assert.strictEqual(coldRetryAt, hotRetryAt,
            'requestLeader after cooling to cold respects preserved death backoff instead of re-activating');
        assert.strictEqual(activationCalls, 0, 'no activation during death backoff window');

        // Once backoff expires, requestLeader activates again.
        nowMs = coldRetryAt + 1;
        await Bot.requestLeader(clanMock);
        assert.strictEqual(activationCalls, 1, 'requestLeader activates normally once death backoff expires');
        console.log('PASS: ClanAmbitionQuestAI death backoff, shot readiness, cond reset, and requestLeader deferral');
    } finally {
        Ambition.eligible = originals.eligible;
        Ambition.state = originals.state;
        Ambition.inventoryCounts = originals.inventoryCounts;
        Ambition.distance = originals.distance;
        PartyAwareness.npcThreateningActor = originals.npcThreat;
        ClanAllianceQuestAI.move = originals.move;
        NpcObjectIndex.ofTemplate = originals.ofTemplate;
        Life.cachedState = originals.cachedState;
        Population.requestActivation = originals.requestActivation;
        World.fetchNpcsInRadius = originals.fetchNpcsInRadius;
        Database.enqueueClanAction = originals.enqueueClanAction;
        Date.now = originals.dateNow;
    }
}

(async () => {
    await seed();
    await play();
    await botPlays();
    await botSiegeHotRecall();
    await botClanAmbitionSoloActivation();
    await botClanAmbitionDeathBackoff();
    const rows = await Database.execute(['SELECT id, level FROM clans ORDER BY id'], 'test:ambition:levels');
    assert.deepEqual(rows.map(({ level }) => level), [5, 5]);
    console.log('Clan Ambition player and bot quest paths passed');
})().catch(error => { console.error(error); process.exitCode = 1; }).finally(async () => {
    await Database.close();
    fs.rmSync(directory, { recursive: true, force: true });
});
