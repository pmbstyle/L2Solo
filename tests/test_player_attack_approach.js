const assert = require('assert');
require('../src/Global');
const World = invoke('GameServer/World/World');
const Automation = invoke('GameServer/Automation');
const State = invoke('GameServer/Model/State');
const Timer = invoke('GameServer/Timer');
const Attack = invoke('GameServer/Actor/Attack');
const Request = invoke('GameServer/Actor/Generics/AttackRequest');
const Range = invoke('GameServer/Actor/AttackRange');
const Backpack = invoke('GameServer/Actor/Backpack');
const Item = invoke('GameServer/Item/Item');
const Formulas = invoke('GameServer/Formulas');
const PvpFlag = invoke('GameServer/Actor/PvpFlag');
const SkillExec = invoke('GameServer/Actor/Generics/SkillExec');
const EffectStore = invoke('GameServer/Effects/EffectStore');
const EffectRestrictions = invoke('GameServer/Effects/EffectRestrictions');
const SpoilSweep = invoke('GameServer/Npc/SpoilSweep');

(async () => {
    const saved = { npc: World.fetchNpc, user: World.fetchUser, start: Timer.start, clear: Timer.clear,
        chance: Formulas.calcHitChance, peace: utils.isInPeaceZone, now: Date.now,
        timeout: global.setTimeout, clearTimeout: global.clearTimeout, mark: PvpFlag.mark };
    let starts = 0;
    let now = 10000;
    try {
        PvpFlag.mark = () => {}; // a swing on a player flags the attacker; its packets are not under test
        Date.now = () => now;
        global.setTimeout = (callback, ms) => ({ callback, ms });
        global.clearTimeout = () => {};
        Timer.start = (handler, callback, ms) => { handler.timer = { callback, due: now + ms }; starts++; };
        Timer.clear = handler => { delete handler.timer; };
        Formulas.calcHitChance = () => true;
        utils.isInPeaceZone = () => false;
        for (const npc of [true, false]) {
            for (const kind of ['Weapon.DualFist', 'Weapon.Bow', 'Weapon.Pole']) {
                const packets = [], hits = [], damage = [];
                const liveArcher = npc && kind === 'Weapon.DualFist';
                const actor = { x: liveArcher ? -96531 : 0, y: liveArcher ? 106263 : 0, z: liveArcher ? -3368 : 0,
                    mp: 20, fetchMp() { return this.mp; }, setMp(mp) { this.mp = mp; }, statusUpdateVitals() {},
                    effects: {}, state: new State(), automation: new Automation(), attack: new Attack(),
                    fetchId: () => 2000001, fetchLocX() { return this.x; }, fetchLocY() { return this.y; }, fetchLocZ() { return this.z; },
                    setLocXYZ(coords) { this.x = coords.locX; this.y = coords.locY; this.z = coords.locZ; },
                    fetchHead: () => 0, fetchRadius: () => 11, fetchDestId: () => target.fetchId(),
                    fetchCollectiveRunSpd: () => 148, fetchCollectiveAtkSpd: () => 333,
                    isDead: () => false, isBlocked() { return this.state.isBlocked(); },
                    backpack: { fetchTotalWeaponKind: () => kind } };
                if (kind === 'Weapon.Bow') {
                    actor.backpack = new Backpack({ items: [], paperdoll: {} });
                    actor.backpack.items = [
                        new Item(1, { selfId: 14, kind, rank: 'none', mp: 2, equipped: true, slot: 14 }),
                        new Item(2, { selfId: 17, kind: 'Other.Arrow', amount: 20, stackable: true })
                    ];
                }
                const target = { x: liveArcher ? -96020.55687530595 : 1000, state: new State(), effects: {},
                    fetchId: () => npc ? 1000001 : 2000002, fetchLocX() { return this.x; },
                    fetchLocY: () => liveArcher ? 105651.7626375404 : 0, fetchLocZ: () => liveArcher ? -3371 : 0,
                    fetchRadius: () => liveArcher ? 14 : 10, fetchAttackable: () => npc, fetchPvpFlag: () => 1, isDead: () => false };
                if (npc) target.fetchKind = () => 'Monster';
                const session = { actor, persistenceMode: 'ephemeral', dataSendToMe() {}, dataSendToMeAndOthers: packet => packets.push(packet) };
                actor.session = session;
                actor.attack.resolveMeleeTargets = () => [target];
                actor.attack.prepareMeleeHit = () => ({ damage: 10, flags: 0 });
                actor.attack.queueTimer = callback => hits.push(callback);
                actor.attack.hit = () => damage.push(10);
                actor.attack.applyDamageAbsorb = () => {};
                World.fetchNpc = () => npc ? Promise.resolve(target) : Promise.reject(new Error('not_npc'));
                World.fetchUser = () => Promise.resolve(target);
                const drain = () => new Promise(setImmediate);
                Request(session, actor, { id: target.fetchId(), ctrl: true });
                await drain();
                assert.strictEqual(actor.state.fetchTowards(), 'melee', 'weapon approach must be distinguished from spell approach');
                const pending = actor.automation.timer.action.timer;
                const count = starts;
                for (let i = 0; i < 10; i++) {
                    Request(session, actor, { id: target.fetchId(), ctrl: true });
                    await drain();
                }
                assert.strictEqual(starts, count, 'repeated attack clicks must not postpone arrival');
                assert.strictEqual(actor.automation.timer.action.timer, pending);
                const approach = packets.find(p => p[0] === 0x60);
                const offset = approach.readInt32LE(9);
                const allowed = Range.effectiveRange(actor, target, Range.fetchNormalAttackRange(actor));
                assert(offset < allowed, 'approach should stop inside attack range, leaving room for coordinate rounding');
                // Replay the live failure: the last client acknowledgement
                // arrives about 50 units before the final stopping point.
                // No additional ValidatePosition follows when the client stops.
                if (liveArcher) actor.setLocXYZ({ locX: -96095, locY: 105739, locZ: -3357 });
                else actor.x = target.x - offset - 50;
                assert(!Range.isWithinRange(actor, target, Range.fetchNormalAttackRange(actor)));
                now = pending.due;
                pending.callback();
                assert(actor.state.fetchHits(), 'arrival at a stationary target must begin the real attack');
                hits.shift()();
                assert.deepStrictEqual(damage, [10]);
                actor.state.setHits(false); actor.attack.clearTimers(); hits.length = 0;
                const beforeNear = starts;
                Request(session, actor, { id: target.fetchId(), ctrl: true });
                await drain();
                assert.strictEqual(starts, beforeNear, 'an already reachable target needs no movement timer');
                assert(actor.state.fetchHits());

                actor.state.setHits(false); hits.length = 0;
                target.x += 1000;
                Request(session, actor, { id: target.fetchId(), ctrl: true });
                await drain();
                const oldArrival = actor.automation.timer.action.timer;
                target.x += 1000;
                now = oldArrival.due;
                oldArrival.callback();
                assert(!actor.state.fetchHits(), 'arrival at the old position must not hit an escaping target');
                assert.strictEqual(hits.length, 0, 'an escaped target must not schedule remote damage');
                assert.notStrictEqual(actor.automation.timer.action.timer, oldArrival, 'the escape starts another approach');
                actor.automation.abortAll(actor, { notifyClient: false });
                assert.strictEqual(actor.automation.timer.action.timer, undefined, 'cancellation removes the pending position completion');
            }
        }
    } finally {
        World.fetchNpc = saved.npc; World.fetchUser = saved.user; Timer.start = saved.start; Timer.clear = saved.clear;
        Formulas.calcHitChance = saved.chance; utils.isInPeaceZone = saved.peace;
        Date.now = saved.now; global.setTimeout = saved.timeout; global.clearTimeout = saved.clearTimeout;
        PvpFlag.mark = saved.mark;
    }
    await testPlayerSkillReactiveApproach();
    console.log('Player attack approach and repeated-click checks passed');
})().catch(error => { console.error(error); process.exitCode = 1; });

