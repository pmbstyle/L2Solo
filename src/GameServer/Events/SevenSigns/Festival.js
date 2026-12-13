'use strict';

const R = require('./Rules');
const C = require('./Catalog');
const Event = require('./index');
const FailureLog = require('../../../FailureLog');
const fee = [2700, 4500, 9000, 13500, 18000];
const room = (side, index) => C.festival[R.sides[side] + 'Player'][index];
const spawn = () => invoke('GameServer/World/Generics/SpawnNpcs');

function windowFor(state, cfg, now) {
    const unit = cfg.accelerated ? Math.min(R.MIN, Math.floor(cfg.accelerated / 80)) : R.MIN;
    const opening = state.start + R.pause(cfg);
    const start = opening + Math.floor((now - opening) / (38 * unit)) * 38 * unit + 20 * unit;
    return { unit, start, end: start + 18 * unit };
}

function enter(session, npc, state, cfg, now, stone) {
    const { index, side } = C.guide(npc.fetchSelfId());
    const key = side + '-' + index;
    const slot = windowFor(state, cfg, now);
    R.check(state.period === R.COMPETE && slot.end <= state.next && slot.start > now, 'Registration is closed for this round.');
    R.check(!state.runs[key], 'This room is already reserved.');
    const party = invoke('GameServer/Bot/AI/PartyCompanionService');
    R.check(party.groundLootLeader(session) === session, 'Ask your party leader to register.');
    const group = [session, ...party.membersForLeader(session)];
    R.check(group.length >= cfg.minimum && group.length <= 9, 'Party size must be ' + cfg.minimum + ' to 9.');
    const members = [], names = [];
    for (const s of group) {
        const actor = s.actor, id = actor?.fetchId();
        R.check(actor?.fetchIsOnline() && !actor.isDead() && Event.distance(actor, Event.position(npc)) <= 500
            && actor.fetchLevel() <= R.levels[index] && state.players[id]?.side === side,
        'Everyone must be nearby, eligible for this level and registered on the same side.');
        R.check(!Object.values(state.runs).some(r => r.members.includes(id)) && !members.includes(id), 'Already registered.');
        members.push(id);
        names.push(actor.fetchName());
    }
    const value = R.values[R.stones.indexOf(stone)];
    R.check(value);
    state.pots[index] = R.amount((state.pots[index] || 0) + fee[index]);
    state.runs[key] = { ...slot, index, side, members, names, score: 0, guide: npc.fetchSelfId() };
    return { take: [[stone, fee[index] / value]], message: 'Registered. Stay at the Oracle until ' + new Date(slot.start).toLocaleTimeString() };
}

// Freeze the actual roster in the ledger before starting a wave. A restart
// during a round must not admit late arrivals or split the prize again.
function admit(state, cfg, now, world) {
    const party = invoke('GameServer/Bot/AI/PartyCompanionService');
    for (const [key, round] of Object.entries(state.runs)) {
        if (round.admitted || now < round.start || now >= round.end) continue;
        const leader = Array.from(world.user.sessions).find(s => s.actor?.fetchId() === round.members[0]);
        const group = leader && party.groundLootLeader(leader) === leader
            ? [leader, ...party.membersForLeader(leader)] : [];
        const eligible = new Set();
        for (const s of group) {
            const actor = s.actor, id = actor?.fetchId();
            if (!actor?.fetchIsOnline() || s.characterLeaving || actor.isDead() || actor.fetchLevel() > R.levels[round.index]
                || state.players[id]?.side !== round.side || !round.members.includes(id)) continue;
            if (Event.distance(actor, C.locations[round.guide][0]) < 650) eligible.add(id);
        }
        if (!eligible.has(round.members[0]) || eligible.size < cfg.minimum) {
            delete state.runs[key];
            continue;
        }
        round.names = round.names.filter((_, i) => eligible.has(round.members[i]));
        round.members = round.members.filter(id => eligible.has(id));
        round.admitted = true;
    }
}

