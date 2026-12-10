const Database = invoke('Database');
const World = invoke('GameServer/World/World');
const Shared = invoke('GameServer/Network/Shared');
const BotSession = invoke('GameServer/Bot/BotSession');
const Writes = invoke('GameServer/Persistence/CharacterWriteQueue');
const Cap = require('../Progression/ProgressionCap');
const Status = require('../Actor/CharacterStatus');
const Inventory = require('../Inventory/InventoryMutationQueue');
const Templates = require('../Item/ItemTemplateIndex');
const Hunt = require('./Hunt');
const Cargo = require('./Cargo');
const Party = require('./Party');

const runs = new Map();
const entering = new Map();
let shuttingDown = false;
const key = account => String(account).toLowerCase();

function fail(message, statusCode = 400) {
    throw Object.assign(new Error(message), { statusCode });
}

function accountsInGame() {
    const online = new Set(entering.keys());
    for (const session of World.user?.sessions || []) {
        if (!session.playerAutopilot && !session.botSession && session.accountId) online.add(key(session.accountId));
    }
    return online;
}

async function characters(id) {
    return Database.execute([`SELECT c.id, c.username, c.name, c.level, p.goal, p.result, p.collected,
        EXISTS (SELECT 1 FROM clans WHERE clans.id = c.clanId AND clans.leaderId = c.id) AS clanLeader
        FROM characters c LEFT JOIN player_autopilot p ON p.characterId = c.id
        WHERE substr(lower(c.username), 1, 4) <> 'bot_'
        AND NOT EXISTS (SELECT 1 FROM bot_life_state b WHERE b.characterId = c.id)
        ${id === undefined ? '' : 'AND c.id = ?'} ORDER BY c.id`, id === undefined ? [] : [id]], 'autopilot:characters');
}

async function characterAccount(id) {
    if (!Number.isSafeInteger(id) || id <= 0) fail('Character not found.', 404);
    const [row] = await characters(id);
    if (!row) fail('Character not found.', 404);
    return row.username;
}

async function overview() {
    const rows = await characters();
    const online = accountsInGame();
    return { freeProgression: true, botLoot: true, maxLevel: Cap.effectiveLevelCap(), characters: rows.map(row => {
        const account = key(row.username);
        const run = runs.get(account);
        const current = run?.id === row.id ? run : null;
        return { id: row.id, name: row.name, level: current?.session?.actor?.fetchLevel() ?? row.level, clanLeader: !!row.clanLeader,
            accountOnline: online.has(account), otherActive: !!run && !current,
            goal: current?.goal || (row.goal ? JSON.parse(row.goal) : null),
            active: !!current, activity: current?.activity || row.result || 'Offline',
            ...(current?.goal.permissions?.changeEquipment ? { equipmentTarget: current.session?.decisionStats?.equipmentPlan?.target?.name } : {}),
            collected: current?.collected ?? row.collected ?? 0 };
    }) };
}

function parseGoal(input) {
    const { kind, amount, itemId } = input || {};
    const defaultPolicy = kind === 'progression' && input.warehouse === undefined ? 'bot' : undefined;
    const { lootPolicy = defaultPolicy } = input || {};
    const warehouse = lootPolicy === undefined ? input?.warehouse : lootPolicy === 'warehouse';
    const validPolicy = lootPolicy === undefined || ['keep', 'warehouse', 'unload'].includes(lootPolicy)
        || (kind === 'progression' && lootPolicy === 'bot');
    if (!['level', 'item', 'progression'].includes(kind) || typeof warehouse !== 'boolean' || !validPolicy)
        fail('Choose a valid farming goal and loot policy.');
    const goal = { kind, warehouse, ...(lootPolicy === undefined ? {} : { lootPolicy }) };
    if (kind === 'progression') {
        const permissions = { joinClan: false, joinParty: false, recruitClan: false, changeEquipment: true, marketTrade: true };
        const supplied = input.permissions === undefined ? {} : input.permissions;
        if (!supplied || typeof supplied !== 'object' || Array.isArray(supplied)) fail('Invalid autopilot permissions.');
        for (const [name, value] of Object.entries(supplied)) {
            if (!Object.hasOwn(permissions, name) || typeof value !== 'boolean') fail('Invalid autopilot permission.');
            permissions[name] = value;
        }
        return { ...goal, permissions };
    }
    if (!Number.isSafeInteger(amount) || amount < 1 || amount > (kind === 'level' ? Cap.effectiveLevelCap() : 0x7fffffff))
        fail('Choose a valid farming goal and quantity.');
    goal.amount = amount;
    if (kind === 'level') return goal;
    const item = Number.isSafeInteger(itemId) && Templates.find(invoke('GameServer/DataCache').items, itemId);
    if (!item || item.template?.kind === 'Other.Quest') fail('Choose a monster drop or spoil from the item catalogue.');
    return { ...goal, itemId, itemName: item.template.name };
}

