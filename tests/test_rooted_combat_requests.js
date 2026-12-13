'use strict';

const assert = require('assert');
require('../src/Global');
const AttackRequest = invoke('GameServer/Actor/Generics/AttackRequest');
const AttackExec = invoke('GameServer/Actor/Generics/AttackExec');
const SkillRequest = invoke('GameServer/Actor/Generics/SkillRequest');
const SkillExec = invoke('GameServer/Actor/Generics/SkillExec');
const Automation = invoke('GameServer/Automation');
const State = invoke('GameServer/Model/State');
const Store = invoke('GameServer/Effects/EffectStore');
const World = invoke('GameServer/World/World');
const Attack = invoke('GameServer/Actor/Attack');
const ServerResponse = invoke('GameServer/Network/Response');

async function run() {
    const saved = { npc: World.fetchNpc, user: World.fetchUser, peace: utils.isInPeaceZone };
    const packets = [], hits = [], casts = [];
    const skill = { fetchSelfId: () => 54, fetchTargetKind: () => 'enemy', fetchDistance: () => 600 };
    const target = { x: 40, flag: 1, karma: 0,
        fetchId: () => 2000002, fetchLocX() { return this.x; }, fetchLocY: () => 0, fetchLocZ: () => 0,
        fetchRadius: () => 8, fetchPvpFlag() { return this.flag; }, fetchKarma() { return this.karma; } };
    const actor = { effects: {}, state: new State(), automation: new Automation(),
        fetchName: () => 'RootedFighter',
        fetchId: () => 2000001, fetchLocX: () => 0, fetchLocY: () => 0, fetchLocZ: () => 0,
        fetchHead: () => 0, fetchRadius: () => 8, fetchDestId: () => target.fetchId(),
        isDead: () => false, isBlocked() { return this.state.isBlocked(); }, canUseSkill: () => true,
        backpack: { fetchTotalWeaponKind: () => 'Weapon.DualFist' },
        skillset: { fetchSkill: () => skill },
        attack: Object.assign(new Attack(), { meleeHit() { hits.push(target.x); }, remoteHit() { casts.push(target.x); } }) };
    const session = { actor, dataSendToMe(packet) { packets.push(packet); },
        dataSendToMeAndOthers(packet) { packets.push(packet); } };
    actor.session = session;
    const drain = () => new Promise(resolve => setImmediate(resolve));
    try {
        World.fetchNpc = () => Promise.reject(new Error('npc_not_found'));
        World.fetchUser = () => Promise.resolve(target);
        utils.isInPeaceZone = () => false;
        Store.apply(actor, { key: 'root', category: 'root', type: 'debuff', id: 1201, durationMs: 60000 });
        AttackRequest(session, actor, { id: target.fetchId(), ctrl: false });
        await drain();
        assert.deepStrictEqual(hits, [40], 'rooted players must attack a nearby purple bot without a position acknowledgement');
        assert.strictEqual(actor.storedAttack, undefined, 'root must not strand the attack in the movement handshake');
        assert.strictEqual(actor.state.inMotion(), false);

        target.x = 200;
        AttackRequest(session, actor, { id: target.fetchId(), ctrl: true });
        await drain();
        assert.strictEqual(hits.length, 1, 'root must not allow melee damage outside weapon range');
        assert.strictEqual(actor.state.inMotion(), false, 'root must not schedule a chase');

        SkillRequest(session, actor, { selfId: 54, ctrl: false });
        await drain();
        assert.deepStrictEqual(casts, [200], 'rooted players must cast an in-range skill without moving');
        assert.strictEqual(actor.storedSpell, undefined);
        target.x = 601;
        SkillRequest(session, actor, { selfId: 54, ctrl: true });
        await drain();
        assert.strictEqual(casts.length, 1, 'root must not allow approaching an out-of-range skill target');
        assert(!packets.some(p => p[0] === 0x01 || p[0] === 0x60), 'rooted combat must never announce movement');

        // Reproduce skill opener -> purple defender -> ordinary attack with
        // no debuff. Permission is rechecked when the approach completes.
        Store.remove(actor, 'root');
        actor.automation.scheduleAction = (_s, _a, _t, _r, callback) => callback();
        target.x = 40;
        const beforeRequest = hits.length;
        actor.storedSpell = { id: target.fetchId(), selfId: 54 };
        AttackRequest(session, actor, { id: target.fetchId(), ctrl: true });
        await drain();
        assert.strictEqual(hits.length, beforeRequest + 1,
            'an ordinary attack must start without waiting for ValidatePosition after StopMove');
        assert.strictEqual(actor.storedAttack, undefined, 'a late position update must not replay the attack');
        assert.strictEqual(actor.storedSpell, undefined, 'the new attack replaces an older pending spell');

        const mob = { ...target, fetchId: () => 1000001, fetchAttackable: () => true };
        World.fetchNpc = () => Promise.resolve(mob);
        AttackRequest(session, actor, { id: mob.fetchId(), ctrl: false });
        await drain();
        assert.strictEqual(hits.length, beforeRequest + 2, 'a mob attack also starts without a position acknowledgement');

        // Repeated clicks keep the current chase, but a different target
        // replaces it immediately instead of waiting for its old arrival.
        actor.state.setTowards('melee');
        actor.automation.setDestId(mob.fetchId());
        AttackRequest(session, actor, { id: mob.fetchId(), ctrl: false });
        await drain();
        assert.strictEqual(hits.length, beforeRequest + 2, 'do not restart the same active chase');
        World.fetchNpc = () => Promise.reject(new Error('npc_not_found'));
        AttackRequest(session, actor, { id: target.fetchId(), ctrl: true });
        await drain();
        assert.strictEqual(hits.length, beforeRequest + 3, 'retargeting an active chase starts the replacement immediately');

        for (const [flag, karma, ctrl, allowed] of [[1, 0, false, true], [0, 1, false, true],
            [0, 0, false, false], [0, 0, true, true]]) {
            target.flag = flag; target.karma = karma;
            const hitCount = hits.length, castCount = casts.length;
            AttackExec(session, actor, { id: target.fetchId(), ctrl });
            SkillExec(session, actor, { id: target.fetchId(), selfId: 54, ctrl });
            await drain();
            assert.strictEqual(hits.length - hitCount, Number(allowed), `attack permission: flag=${flag}, karma=${karma}, ctrl=${ctrl}`);
            assert.strictEqual(casts.length - castCount, Number(allowed), `skill permission: flag=${flag}, karma=${karma}, ctrl=${ctrl}`);
        }
        utils.isInPeaceZone = () => true;
        target.flag = 1;
        const hitCount = hits.length, castCount = casts.length;
        AttackExec(session, actor, { id: target.fetchId(), ctrl: true });
        SkillExec(session, actor, { id: target.fetchId(), selfId: 54, ctrl: true });
        await drain();
        assert.strictEqual(hits.length, hitCount, 'a purple target must remain protected in a peace zone');
        assert.strictEqual(casts.length, castCount, 'hostile skills must respect peace zones');
    } finally {
        World.fetchNpc = saved.npc; World.fetchUser = saved.user; utils.isInPeaceZone = saved.peace;
        actor.automation.abortAll(actor, { notifyClient: false });
    }
    await testAttackExecMissingTargetAndNpcError();
    console.log('Rooted combat and PvP request checks passed');
}