function finish(state, now) {
    for (const [key, run] of Object.entries(state.runs)) {
        if (now < run.end) continue;
        delete state.runs[key];
        state.best ??= {};
        if (!run.score || run.end > state.next) continue;
        const result = { side: run.side, score: run.score, members: run.members, names: run.names };
        if (run.score > (state.best[key]?.score || 0)) state.best[key] = result;
        if (run.score > (state.records[run.index]?.score || 0)) state.records[run.index] = result;
    }
}

function kill(session, npc) {
    const run = Event.current(), tag = npc.festivalRun, now = Date.now();
    if (!run || tag.counted || !session.actor) return;
    tag.counted = true;
    tag.respawn = now + tag.delay;
    const id = session.actor.fetchId();
    const round = run.state.runs[tag.key];
    if (!round?.admitted || round.start !== tag.start || now >= round.end || !round.members.includes(id)
        || Event.distance(session.actor, room(round.side, round.index)) > 1300) return;
    return Event.transact(run, state => {
        const live = state.runs[tag.key];
        if (live?.start === tag.start) live.score += tag.offerings;
    }).then(() => Event.send(session, 'Blood offerings +' + tag.offerings))
        .catch(error => FailureLog.note('seven_signs.offerings', error));
}

function sync(run, now) {
    const { world, state, waves } = run;
    const online = new Map();
    for (const session of world.user.sessions) {
        if (session.actor?.fetchIsOnline?.() && session.actor.fetchLocX() <= -72000 && session.actor.fetchLocZ() <= -4500)
            online.set(session.actor.fetchId(), session);
    }
    for (const [key, wave] of waves) {
        if (state.runs[key]?.start === wave.start) continue;
        for (const npc of wave.monsters.values()) spawn().despawnQuestNpc(world, npc);
        waves.delete(key);
    }
    for (const [key, round] of Object.entries(state.runs)) {
        const { start, unit, index, side, guide, members } = round;
        if (!round.admitted || now < start || now >= round.end) continue;
        if (!waves.has(key)) waves.set(key, { start, entered: new Set(), monsters: new Map() });
        const wave = waves.get(key);
        for (const id of members) {
            const s = online.get(id);
            if (!s || wave.entered.has(id) || s.actor.isDead() || s.actor.fetchLevel() > R.levels[index]) continue;
            if (Event.distance(s.actor, C.locations[guide][0]) < 650) {
                Event.teleport(s, room(side, index));
                wave.entered.add(id);
            }
        }
        const elapsed = (now - start) / unit;
        if (elapsed < 2) continue;
        for (const [kind, minute, offerings] of [['Primary', 2, 1], ['Secondary', 9, 2], ['Chest', 15, 5]]) {
            if (elapsed < minute) continue;
            const rows = C.festival[R.sides[side] + kind][index];
            rows.forEach((pt, i) => {
                if (kind === 'Primary' && [4, 9].includes(pt[4] % 10)) return;
                const slot = kind + i;
                const old = wave.monsters.get(slot);
                if (old && (!old.isDead() || kind === 'Chest' || now < old.festivalRun.respawn)) return;
                const tag = { start, key, offerings, members, delay: kind === 'Secondary' ? unit / 2 : unit,
                    swarmAt: start + (kind === 'Primary' ? 5 : 12) * unit };
                const npc = spawn().spawnChildNpc(world, C.template(pt[4]), C.coords(pt), { festivalRun: tag });
                wave.monsters.set(slot, npc);
            });
        }
    }
    // Also return characters who reconnect in an arena after a round or server restart.
    for (const [id, session] of online) {
        if (session.actor.isDead()) continue;
        for (const side of [1, 2]) for (let index = 0; index < 5; index++) {
            if (Event.distance(session.actor, room(side, index)) > 1030) continue;
            const live = state.runs[side + '-' + index];
            if (live?.admitted && live.members.includes(id) && now >= live.start && now < live.end) continue;
            Event.teleport(session, C.locations[(side === 2 ? 8127 : 8137) + index][0]);
            break;
        }
    }
}

module.exports = { fee, room, windowFor, enter, admit, finish, kill, sync };
