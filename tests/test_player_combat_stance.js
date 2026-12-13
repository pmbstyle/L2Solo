const assert = require('assert');
require('../src/Global');

const State = invoke('GameServer/Model/State');
const Generics = invoke('GameServer/Actor/Generics');
const World = invoke('GameServer/World/World');
const Attack = invoke('GameServer/Actor/Attack');
const saved = [];
const timers = new Map();
let now = 0;
function patch(object, key, value) {
    const old = object[key];
    saved.push(() => { object[key] = old; });
    object[key] = value;
}
function advance(ms) {
    const end = now + ms;
    const nextDue = () => [...timers].filter(([, timer]) => timer.at <= end)
        .sort((a, b) => a[1].at - b[1].at)[0];
    for (let next = nextDue(); next; next = nextDue()) {
        const [id, timer] = next;
        now = timer.at;
        timers.delete(id);
        timer.fn();
    }
    now = end;
}
function character(id) {
    const actor = {
        state: new State(), hp: 100,
        fetchId: () => id,
        fetchLocX: () => 0, fetchLocY: () => 0, fetchLocZ: () => 0,
        fetchRadius: () => 8, fetchCollectiveAtkSpd: () => 333,
        fetchHp() { return this.hp; },
        setHp(value) { this.hp = value; },
        statusUpdateVitals() {},
        automation: { replenishVitals() {}, abortAll() { actor.aborts++; } },
        aborts: 0,
        isDead: () => false
    };
    actor.session = {
        actor, packets: [],
        dataSendToMe(packet) { this.packets.push(packet); },
        dataSendToMeAndOthers(packet) { this.packets.push(packet); }
    };
    return actor;
}
function packets(actor, opcode) {
    return actor.session.packets.filter(packet => packet[0] === opcode
        && packet.readInt32LE(1) === actor.fetchId());
}