function save(run, result) {
    return Database.execute([`INSERT INTO player_autopilot(characterId, goal, result, collected) VALUES (?, ?, ?, ?)
        ON CONFLICT(characterId) DO UPDATE SET goal = excluded.goal, result = excluded.result, collected = excluded.collected`,
        [run.id, JSON.stringify(run.goal), result, run.collected]], 'autopilot:save');
}

function stopFromWorld(run, reason) {
    close(run, reason).catch(error => utils.infoWarn('Autopilot', 'could not save %d: %s', run.id, error.message));
}

async function activate(run) {
    if (key(await characterAccount(run.id)) !== key(run.account)) fail('Character not found.', 404);
    if (run.reason) return;
    await Inventory.flushCharacter(run.id);
    await Writes.flushCharacter(run.id);
    const character = (await Shared.fetchCharacters(run.account)).find(row => row.id === run.id);
    if (!character) fail('Character not found.', 404);
    if (run.goal.kind === 'item') {
        const skills = await Database.fetchSkills(run.id);
        const canSpoil = [254, 42].every(id => skills.some(skill => Number(skill.selfId) === id));
        run.sources = Hunt.sources(run.goal.itemId, canSpoil);
        if (!run.sources.size) {
            if (!canSpoil && Hunt.sources(run.goal.itemId, true).size) fail('This item requires a character with Spoil and Sweeper.');
            fail('This item has no regular monster drop or spoil.');
        }
    }
    if (run.goal.kind === 'level' && character.level >= run.goal.amount) fail('This character has already reached that level.');
    const info = await Shared.fetchClassInformation(character.classId);
    if (run.reason) return;
    if (accountsInGame().has(key(run.account))) fail('The account is in game.', 409);
    const session = run.session = new BotSession(run.account);
    session.playerAutopilot = true;
    session.autopilotPermissions = run.goal.permissions;
    session.plan = 'hunting';
    session.onFarmPickupRefused = item => {
        if (run.goal.warehouse || run.cargo || run.goal.itemId === item.fetchSelfId()) run.refusedLoot ||= item;
    };
    session.onFarmSweepRefused = (npc, item) => { run.refusedSweep ||= { npc, item }; };
    session.onFarmLoot = async (selfId, awards) => {
        try { await Hunt.collect(run, selfId, awards); }
        catch (error) {
            stopFromWorld(run, error.message === 'personal warehouse is full'
                ? 'Warehouse full. Remaining loot is in the inventory.' : 'Deposit failed. Remaining loot is in the inventory.');
            utils.infoWarn('Autopilot', 'deposit for %d: %s', run.id, error.message);
        }
        if (run.goal.kind === 'item' && selfId === run.goal.itemId) {
            await Database.execute(['UPDATE player_autopilot SET collected = ? WHERE characterId = ?',
                [run.collected, run.id]], 'autopilot:collected');
        }
    };
    session.setActor({ ...character, ...utils.crushOb(info) });
    const actor = session.actor;
    const startsDead = actor.fetchHp() <= 0;
    session.initialSpawnCoord = Hunt.loc(actor);
    await invoke('GameServer/Henna/HennaService').restore(session);
    if (run.reason) return;
    World.insertUser(session);
    run.published = true;
    await actor.enterWorld();
    run.entered = true;
    if (run.reason) return;
    if (startsDead && actor.state.fetchDead()) {
        invoke('GameServer/Network/Request/RestartPoint').consume(session, { location: 0 });
        session.initialSpawnCoord = Hunt.loc(actor);
    }
    if (run.goal.lootPolicy === 'bot') Cargo.includeStartingSurplus(run);
    await save(run, 'Interrupted by server restart');
    if (run.reason) return;
    run.activity = 'Looking for a monster';
    run.timer = setInterval(async () => {
        if (run.ticking || run.reason) return;
        run.ticking = true;
        try {
            const result = await Hunt.tick(run);
            if (result) stopFromWorld(run, result);
        } catch (error) {
            if (run.reason) return;
            utils.infoWarn('Autopilot', 'hunt for %d: %s', run.id, error.stack);
            stopFromWorld(run, 'Hunt interrupted');
        } finally { run.ticking = false; }
    }, 1000);
    run.timer.unref();
}

