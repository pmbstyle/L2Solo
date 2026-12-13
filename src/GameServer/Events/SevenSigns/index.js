'use strict';

const R = require('./Rules');
const C = require('./Catalog');
const Index = require('../../World/NpcObjectIndex');
const InventoryLimits = require('../../Inventory/InventoryLimits');
const InventoryQueue = require('../../Inventory/InventoryMutationQueue');
const Templates = require('../../Item/ItemTemplateIndex');
const FailureLog = require('../../../FailureLog');
const response = () => invoke('GameServer/Network/Response');
const db = () => invoke('Database');
const item = id => Templates.findStrictRequired(invoke('GameServer/DataCache').items, id);
const position = actor => [actor.fetchLocX(), actor.fetchLocY(), actor.fetchLocZ(), actor.fetchHead?.() || 0];
const distance = (actor, xyz) => Math.hypot(...position(actor).slice(0, 3).map((v, i) => v - xyz[i]));
const send = (session, text) => session.dataSendToMe(response().speak(session.actor, { kind: 0, text }));
function teleport(session, point, followCompanions = false) {
    invoke(path.actor).teleportTo(session, session.actor, C.coords(point), { immediate: true, followCompanions });
}

let current;
function stop(world) {
    if (current?.world !== world) return;
    clearInterval(current.timer);
    if (current.objects.size || current.waves.size) {
        const Spawn = invoke('GameServer/World/Generics/SpawnNpcs');
        for (const npc of current.objects.keys()) Spawn.despawnQuestNpc(world, npc);
        current.objects.clear();
        for (const wave of current.waves.values()) {
            for (const npc of wave.monsters.values()) Spawn.despawnQuestNpc(world, npc);
        }
        current.waves.clear();
    }
    require('./Ground').set(null);
    current = null;
}

function checkNpc(session, npc) {
    const actor = session.actor;
    R.check(current && actor && npc && session.activeNpcTalk?.objectId === npc.fetchId()
        && session.activeNpcTalk.selfId === npc.fetchSelfId() && Index.find(current.world, npc.fetchId()) === npc
        && !npc.isDead?.() && !actor.isDead?.() && actor.fetchIsOnline?.() !== false && !session.characterLeaving
        && !session.activeTrade && !session.botTrade && !session.activeEnchantItem && !actor.fetchPrivateStoreType?.()
        && !actor.state?.fetchCombats?.() && !actor.state?.fetchCasts?.() && !actor.state?.fetchHits?.()
        && session.persistenceMode !== 'ephemeral' && distance(actor, position(npc)) <= 250,
    'Speak to the NPC nearby, outside combat and trade.');
}

function inventoryPlan(actor, plan) {
    const bag = actor.backpack;
    const take = plan.take || [];
    const give = (plan.give || []).map(([selfId, amount]) => {
        const row = item(selfId);
        return { selfId, name: row.template.name, amount: R.amount(amount), slot: row.etc.slot || 0,
            stackable: row.etc.stackable === true };
    });
    const mass = rows => rows.reduce((sum, [id, n]) => sum + item(id).template.mass * R.amount(n), 0);
    if (give.length) R.check(bag.fetchTotalLoad() + mass(plan.give) - mass(take) <= actor.fetchMaxLoad(), 'Your load is too heavy.');
    return { ...plan, give, take, capacity: InventoryLimits.forActor(actor), usable(row) {
        const held = bag.fetchItemRaw(row.id);
        return held && held.fetchSelfId() === row.selfId && held.fetchAmount() === row.amount
            && !held.fetchPetLocked?.() && !held.fetchEquipped() && (!plan.plain || !held.fetchEnchantLevel());
    } };
}

function publishInventory(session, actor, { changed, inserted, transformed }) {
    if (transformed) {
        const held = actor.backpack.fetchItemRaw(transformed.id);
        if (held) held.model = { ...utils.crushOb(item(transformed.selfId)), ...transformed, equipped: false };
    }
    if (!transformed && !changed.length && !inserted.length) return;
    const bag = actor.backpack;
    for (const row of changed) {
        if (row.amount) bag.updateAmount(row.id, row.amount);
        else bag.items = bag.items.filter(i => i.fetchId() !== row.id);
    }
    for (const row of inserted) bag.insertItem(row.id, row.selfId, row);
    if (transformed || changed.some(row => !row.amount)) {
        invoke('GameServer/Item/Item').bindInventory(bag);
        bag.inventoryRevision = (bag.inventoryRevision || 0) + 1;
    }
    if (session.actor !== actor) return;
    session.dataSendToMe(response().itemsList(bag.fetchItems()));
    session.dataSendToMe(response().userInfo(actor));
}