try {
    patch(global, 'setTimeout', (fn, ms) => {
        const id = { unref() {} };
        timers.set(id, { fn, at: now + ms });
        return id;
    });
    patch(global, 'clearTimeout', id => timers.delete(id));
    patch(Date, 'now', () => now);
    // Keep the real incoming-hit, combat-entry and NPC-kill handlers; isolate
    // world removal/rewards, which have no bearing on the victim's stance.
    patch(World, 'removeNpc', () => {});
    const player = character(2000001);
    const bot = character(2000002);
    bot.session.accountId = 'bot_stance_test';
    bot.isDead = () => true; // Skip reward distribution after kill cleanup.
    const monster = {
        fetchKind: () => 'Monster', fetchId: () => 900001,
        fetchLocX: () => 20, fetchLocY: () => 0, fetchLocZ: () => 0,
        fetchRadius: () => 8, state: new State()
    };

    Generics.receivedHit(player.session, player, 10, { source: monster });
    assert(player.state.fetchCombats(), 'receiving an NPC hit enters combat');
    assert.strictEqual(packets(player, 0x2b).length, 1);
    Generics.npcDied(bot.session, bot, monster);
    player.state.setTowards('pickup');
    advance(15000);
    assert.strictEqual(player.state.fetchCombats(), false,
        'a passive victim must leave combat after another character kills its attacker');
    assert.strictEqual(packets(player, 0x2c).length, 1, 'send AutoAttackStop to the victim');
    assert.strictEqual(player.aborts, 0, 'stance expiry must preserve movement and pickup');
    assert.strictEqual(player.state.fetchTowards(), 'pickup');

    // Another attacker can relay the hit through its own session. The victim
    // still receives both stance packets, and every hit renews the deadline.
    const attacked = character(2000003);
    const otherMonster = { ...monster, fetchId: () => 900002 };
    Generics.receivedHit(bot.session, attacked, 1, { source: monster });
    advance(14000);
    Generics.receivedHit(bot.session, attacked, 1, { source: otherMonster });
    advance(14999);
    assert(attacked.state.fetchCombats(), 'another incoming hit extends the stance');
    advance(1);
    assert(!attacked.state.fetchCombats());
    assert.strictEqual(packets(attacked, 0x2b).length, 1, 'do not duplicate combat entry');
    assert.strictEqual(packets(attacked, 0x2c).length, 1);
    assert(!bot.session.packets.some(packet => packet[0] === 0x2b
        && packet.readInt32LE(1) === attacked.fetchId()), 'entry uses the victim session');

    // Lisvus renews on a landed normal hit and offensive cast completion,
    // rather than accepting a swing/cast or merely staying busy.
    const fighter = character(2000004);
    fighter.backpack = { fetchTotalWeaponKind: () => 'Weapon.Sword' };
    const attack = new Attack();
    const swings = [];
    attack.prepareMeleeHit = () => ({ damage: 1, flags: 0 });
    attack.resolveMeleeTargets = () => [monster];
    attack.queueTimer = callback => swings.push(callback);
    patch(invoke('GameServer/Npc/Generics'), 'receivedHit', () => {});
    patch(invoke('GameServer/Formulas'), 'calcHitChance', () => true);
    Generics.enterCombatState(fighter.session, fighter);
    advance(14000);
    attack.meleeHit(fighter.session, monster);
    advance(500);
    swings[0](); // Land the accepted swing; skip the automatic repeat.
    fighter.state.setHits(false);
    advance(14999);
    assert(fighter.state.fetchCombats(), 'a landed outgoing swing refreshes the deadline');
    advance(1);
    assert(!fighter.state.fetchCombats());

    const missed = character(2000009);
    missed.backpack = fighter.backpack;
    patch(invoke('GameServer/Formulas'), 'calcHitChance', () => false);
    Generics.enterCombatState(missed.session, missed);
    advance(14000);
    const missedSwing = swings.length;
    attack.meleeHit(missed.session, monster);
    advance(500);
    swings[missedSwing]();
    advance(500);
    assert(!missed.state.fetchCombats(), 'a missed normal hit does not renew the stance');

    const caster = character(2000005);
    attack.chargeShotForSkill = () => {};
    attack.calculatedSkillHitTime = () => 20000;
    const spell = {
        fetchSpell: () => true, fetchTargetKind: () => 'enemy',
        fetchSelfId: () => 1177, fetchLevel: () => 1, fetchReuseTime: () => 0,
        setCalculatedHitTime(ms) { this.hitTime = ms; },
        fetchCalculatedHitTime() { return this.hitTime; }
    };
    Generics.enterCombatState(caster.session, caster);
    advance(14000);
    attack.beginRemoteCast(caster.session, caster, monster, spell);
    advance(1000);
    assert(!caster.state.fetchCombats(), 'cast acceptance does not extend the stance');
    assert(caster.state.fetchCasts(), 'stance expiry does not abort the long cast');
    attack.finishRemoteCast(caster.session, caster, spell, true);
    assert(caster.state.fetchCombats(), 'completed offensive casting starts the stance again');
    advance(14999);
    assert(caster.state.fetchCombats(), 'completed casting grants the full idle timeout');
    advance(1);
    assert(!caster.state.fetchCombats());

    const killer = character(2000008);
    Generics.enterCombatState(killer.session, killer);
    killer.isDead = () => true; // Isolate the native death cleanup from rewards.
    Generics.npcDied(killer.session, killer, monster);
    assert(killer.state.fetchCombats(), 'a kill must not immediately clear the killer stance');
    assert.strictEqual(packets(killer, 0x2c).length, 0);
    monster.state.setDead(true);
    attack.checkParticipants(killer, monster);
    assert(killer.state.fetchCombats(), 'a dead target stops repeat attacks without clearing stance');
    monster.state.setDead(false);
    advance(15000);
    assert(!killer.state.fetchCombats());

    const cancelled = character(2000006);
    Generics.enterCombatState(cancelled.session, cancelled);
    const staleExpiry = [...timers.values()][0].fn;
    Generics.abortCombatState(cancelled.session, cancelled);
    assert.strictEqual(timers.size, 0, 'explicit combat stop clears its timer');
    Generics.enterCombatState(cancelled.session, cancelled);
    staleExpiry();
    assert(cancelled.state.fetchCombats(), 'a cancelled callback cannot end a new encounter');
    advance(15000);
    assert.strictEqual(packets(cancelled, 0x2c).length, 2, 'each encounter stops only once');

    const disconnected = character(2000007);
    disconnected.attack = { destructor() {} };
    disconnected.automation.destructor = () => {};
    patch(Generics, 'unselect', () => {});
    Generics.enterCombatState(disconnected.session, disconnected);
    const lateExpiry = [...timers.values()][0].fn;
    invoke('GameServer/Actor/Actor').prototype.destructor.call(disconnected);
    assert.strictEqual(timers.size, 0, 'death/logout disposal clears the stance timer');
    lateExpiry();
    assert.strictEqual(packets(disconnected, 0x2c).length, 0, 'no packet after disposal');

    monster.state.setCombats(true);
    invoke('GameServer/Actor/CombatStance').refresh(bot.session, monster);
    assert.strictEqual(timers.size, 0, 'NPC combat remains owned by its separate combat loop');

    // Idle player missed melee swing broadcasts Attack (0x05) to the C4 client and
    // must eventually emit AutoAttackStop (0x2c) without entering server combat state.
    const Formulas = invoke('GameServer/Formulas');
    const PvpFlag = invoke('GameServer/Actor/PvpFlag');
    patch(PvpFlag, 'attack', () => {});
    const runIdleSwing = (hitLanded, { enterCombatAfterMs = null, disposeAfterMs = null } = {}) => {
        const sent = [];
        patch(Formulas, 'calcHitChance', () => hitLanded);
        const swingAttack = new Attack();
        const swinger = {
            effects: {},
            state: new State(),
            attack: swingAttack,
            fetchId: () => 2000051,
            fetchLocX: () => 0,
            fetchLocY: () => 0,
            fetchLocZ: () => 0,
            fetchRadius: () => 9,
            fetchCollectiveAtkSpd: () => 333,
            fetchLevel: () => 20,
            fetchMp: () => 100,
            isDead: () => false,
            automation: { abortAll() {}, replenishVitals() {}, destructor() {} },
            backpack: { fetchEquippedWeapon: () => null, fetchTotalWeaponKind: () => 'Weapon.Sword' }
        };
        const swingerSession = {
            actor: swinger,
            accountId: 'headless_1',
            dataSendToMe: (p) => sent.push(p),
            dataSendToMeAndOthers: (p) => sent.push(p)
        };
        swinger.session = swingerSession;
        const peacefulNpc = {
            effects: {},
            state: new State(),
            hp: 5000,
            fetchId: () => 1000051,
            fetchKind: () => 'Merchant',
            fetchLocX: () => 30,
            fetchLocY: () => 0,
            fetchLocZ: () => 0,
            fetchRadius: () => 10,
            fetchHp() { return this.hp; },
            setHp(v) { this.hp = v; },
            fetchAttackable: () => false,
            isDead: () => false
        };
        swingAttack.resolveMeleeTargets = () => [peacefulNpc];
        swingAttack.prepareMeleeHit = () => ({ damage: hitLanded ? 10 : 0, flags: hitLanded ? 0 : 0x80 });
        swingAttack.applyDamageAbsorb = () => {};
        swingAttack.recordPlayerAggression = () => {};
        const origHit = swingAttack.hit.bind(swingAttack);
        swingAttack.hit = (s, a, t, dmg, ctx) => {
            if (dmg > 0) {
                Generics.enterCombatState(s, a);
            } else {
                origHit(s, a, t, dmg, ctx);
            }
        };

        swingAttack.meleeHit(swingerSession, peacefulNpc);
        advance(2000);
        swingAttack.clearTimers();
        const combatsAfterSwing = swinger.state.fetchCombats();
        if (enterCombatAfterMs !== null) {
            advance(enterCombatAfterMs);
            Generics.enterCombatState(swingerSession, swinger);
            advance(16000);
        } else if (disposeAfterMs !== null) {
            advance(disposeAfterMs);
            invoke('GameServer/Actor/Actor').prototype.destructor.call(swinger);
            advance(16000);
        } else {
            advance(16000);
        }
        return {
            combatsAfterSwing,
            attackPackets: sent.filter((p) => p[0] === 0x05),
            stopStancePackets: sent.filter((p) => p[0] === 0x2c && p.readInt32LE(1) === swinger.fetchId())
        };
    };

    // Positive control: landed swing emits 0x05 Attack and exits stance via 0x2c AutoAttackStop.
    const landedIdle = runIdleSwing(true);
    assert.ok(landedIdle.attackPackets.length >= 1, 'positive control: landed swing sends 0x05 Attack');
    assert.strictEqual(landedIdle.combatsAfterSwing, true, 'positive control: landed swing enters combat state');
    assert.strictEqual(landedIdle.stopStancePackets.length, 1, 'positive control: landed swing exits stance via one 0x2c AutoAttackStop');

    // Missed swing from idle also broadcasts 0x05 Attack and MUST emit 0x2c AutoAttackStop without entering server combat state.
    const missedIdle = runIdleSwing(false);
    assert.ok(missedIdle.attackPackets.length >= 1, 'baseline: missed swing sends 0x05 Attack');
    assert.strictEqual(missedIdle.combatsAfterSwing, false, 'missed swing must not falsely set server combats=true');
    assert.strictEqual(
        missedIdle.stopStancePackets.length,
        1,
        'Missed swing sent 0x05 Attack to client and must eventually emit AutoAttackStop (0x2c) instead of leaving player permanently stuck in combat stance'
    );

    // Entering real combat after a missed swing supersedes the idle-stop timer so AutoAttackStop fires only once.
    const missedThenCombat = runIdleSwing(false, { enterCombatAfterMs: 3000 });
    assert.strictEqual(missedThenCombat.stopStancePackets.length, 1, 'entering combat supersedes idle-stop timer without duplicating 0x2c');

    // Disposing the actor cancels a pending missed-swing idle-stop timer.
    const missedThenDispose = runIdleSwing(false, { disposeAfterMs: 1000 });
    assert.strictEqual(missedThenDispose.stopStancePackets.length, 0, 'actor disposal cancels pending missed-swing AutoAttackStop');

    console.log('Player combat stance: third-party kill, renewed hits/swings/casts, owner packets, movement and disposal passed');
} finally {
    saved.reverse().forEach(restore => restore());
}