async function start(account, id, input) {
    if (shuttingDown) fail('The game server is shutting down.', 503);
    if (!Number.isSafeInteger(id) || id <= 0) fail('Character not found.', 404);
    const goal = parseGoal(input);
    if (accountsInGame().has(key(account)) || runs.has(key(account))) fail('The account already has an active session.', 409);
    const run = { account, id, goal, activity: 'Starting', collected: 0, avoid: new Map(), nextSearch: 0,
        controller: new AbortController() };
    if (goal.lootPolicy === 'unload' || goal.lootPolicy === 'bot') run.cargo = new Map();
    // Reserve before the first async read. Login and stop can now cancel even a half-loaded actor.
    runs.set(key(account), run);
    run.ready = activate(run);
    try { await run.ready; }
    catch (error) { await close(run, 'Could not start'); throw error; }
}

function close(run, reason) {
    if (run.closing) return run.closing;
    run.reason ||= reason;
    run.activity = 'Stopping';
    run.controller.abort();
    if (run.session) {
        run.session.characterLeaving = true;
        Party.leave(run);
        run.session.currentTargetId = undefined;
        run.session.activeNpcShop = null;
        run.session.activeNpcTalk = null;
        run.session.spotRelocation = null;
        run.session.townEscape = null;
        if (run.entered && run.goal.kind === 'progression') invoke('GameServer/Bot/BotAI').stop(run.session);
    }
    clearInterval(run.timer);
    run.closing = retire(run).finally(() => { run.closing = null; });
    return run.closing;
}

async function retire(run) {
    await run.ready.catch(() => {});
    // A cancelled cast refunds its own payment against the original actor before handoff.
    await Promise.all([run.buffPurchase, run.marketTrade, run.clanRecruitment, run.session?.autopilotClanJoin]);
    const session = run.session, actor = session?.actor;
    if (actor && !run.retired) {
        session.characterLeaving = true;
        if (run.entered) {
            run.vitals = Status.persistenceRecord(actor);
            run.location = { ...Hunt.loc(actor), head: actor.fetchHead() };
        }
        actor.setIsOnline(false);
        if (run.published) {
            session.dataSendToOthers(invoke('GameServer/Network/Response').deleteOb(actor.fetchId()), actor);
            World.retireUserActor(session, actor);
            World.removeUser(session);
        }
        actor.destructor();
        run.retired = true;
    }
    if (actor) {
        await Promise.all([Inventory.flushCharacter(run.id), session.levelSkillsReady]);
        await Writes.flushCharacter(run.id);
        session.actor = null;
    }
    if (run.entered) {
        await Database.updateCharacterStatus(run.id, run.vitals);
        await Database.updateCharacterLocation(run.id, run.location);
        await save(run, run.reason);
    }
    runs.delete(key(run.account));
}

async function stop(account, id) {
    if (!Number.isSafeInteger(id) || id <= 0) fail('Character not found.', 404);
    const run = runs.get(key(account));
    if (run?.id === id) return close(run, 'Stopped');
    if (key(await characterAccount(id)) !== key(account)) fail('Character not found.', 404);
}

// The login server has verified the password. Hold the account across the
// separate login/game sockets, including time spent on server selection.
function onAuthenticated(account, login) {
    const name = key(account);
    clearTimeout(entering.get(name)?.timer);
    const admission = { account, key1: login?.key1, key2: login?.key2 };
    entering.set(name, admission);
    function awaitGameSocket() {
        if (entering.get(name) !== admission) return;
        if (login && !login.gameServerSelected) entering.delete(name);
        else admission.timer = setTimeout(() => entering.delete(name), 60000).unref();
    }
    if (login?.socket?.once && !login.socket.destroyed) login.socket.once('close', awaitGameSocket);
    else awaitGameSocket();
    const run = runs.get(name);
    return run ? close(run, 'Player signed in') : null;
}
function enterGame(ticket, enter) {
    const name = key(ticket.username);
    const admission = entering.get(name);
    if (admission && !utils.sessionMatch(admission, ticket)) fail('Game login session changed.', 403);
    const finish = () => {
        if (entering.get(name) !== admission) fail('Game login session changed.', 403);
        clearTimeout(admission?.timer);
        entering.delete(name);
        return enter(admission?.account ?? ticket.username);
    };
    const run = runs.get(name);
    if (!run) return finish();
    // Normal clients passed password verification on the login socket.
    if (!admission) fail('Sign in through the login server first.', 403);
    return close(run, 'Player signed in').then(finish);
}
async function shutdown() {
    shuttingDown = true;
    const results = await Promise.allSettled([...runs.values()].map(run => close(run, 'Server stopped')));
    const failed = results.find(result => result.status === 'rejected');
    if (failed) throw failed.reason;
}

module.exports = { characterAccount, overview, start, stop, onAuthenticated, enterGame, shutdown };
