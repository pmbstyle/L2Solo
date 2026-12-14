'use strict';
const AggroRange = invoke('GameServer/Npc/NpcAggroRange');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPullEstPullSize',
    'botPullEstLiveMinions',
    'BotPullEstPack',
    'botPullEstMinionJoiners',
    'botPullEstAnnotateSpot'
])();

const idKey = (v) => (v === undefined ? undefined : v === null ? 'null' : `${typeof v}:${String(v)}`);
const packRec = (npc, aggroRadius) => ({
    idKey: idKey(npc.id),
    leaderKey: idKey(npc.leader),
    groupKey: idKey(npc.leader ?? npc.id),
    selfId: Number(npc.selfId || 0),
    clan: typeof npc.clan === 'string' ? npc.clan : npc.clan ? String(npc.clan) : '',
    helpRadius: Number(npc.helpRadius),
    hostile: npc.hostile === true,
    minion: Boolean(npc.minion),
    x: Number(npc.x),
    y: Number(npc.y),
    z: Number(npc.z),
    aggroRange: Number(AggroRange.of(npc.selfId, aggroRadius))
});

function record(npc) {
    return {
        id: npc.fetchId?.(),
        selfId: Number(npc.fetchSelfId?.() || 0),
        clan: String(npc.fetchClanName?.() || '').trim(),
        helpRadius: Math.max(0, Number(npc.fetchClanHelpRadius?.()) || 0),
        hostile: npc.fetchHostile?.() === true,
        minion: !!npc.minionLeader,
        leader: npc.minionLeader?.fetchId?.(),
        x: npc.fetchLocX(), y: npc.fetchLocY(), z: npc.fetchLocZ()
    };
}

function pullSize(target, neighbours = [], rules = {}, minions = 0) {
    if (!neighbours.length) return 1 + (Number(minions) > 0 ? Number(minions) : 0);
    const skip = neighbours.indexOf(target);
    return addon.botPullEstPullSize(
        packRec(target, rules.aggroRadius),
        neighbours.map((n) => packRec(n, rules.aggroRadius)),
        skip >= 0 ? skip : undefined,
        Number(rules.assistZ),
        Number(rules.aggroZ),
        Number(minions)
    );
}

function liveMinions(target, records) {
    if (!records?.length) return 0;
    return addon.botPullEstLiveMinions(
        idKey(target.id),
        idKey(target.leader ?? target.id),
        records.map((r) => packRec(r, undefined))
    );
}

function packIndex(records, rules) {
    const recordIndex = new Map();
    records.forEach((r, i) => recordIndex.set(r, i));
    const native = new addon.BotPullEstPack(
        records.map((r) => packRec(r, rules?.aggroRadius)),
        Number(rules?.assistZ),
        Number(rules?.aggroZ)
    );
    return { reach: native.reach, cells: { size: native.cellsCount() }, records, rules, _native: native, _recordIndex: recordIndex };
}

const packPull = (target, pack) => pack._native.packPull(packRec(target, pack.rules?.aggroRadius), pack._recordIndex?.get(target));

function minionJoiners(groupsByBoss) {
    if (!groupsByBoss) return new Map();
    const entries = Array.from(groupsByBoss, ([bossId, groups]) => ({
        bossId: Number(bossId),
        groups: groups.map((g) => ({ minionId: Number(g.minionId), min: Number(g.min), max: Number(g.max) }))
    }));
    return new Map(addon.botPullEstMinionJoiners(entries).map((e) => [e.npcId, e.joiners]));
}

function annotate(spots, rules, joiners = new Map()) {
    let entries = 0, pulls = 0;
    const jIds = new Float64Array(joiners.size), jCounts = new Float64Array(joiners.size);
    let jIdx = 0;
    for (const [id, cnt] of joiners) { jIds[jIdx] = Number(id); jCounts[jIdx] = Number(cnt); jIdx++; }
    for (const spot of spots) {
        const records = spot.records || [], npcEntries = spot.npcEntries || [];
        entries += npcEntries.length;
        if (records.length && npcEntries.length) {
            const selfIds = new Float64Array(npcEntries.length);
            for (let i = 0; i < npcEntries.length; i++) selfIds[i] = Number(npcEntries[i].selfId);
            const res = addon.botPullEstAnnotateSpot(
                records.map((r) => packRec(r, rules?.aggroRadius)),
                selfIds,
                Number(rules?.assistZ),
                Number(rules?.aggroZ),
                jIds,
                jCounts
            );
            for (const item of res) {
                npcEntries[item.entryIndex].pulls = item.pulls;
                npcEntries[item.entryIndex].pull = item.pull;
                pulls++;
            }
        }
        delete spot.records;
    }
    return { entries, pulls };
}

function packFactor(k, areaShare = 0) {
    const share = Math.max(0, Math.min(1, Number(areaShare) || 0));
    return ((k + 1) / 2) * (1 - share) + k * share;
}

function pullView(target, k, areaShare = 0) {
    if (!(k > 1)) return target;
    const pack = packFactor(k, areaShare);
    return { ...target, maxHp: target.maxHp * k, pAtk: target.pAtk * pack, pull: k, pack, unitPAtk: target.pAtk };
}

function repack(view, areaShare = 0) {
    if (!(Number(view?.pull) > 1) || !Number.isFinite(Number(view.unitPAtk))) return view;
    const pack = packFactor(view.pull, areaShare);
    return pack === view.pack ? view : { ...view, pAtk: view.unitPAtk * pack, pack };
}

const packOf = (view) => (view?.pack > 0 ? view.pack : view?.pull > 1 ? packFactor(view.pull) : 1);

function pullsOf(entry) {
    if (Array.isArray(entry?.pulls) && entry.pulls.length) return entry.pulls;
    const mean = Number(entry?.pull) || 1;
    if (!(mean > 1)) return [[1, 1]];
    const whole = Math.floor(mean), part = mean - whole;
    return part > 0 ? [[whole, 1 - part], [whole + 1, part]] : [[whole, 1]];
}

function rollPulls(pulls, rng) {
    if (pulls.length === 1) return pulls[0]?.[0] || 1;
    let total = 0;
    for (let i = 0; i < pulls.length; i++) total += pulls[i][1];
    if (!(total > 0)) return pulls[0]?.[0] || 1;
    let needle = rng() * total;
    for (let i = 0; i < pulls.length; i++) if ((needle -= pulls[i][1]) < 0) return pulls[i][0];
    return pulls[pulls.length - 1]?.[0] || 1;
}

module.exports = { record, pullSize, liveMinions, packIndex, packPull, minionJoiners, annotate, packFactor, pullView, repack, packOf, pullsOf, rollPulls };