async function testPlayerSkillReactiveApproach() {
    const saved = {
        npc: World.fetchNpc,
        start: Timer.start,
        clear: Timer.clear,
        now: Date.now,
        setTimeout: global.setTimeout,
        clearTimeout: global.clearTimeout,
        castSweep: SpoilSweep.castSweep
    };
    let now = 10000;
    try {
        Date.now = () => now;
        global.setTimeout = (cb, ms) => ({ cb, ms, cleared: false, unref() {} });
        global.clearTimeout = (t) => { if (t) t.cleared = true; };
        Timer.start = (handler, callback, ms) => { handler.timer = { callback, due: now + ms }; };
        Timer.clear = (handler) => { delete handler.timer; };

        const target = {
            x: 400, y: 0, z: 0,
            state: new State(),
            effects: {},
            fetchId: () => 1000033,
            fetchLocX() { return this.x; },
            fetchLocY() { return this.y; },
            fetchLocZ() { return this.z; },
            fetchRadius: () => 10,
            fetchAttackable: () => true,
            isDead() { return this.state.fetchDead(); }
        };
        const meleeSkill = {
            fetchSelfId: () => 3,
            fetchTargetKind: () => 'enemy',
            fetchDistance: () => 40,
            fetchCalculatedHitTime: () => 1000
        };
        const sweepSkill = {
            fetchSelfId: () => 42,
            fetchTargetKind: () => 'corpse_mob',
            fetchDistance: () => 20,
            fetchCalculatedHitTime: () => 500
        };
        const skills = new Map([[3, meleeSkill], [42, sweepSkill]]);
        let remoteHits = 0;
        let sweeps = 0;
        const packets = [];
        const actor = {
            x: 0, y: 0, z: 0,
            effects: {},
            state: new State(),
            automation: new Automation(),
            attack: new Attack(),
            fetchId: () => 2000033,
            fetchLocX() { return this.x; },
            fetchLocY() { return this.y; },
            fetchLocZ() { return this.z; },
            setLocXYZ(c) { this.x = c.locX; this.y = c.locY; this.z = c.locZ; },
            fetchHead: () => 0,
            fetchRadius: () => 10,
            fetchCollectiveRunSpd: () => 120,
            fetchDestId: () => target.fetchId(),
            isDead: () => false,
            isBlocked: () => false,
            canUseSkill: () => true,
            skillset: { fetchSkill: (id) => skills.get(id) }
        };
        const session = {
            actor,
            accountId: 'headless_1',
            dataSendToMe(p) { packets.push(p); },
            dataSendToMeAndOthers(p) { packets.push(p); }
        };
        actor.session = session;
        actor.attack.remoteHit = () => { remoteHits += 1; };
        SpoilSweep.castSweep = () => { sweeps += 1; };
        World.fetchNpc = async () => target;

        // 1) Reactive ValidatePosition / UpdatePosition refresh on player skill approach.
        SkillExec(session, actor, { selfId: 3, id: target.fetchId() });
        await new Promise(setImmediate);
        assert.strictEqual(actor.state.fetchTowards(), 'remote', 'skill approach must keep towards=remote semantics');

        // Positive control: player updates position to x=100 (still 300u away > 40u range) -> skill must NOT fire early.
        actor.setLocXYZ({ locX: 100, locY: 0, locZ: 0 });
        actor.automation.refreshPlayerAttackApproach(session, actor);
        assert.strictEqual(remoteHits, 0, 'positive control: out-of-range position update must not fire skill early');

        // Player arrives at x=365 (35u <= 40u cast range) via ValidatePosition/UpdatePosition -> skill MUST fire immediately.
        actor.setLocXYZ({ locX: 365, locY: 0, locZ: 0 });
        actor.automation.refreshPlayerAttackApproach(session, actor);
        assert.strictEqual(
            remoteHits,
            1,
            'Player skill approach must track ValidatePosition / target closure reactively and fire on entering cast range instead of stalling on static timer'
        );

        // 2) Target closing distance fires skill via watchPlayerAttackRange without needing another ValidatePosition.
        actor.setLocXYZ({ locX: 0, locY: 0, locZ: 0 });
        target.x = 400;
        SkillExec(session, actor, { selfId: 3, id: target.fetchId() });
        await new Promise(setImmediate);
        const approach = actor.automation.playerSkillApproach;
        assert.strictEqual(actor.automation.playerAttackApproach, null, 'skill approach stays off weapon playerAttackApproach');
        assert.ok(approach && approach.rangeTimer, 'player skill approach must install range watcher');
        approach.rangeTimer.cb();
        assert.strictEqual(remoteHits, 1, 'positive control: watcher must not fire while target is still out of range');
        target.x = 30;
        approach.rangeTimer.cb();
        assert.strictEqual(remoteHits, 2, 'target closing into cast range must fire skill via range watcher');
        assert.strictEqual(actor.x, 0, 'early watcher firing must preserve player position');

        // 3) Corpse skill (Sweeper) approaching a dead mob must not be aborted by watchPlayerAttackRange.
        actor.setLocXYZ({ locX: 0, locY: 0, locZ: 0 });
        target.x = 200;
        target.state.setDead(true);
        SkillExec(session, actor, { selfId: 42, id: target.fetchId() });
        await new Promise(setImmediate);
        const sweepApproach = actor.automation.playerSkillApproach;
        assert.ok(sweepApproach && sweepApproach.rangeTimer, 'corpse skill approach must track range reactively');
        sweepApproach.rangeTimer.cb();
        assert.strictEqual(actor.automation.playerSkillApproach, sweepApproach, 'dead corpse target must not abort Sweeper approach');
        actor.setLocXYZ({ locX: 185, locY: 0, locZ: 0 });
        actor.automation.refreshPlayerAttackApproach(session, actor);
        assert.strictEqual(sweeps, 1, 'Sweeper must fire upon entering cast range of dead corpse');

        // 4) Rooted player casting out-of-range skill must preserve rooted rejection (no stationary waiter).
        target.state.setDead(false);
        actor.setLocXYZ({ locX: 0, locY: 0, locZ: 0 });
        target.x = 400;
        packets.length = 0;
        EffectStore.apply(actor, { key: 'root', id: 1201, type: 'debuff', durationMs: 60000 });
        SkillExec(session, actor, { selfId: 3, id: target.fetchId() });
        await new Promise(setImmediate);
        assert.strictEqual(actor.automation.playerAttackApproach, null, 'rooted out-of-range skill must not create a stationary attack waiter');
        assert.strictEqual(actor.automation.playerSkillApproach, null, 'rooted out-of-range skill must not create a skill approach');
        assert.strictEqual(packets.some((p) => p[0] === 0x25), true, 'rooted out-of-range skill must send ActionFailed');
        EffectStore.remove(actor, 'root');

        // 5) Debuff interactions during skill approach:
        //    - Silence + root interrupts cleanly without calling skill or emitting spurious ActionFailed.
        //    - Physical mute alone keeps skill approach running (gated on canCast, not canAttack).
        //    - Physical mute + root freezes interpolated in-range coords so immediate rooted recast succeeds.
        actor.setLocXYZ({ locX: 0, locY: 0, locZ: 0 });
        target.x = 400;
        const hitsBeforeSilenceRoot = remoteHits;
        SkillExec(session, actor, { selfId: 3, id: target.fetchId() });
        await new Promise(setImmediate);
        packets.length = 0;
        now += 3100;
        EffectStore.apply(actor, { key: 'silence', id: 1064, type: 'debuff', durationMs: 60000 });
        const silenceRoot = EffectStore.apply(actor, { key: 'root', id: 1201, type: 'debuff', durationMs: 60000 });
        EffectRestrictions.interruptOnApply(session, actor, silenceRoot);
        assert.strictEqual(actor.automation.playerSkillApproach, null, 'silence + root aborts skill approach');
        assert.strictEqual(remoteHits, hitsBeforeSilenceRoot, 'silence + root must not execute the skill');
        assert.strictEqual(packets.some((p) => p[0] === 0x25), false, 'silence + root must not emit spurious ActionFailed');
        EffectStore.remove(actor, 'silence');
        EffectStore.remove(actor, 'root');

        actor.setLocXYZ({ locX: 0, locY: 0, locZ: 0 });
        target.x = 400;
        const hitsBeforePhysMute = remoteHits;
        EffectStore.apply(actor, { key: 'physical_mute', id: 1336, type: 'debuff', durationMs: 60000 });
        SkillExec(session, actor, { selfId: 3, id: target.fetchId() });
        await new Promise(setImmediate);
        const physMuteApproach = actor.automation.playerSkillApproach;
        assert.ok(physMuteApproach, 'physical mute does not block skill approach');
        physMuteApproach.rangeTimer.cb();
        assert.strictEqual(actor.automation.playerSkillApproach, physMuteApproach, 'watcher keeps skill approach alive under physical mute');
        actor.setLocXYZ({ locX: 370, locY: 0, locZ: 0 });
        actor.automation.refreshPlayerAttackApproach(session, actor);
        assert.strictEqual(remoteHits, hitsBeforePhysMute + 1, 'physical mute does not prevent skill execution upon entering range');

        actor.setLocXYZ({ locX: 0, locY: 0, locZ: 0 });
        target.x = 400;
        SkillExec(session, actor, { selfId: 3, id: target.fetchId() });
        await new Promise(setImmediate);
        packets.length = 0;
        now += actor.automation.timer.action.timer.due - now;
        const physMuteRoot = EffectStore.apply(actor, { key: 'root', id: 1201, type: 'debuff', durationMs: 60000 });
        EffectRestrictions.interruptOnApply(session, actor, physMuteRoot);
        assert.strictEqual(actor.automation.playerSkillApproach, null, 'root aborts active skill movement cleanly');
        assert(actor.x >= 360, 'root freezes interpolated skill approach progress inside cast range');
        assert.strictEqual(packets.some((p) => p[0] === 0x25), false, 'root interrupt does not emit spurious ActionFailed');
        SkillExec(session, actor, { selfId: 3, id: target.fetchId() });
        await new Promise(setImmediate);
        assert.strictEqual(remoteHits, hitsBeforePhysMute + 2, 'rooted physically muted player can cast immediately from frozen in-range coords');
        EffectStore.remove(actor, 'physical_mute');
        EffectStore.remove(actor, 'root');

        // 6) Fallback arrival range re-check: stationary target casts on fallback (positive control),
        //    escaping target re-chases instead of casting out of range, lagging ValidatePosition
        //    re-chases instead of casting short, and out-of-view escape aborts cleanly.
        actor.setLocXYZ({ locX: 0, locY: 0, locZ: 0 });
        target.x = 400;
        const hitsBeforeFallback = remoteHits;
        SkillExec(session, actor, { selfId: 3, id: target.fetchId() });
        await new Promise(setImmediate);
        const stationaryTimer = actor.automation.timer.action.timer;
        now = stationaryTimer.due;
        stationaryTimer.callback();
        assert.strictEqual(remoteHits, hitsBeforeFallback + 1, 'positive control: stationary fallback casts on arrival');

        actor.setLocXYZ({ locX: 0, locY: 0, locZ: 0 });
        target.x = 400;
        SkillExec(session, actor, { selfId: 3, id: target.fetchId() });
        await new Promise(setImmediate);
        const escapeTimer = actor.automation.timer.action.timer;
        const escapeApproach = actor.automation.playerSkillApproach;
        target.x = 800;
        now = escapeTimer.due;
        escapeTimer.callback();
        assert.strictEqual(remoteHits, hitsBeforeFallback + 1, 'escaping target must not take a 40u skill from 430u away');
        assert.ok(actor.automation.playerSkillApproach && actor.automation.playerSkillApproach !== escapeApproach,
            'escaping target on fallback starts a fresh skill chase');
        assert.notStrictEqual(actor.automation.timer.action.timer, escapeTimer, 're-chase installs a new arrival timer');
        now = actor.automation.timer.action.timer.due;
        actor.automation.timer.action.timer.callback();
        assert.strictEqual(remoteHits, hitsBeforeFallback + 2, 're-chase completes and casts once reaching escaping target');

        // Lagging ValidatePosition rebases interpolation without extending dueAt: fallback must re-chase rather than fire short.
        actor.setLocXYZ({ locX: 0, locY: 0, locZ: 0 });
        target.x = 400;
        SkillExec(session, actor, { selfId: 3, id: target.fetchId() });
        await new Promise(setImmediate);
        const lagTimer = actor.automation.timer.action.timer;
        const lagApproach = actor.automation.playerSkillApproach;
        now += 2000;
        actor.setLocXYZ({ locX: 150, locY: 0, locZ: 0 });
        actor.automation.refreshPlayerAttackApproach(session, actor);
        assert.strictEqual(actor.automation.timer.action.timer, lagTimer, 'lagging position report does not extend dueAt');
        now = lagTimer.due;
        lagTimer.callback();
        assert.strictEqual(remoteHits, hitsBeforeFallback + 2, 'lagging fallback stops short of cast range and must not cast early');
        assert.ok(actor.automation.playerSkillApproach && actor.automation.playerSkillApproach !== lagApproach,
            'lagging fallback starts a continuation chase');
        now = actor.automation.timer.action.timer.due;
        actor.automation.timer.action.timer.callback();
        assert.strictEqual(remoteHits, hitsBeforeFallback + 3, 'continuation chase casts once player reaches cast range');

        // Target teleported out of view: fallback aborts cleanly without looping.
        actor.setLocXYZ({ locX: 0, locY: 0, locZ: 0 });
        target.x = 400;
        SkillExec(session, actor, { selfId: 3, id: target.fetchId() });
        await new Promise(setImmediate);
        const lostTimer = actor.automation.timer.action.timer;
        target.x = 50000;
        now = lostTimer.due;
        lostTimer.callback();
        assert.strictEqual(remoteHits, hitsBeforeFallback + 3, 'out-of-view target must not receive skill cast');
        assert.strictEqual(actor.automation.playerSkillApproach, null, 'out-of-view fallback aborts skill approach cleanly');
        assert.strictEqual(actor.automation.timer.action.timer, undefined, 'out-of-view fallback clears action timer');

        // Blocked movement (e.g., siege barrier rejecting moveCreature): fallback aborts cleanly without re-chasing.
        const SiegeRuntime = require('../src/GameServer/Siege/Runtime');
        const savedAdmitMovement = SiegeRuntime.admitMovement;
        try {
            actor.setLocXYZ({ locX: 0, locY: 0, locZ: 0 });
            target.x = 400;
            SkillExec(session, actor, { selfId: 3, id: target.fetchId() });
            await new Promise(setImmediate);
            const blockedTimer = actor.automation.timer.action.timer;
            SiegeRuntime.admitMovement = () => false;
            now = blockedTimer.due;
            blockedTimer.callback();
            assert.strictEqual(remoteHits, hitsBeforeFallback + 3, 'blocked movement must not cast out of range');
            assert.strictEqual(actor.automation.playerSkillApproach, null, 'blocked movement aborts skill approach cleanly');
            assert.strictEqual(actor.automation.timer.action.timer, undefined, 'blocked movement clears action timer');
        } finally {
            SiegeRuntime.admitMovement = savedAdmitMovement;
        }
    } finally {
        World.fetchNpc = saved.npc;
        Timer.start = saved.start;
        Timer.clear = saved.clear;
        Date.now = saved.now;
        global.setTimeout = saved.setTimeout;
        global.clearTimeout = saved.clearTimeout;
        SpoilSweep.castSweep = saved.castSweep;
    }
}