async function testAttackExecMissingTargetAndNpcError() {
    const saved = {
        npc: World.fetchNpc,
        user: World.fetchUser,
        peace: utils.isInPeaceZone,
        warn: utils.infoWarn
    };
    const packets = [], hits = [], warns = [];
    const mob = {
        fetchId: () => 1000001, fetchLocX: () => 40, fetchLocY: () => 0, fetchLocZ: () => 0,
        fetchRadius: () => 8, fetchAttackable: () => true
    };
    let dead = false;
    const actor = {
        effects: {}, state: new State(), automation: new Automation(),
        fetchName: () => 'HeadlessChar1', fetchId: () => 2000001,
        fetchLocX: () => 0, fetchLocY: () => 0, fetchLocZ: () => 0,
        fetchHead: () => 0, fetchRadius: () => 8, fetchDestId: () => 1000001,
        isDead: () => dead, isBlocked() { return this.state.isBlocked(); },
        backpack: { fetchTotalWeaponKind: () => 'Weapon.DualFist' },
        attack: Object.assign(new Attack(), { meleeHit(_s, target) { hits.push(target.fetchId()); } })
    };
    actor.automation.scheduleAction = (_s, _a, _t, _r, cb) => cb();
    const session = {
        actor,
        dataSendToMe(packet) { packets.push(packet); },
        dataSendToMeAndOthers(packet) { packets.push(packet); }
    };
    actor.session = session;
    const drain = () => new Promise(resolve => setImmediate(resolve));
    const actionFailedBytes = ServerResponse.actionFailed();

    try {
        utils.isInPeaceZone = () => false;
        utils.infoWarn = (...args) => { warns.push(args.join(' ')); };

        // Positive control: live attackable NPC hits with no ActionFailed or warning.
        World.fetchNpc = () => Promise.resolve(mob);
        World.fetchUser = () => Promise.reject(new Error('user_not_found'));
        AttackExec(session, actor, { id: mob.fetchId(), ctrl: false });
        await drain();
        assert.deepStrictEqual(hits, [mob.fetchId()]);
        assert.strictEqual(packets.length, 0);
        assert.strictEqual(warns.length, 0);

        // Missing target: must send ActionFailed and not log noisy user_not_found.
        World.fetchNpc = () => Promise.reject(new Error('npc_not_found'));
        World.fetchUser = () => Promise.reject(new Error('user_not_found'));
        AttackExec(session, actor, { id: 9999999, ctrl: false });
        await drain();
        assert.strictEqual(hits.length, 1);
        assert.strictEqual(
            packets.some(p => Buffer.isBuffer(p) && p.equals(actionFailedBytes)),
            true,
            'missing target in AttackExec must send ActionFailed so C4 client input is not locked'
        );
        assert.strictEqual(warns.some(w => w.includes('user_not_found')), false);

        // Unexpected NPC handler error: must be logged, send ActionFailed, and not fall through to fetchUser.
        packets.length = 0;
        warns.length = 0;
        let userFallbackCalled = false;
        World.fetchNpc = () => Promise.resolve({
            fetchId: () => 1000002,
            fetchAttackable() { throw new Error('synthetic_npc_handler_boom'); }
        });
        World.fetchUser = () => {
            userFallbackCalled = true;
            return Promise.reject(new Error('user_not_found'));
        };
        AttackExec(session, actor, { id: 1000002, ctrl: false });
        await drain();
        assert.strictEqual(userFallbackCalled, false);
        assert.strictEqual(
            packets.some(p => Buffer.isBuffer(p) && p.equals(actionFailedBytes)),
            true,
            'unexpected NPC handler error in AttackExec must send ActionFailed'
        );
        assert.strictEqual(warns.some(w => w.includes('synthetic_npc_handler_boom')), true);

        // Unexpected user handler error: must be logged and send ActionFailed.
        packets.length = 0;
        warns.length = 0;
        World.fetchNpc = () => Promise.reject();
        World.fetchUser = () => Promise.resolve({
            fetchId: () => 2000003,
            fetchPvpFlag() { throw new Error('synthetic_user_handler_boom'); }
        });
        AttackExec(session, actor, { id: 2000003, ctrl: false });
        await drain();
        assert.strictEqual(
            packets.some(p => Buffer.isBuffer(p) && p.equals(actionFailedBytes)),
            true,
            'unexpected user handler error in AttackExec must send ActionFailed'
        );
        assert.strictEqual(warns.some(w => w.includes('synthetic_user_handler_boom')), true);

        // Unexpected World.fetchUser error: must be logged and send ActionFailed.
        packets.length = 0;
        warns.length = 0;
        World.fetchNpc = () => Promise.reject();
        World.fetchUser = () => Promise.reject(new Error('synthetic_user_lookup_boom'));
        AttackExec(session, actor, { id: 2000004, ctrl: false });
        await drain();
        assert.strictEqual(
            packets.some(p => Buffer.isBuffer(p) && p.equals(actionFailedBytes)),
            true,
            'unexpected fetchUser error in AttackExec must send ActionFailed'
        );
        assert.strictEqual(warns.some(w => w.includes('synthetic_user_lookup_boom')), true);

        // Inactive or superseded requests must not send stale ActionFailed on missing targets.
        World.fetchNpc = () => Promise.reject(new Error('npc_not_found'));
        World.fetchUser = () => Promise.reject(new Error('user_not_found'));
        for (const [label, before, after] of [
            ['dead actor', () => { dead = true; }, () => { dead = false; }],
            ['replaced actor', () => { session.actor = {}; }, () => { session.actor = actor; }],
            ['leaving session', () => { session.characterLeaving = true; }, () => { session.characterLeaving = false; }],
            ['destroyed socket', () => { session.socket = { destroyed: true }; }, () => { delete session.socket; }],
            ['superseded move generation', () => { actor.moveRequestGeneration = 1; }, () => { actor.moveRequestGeneration = 0; }]
        ]) {
            packets.length = 0;
            warns.length = 0;
            if (label === 'superseded move generation') {
                AttackExec(session, actor, { id: 9999999, ctrl: false });
                before();
            } else {
                before();
                AttackExec(session, actor, { id: 9999999, ctrl: false });
            }
            await drain();
            after();
            assert.strictEqual(packets.length, 0, `${label}: must not send stale ActionFailed`);
            assert.strictEqual(warns.length, 0, `${label}: must not log noisy user_not_found`);
        }
    } finally {
        World.fetchNpc = saved.npc;
        World.fetchUser = saved.user;
        utils.isInPeaceZone = saved.peace;
        utils.infoWarn = saved.warn;
        actor.automation.abortAll(actor, { notifyClient: false });
    }
}
run().catch(error => { console.error(error); process.exitCode = 1; });