async function transact(run, build, session, npc, coldIds) {
    const actor = session?.actor;
    const cfg = run.cfg;
    return db().sevenSignsTransaction(actor?.fetchId(), saved => {
        R.check(current === run);
        const now = Date.now();
        const state = saved || R.initial(now, cfg);
        if (state.schedule !== undefined && state.schedule !== cfg.accelerated) {
            // Keep votes, balances and current period when switching clocks.
            state.start = cfg.accelerated ? now : R.initial(now, cfg).start;
            state.next = state.period % 2 ? R.nextWeek(state.start, cfg) : state.start + R.pause(cfg);
        }
        state.schedule = cfg.accelerated;
        require('./Festival').finish(state, now);
        R.advance(state, now, cfg);
        if (actor) {
            R.check(session.actor === actor);
            checkNpc(session, npc);
        }
        const plan = build?.(state, cfg, now) || {};
        return { ...(actor ? inventoryPlan(actor, plan) : plan), state };
    }, (plan, inventory) => {
        if (current !== run) return;
        for (const id of coldIds || (actor ? [actor.fetchId()] : [])) {
            if (plan.state.players[id]?.side && !run.state?.players[id]?.side) (run.newMembers ??= new Set()).add(id);
        }
        run.state = plan.state;
        require('./Ground').set(run);
        if (inventory) publishInventory(session, actor, inventory);
    }, coldIds);
}

async function interact(session, npc, build) {
    const run = current;
    checkNpc(session, npc);
    R.check(!session.sevenSignsPending, 'Wait for your current exchange.');
    session.sevenSignsPending = true;
    try {
        const actor = session.actor;
        const plan = await InventoryQueue.run(InventoryQueue.target(actor), () => {
            R.check(session.actor === actor);
            return transact(run, build, session, npc);
        });
        if (current === run) plan.after?.();
        return plan;
    } finally { delete session.sevenSignsPending; }
}

async function tick(run) {
    if (run.busy || current !== run) return;
    run.busy = true;
    try {
        let now = Date.now();
        if (!run.state || now >= run.state.next || Object.values(run.state.runs).some(r =>
            now >= r.end || !r.admitted && now >= r.start)) {
            await transact(run, (state, cfg, at) => require('./Festival').admit(state, cfg, at, run.world));
            now = Date.now();
        }
        if (current !== run) return;
        const state = run.state;
        const phase = state.cycle + '/' + state.period;
        if (run.phase !== phase) {
            run.phase = phase;
            for (const s of run.world.user.sessions) {
                if (!s.actor?.fetchIsOnline?.()) continue;
                welcome(s);
                send(s, 'Seven Signs - ' + R.periods[state.period] + (state.period >= R.RESULTS ? '. Winner: ' + R.sides[state.winner] : ''));
            }
        }
        require('./World').sync(run, now);
        require('./Festival').sync(run, now);
        require('./Bots').schedule(run, now);
    } finally { run.busy = false; }
}

async function start(world) {
    const cfg = R.settings();
    if (!cfg.enabled) return;
    const run = current = { world, cfg, objects: new Map(), waves: new Map() };
    await tick(run);
    if (current === run) {
        run.timer = setInterval(() => tick(run).catch(error => FailureLog.note('seven_signs.tick', error)), 1000).unref();
    }
}

function welcome(session) {
    const state = current?.state;
    if (!state) return;
    session.dataSendToMe(response().signsSky(state.period === R.VALIDATE ? state.winner : R.NONE));
}
function mayEnter(actor, seal) {
    return !current?.cfg.restrictDungeons || R.accessible(current.state, actor.fetchId(), seal);
}
function strife() {
    const state = current?.state;
    return state && R.controls(state, R.STRIFE) ? state.owners[R.STRIFE] : 0;
}
function canUse(session, npc) {
    if (!npc?.sevenSigns || npc.fetchSelfId() === 8092) return true;
    const state = current?.state;
    const seal = npc.fetchSelfId() === 8126 ? R.GNOSIS : R.AVARICE;
    return state && R.controls(state, seal) && state.players[session.actor.fetchId()]?.side === state.winner;
}
// Keep the castle's placement ticket and role, use the corresponding C4 guard stats.
function mercenary(template) {
    const side = strife();
    const index = template.selfId - 12301;
    if (!side || index < 0 || index > 9) return;
    const id = (side === R.DAWN ? 12722 : 12752) + index;
    const [name, level, maxHp, maxMp, pAtk, pDef, mAtk, mDef, atkSpd, castSpd] = C.mercenaries[id];
    template.selfId = id;
    Object.assign(template.template, { name, level });
    Object.assign(template.vitals, { maxHp, maxMp });
    Object.assign(template.stats, { pAtk, pDef, mAtk, mDef, atkSpd, castSpd });
}

function status(actor, page = 1) {
    return require('./Status')(current?.state, actor.fetchId(), page);
}

module.exports = { current: () => current, start, stop, tick, interact, transact, checkNpc, welcome, mayEnter, canUse,
    item, position, distance, teleport, send, mercenary, status, strife, taxLimit: () => [15, 5, 25][strife()] };
