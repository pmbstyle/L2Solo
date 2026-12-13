const assert = require('assert');

require('../src/Global');

const Attack = invoke('GameServer/Actor/Attack');
const Npc = invoke('GameServer/Npc/Npc');
const SkillModel = invoke('GameServer/Model/Skill');
const Formulas = invoke('GameServer/Formulas');
const ConsoleText = invoke('GameServer/ConsoleText');
const EffectStore = invoke('GameServer/Effects/EffectStore');
const SkillEffects = invoke('GameServer/Skills/C4SkillEffects');
const EffectRestrictions = invoke('GameServer/Effects/EffectRestrictions');
const World = invoke('GameServer/World/World');

function npcWithRange(atkRadius, selfId = 900000) {
    return new Npc(900000, {
        selfId,
        kind: 'Monster',
        name: 'Range Test Mob',
        title: '',
        level: 1,
        hostile: true,
        str: 1,
        dex: 30,
        con: 1,
        int: 1,
        wit: 1,
        men: 1,
        pAtk: 100,
        pAtkRnd: 0,
        pDef: 100,
        mAtk: 100,
        mDef: 100,
        accur: 4.75,
        atkSpd: 253,
        castSpd: 333,
        atkRadius,
        walk: 60,
        run: 120,
        maxHp: 100,
        maxMp: 100,
        revHp: 1,
        revMp: 1,
        corpseTime: 7,
        radius: 10,
        size: 20,
        weapon: 0,
        shield: 0,
        reuseTime: 0,
        exp: 0,
        sp: 0,
        locX: 0,
        locY: 0,
        locZ: 0,
        head: 0
    });
}

function actorAt(x, id = 2000001, cp = 0) {
    let pvpFlag = 0;
    let karma = 0;
    return {
        hp: 1000,
        cp,
        fetchId: () => id,
        fetchRadius: () => 8,
        fetchLocX: () => x,
        fetchLocY: () => 0,
        fetchLocZ: () => 0,
        fetchHp() { return this.hp; },
        fetchCp() { return this.cp; },
        setCp(value) { this.cp = value; },
        fetchPvpFlag: () => pvpFlag,
        setPvpFlag(value) { pvpFlag = value; },
        fetchKarma: () => karma,
        fetchMaxHp: () => 1000,
        setHp(value) { this.hp = value; },
        fetchCollectivePDef: () => 100,
        fetchCollectiveMDef: () => 100,
        fetchCollectiveEvasion: () => 34,
        fetchLevel: () => 1,
        fetchDex: () => 30,
        fetchHead: () => 0,
        statusUpdateVitals() {},
        automation: {
            replenishVitals() {}
        },
        state: {
            fetchDead: () => false,
            fetchSeated: () => false,
            fetchCombats: () => false,
            setHits() {},
            setCasts() {},
            setSits() {},
            setCombats() {}
        }
    };
}

// Drive native casts to impact without waiting; NPC hate, stats and system
// packets remain real so a silent or harmless debuff cannot pass this check.
{
    const savedRandom = Math.random;
    try {
        for (const [id, level, stat, multiplier, durationMs] of [[122, 1, 'pDef', 0.77, 15000], [115, 1, 'pAtk', 0.8, 10000], [115, 2, 'pAtk', 0.8, 10000], [115, 3, 'pAtk', 0.77, 15000]]) {
            for (const resisted of [false, true]) {
                const caster = Object.assign(actorAt(0), {
                    mp: 1000,
                    fetchName: () => 'Debuff Caster',
                    fetchMp() { return this.mp; },
                    setMp(value) { this.mp = value; },
                    fetchCollectiveMAtk: () => 100,
                    fetchCollectiveCastSpd: () => 333,
                    fetchCollectiveAtkSpd: () => 333,
                    backpack: {}
                });
                const castSession = { actor: caster, packets: [],
                    dataSendToMe(packet) { this.packets.push(packet); },
                    dataSendToMeAndOthers(packet) { this.packets.push(packet); } };
                const mob = npcWithRange(40);
                mob.setLevel(40);
                mob.model.hostile = false;
                const skill = new SkillModel({ selfId: id, level, name: id === 122 ? 'Hex' : 'Power Break',
                    spell: true, distance: 600, mp: 18, hp: 0, itemId: 0, itemCount: 0 });
                const cast = new Attack();
                caster.attack = cast;
                const callbacks = [];
                cast.queueTimer = callback => callbacks.push(callback);
                const messages = () => castSession.packets.filter(packet => packet[0] === 0x64);
                const before = stat === 'pDef' ? mob.fetchCollectivePDef() : mob.fetchCollectivePAtk();
                Math.random = () => resisted ? 0.999999 : 0;
                try {
                    cast.remoteHit(castSession, mob, skill);
                    const used = messages().filter(packet => packet.readInt32LE(1) === 46);
                    assert.strictEqual(used.length, 1, 'accepted player cast must announce its use once');
                    assert.strictEqual(used[0].readInt32LE(5), 1, 'use message has one skill-name parameter');
                    assert.strictEqual(used[0].readInt32LE(9), 4, 'use message carries a client skill name');
                    assert.strictEqual(used[0].readInt32LE(13), id);
                    assert.strictEqual(used[0].readInt32LE(17), level, 'C4 skill-name parameters include the skill level');
                    assert.strictEqual(mob.state.fetchCombats(), false, 'cast acceptance alone must not provoke the mob');
                    while (callbacks.length) callbacks.shift()();
                    const after = stat === 'pDef' ? mob.fetchCollectivePDef() : mob.fetchCollectivePAtk();
                    assert.strictEqual(after, resisted ? before : Math.round(before * multiplier));
                    const effect = EffectStore.list(mob).find(entry => entry.id === id);
                    assert.strictEqual(!!effect, !resisted, 'only landed debuffs change the monster');
                    if (effect) assert(effect.expiresAt - Date.now() > durationMs - 1000 && effect.expiresAt - Date.now() <= durationMs);
                    assert.strictEqual(mob.fetchHp(), 100, 'debuff hate must not invent HP damage');
                    assert.strictEqual(mob.state.fetchCombats(), true, 'landed and resisted debuffs provoke a passive mob');
                    assert.strictEqual(mob.fetchCombatTarget(), caster);
                    assert.strictEqual(mob.getHating(caster), 1, 'a non-damaging hostile cast adds one engagement point');
                    assert.deepStrictEqual(messages().map(packet => packet.readInt32LE(1)), resisted ? [46, 158] : [46]);
                } finally {
                    mob.destructor(castSession);
                    cast.destructor();
                    invoke('GameServer/Actor/CombatStance').clear(caster);
                }
            }
        }
        for (const id of [11, 15, 106, 263]) {
            const caster = actorAt(0);
            const mob = npcWithRange(40);
            const quietSession = { actor: caster, dataSendToMe() {}, dataSendToMeAndOthers() {} };
            const quietSkill = new SkillModel({ selfId: id, level: 1, power: 1, spell: true });
            try {
                SkillEffects.execute(quietSession, caster, mob, quietSkill, { rng: () => 1 });
                assert.strictEqual(mob.state.fetchCombats(), false, 'hate removal and missed dagger blows must not start a fight');
                assert.strictEqual(mob.fetchMostHated(), null);
            } finally {
                mob.destructor(quietSession);
            }
        }
    } finally {
        Math.random = savedRandom;
    }
}

// The corpse selects the centre; each living victim must retaliate at
// impact, before any poison tick and independently of its effect roll.
{
    const savedRandom = Math.random;
    const savedRadiusLookup = World.fetchNpcsInRadius;
    const savedUsers = World.user;
    const data = require('../data/Skills/Active/active.json').find(entry => entry.selfId === 103);
    try {
        for (const resisted of [false, true]) {
            const caster = Object.assign(actorAt(0), {
                mp: 1000,
                fetchLevel: () => 46,
                fetchName: () => 'Corpse Plague Caster',
                fetchMp() { return this.mp; },
                setMp(value) { this.mp = value; },
                fetchCollectiveMAtk: () => 100,
                fetchCollectiveCastSpd: () => 333,
                fetchCollectiveAtkSpd: () => 333,
                backpack: {}
            });
            const castSession = { actor: caster, packets: [],
                dataSendToMe(packet) { this.packets.push(packet); },
                dataSendToMeAndOthers(packet) { this.packets.push(packet); } };
            const mobs = [100, 150, 500, 501, 200].map((x, index) => {
                const mob = npcWithRange(40);
                mob.setId(900100 + index);
                mob.setLocX(x);
                mob.setLevel(46);
                mob.model.hostile = false;
                return mob;
            });
            const [corpse, nearby, boundary, outside, neutral] = mobs;
            corpse.setHp(0);
            corpse.state.setDead(true);
            neutral.fetchAttackable = () => false;
            const skill = new SkillModel({ selfId: 103, ...data.template, ...data.time, ...data.levels[0] });
            const cast = new Attack();
            caster.attack = cast;
            const callbacks = [];
            cast.queueTimer = callback => callbacks.push(callback);
            World.user = { sessions: [castSession] };
            World.fetchNpcsInRadius = (x, y, radius) => mobs.filter(mob =>
                Math.hypot(mob.fetchLocX() - x, mob.fetchLocY() - y) <= radius);
            Math.random = () => resisted ? 0.999999 : 0.25;
            try {
                cast.remoteHit(castSession, corpse, skill);
                assert(mobs.every(mob => !mob.state.fetchCombats()), 'starting a cast must not provoke before impact');
                while (callbacks.length) callbacks.shift()();
                for (const victim of [nearby, boundary]) {
                    assert.strictEqual(victim.state.fetchCombats(), true, 'Corpse Plague must provoke each living victim on impact, including a resisted poison');
                    assert.strictEqual(victim.fetchCombatTarget(), caster);
                    assert.strictEqual(victim.getHating(caster), 1, 'cast engagement must add hate without an invented damage hit');
                    assert.strictEqual(victim.fetchHp(), 100, 'immediate engagement must not wait for or deal poison damage');
                    assert.strictEqual(EffectStore.hasDebuff(victim, 'poison'), !resisted);
                }
                for (const ignored of [corpse, outside, neutral]) {
                    assert.strictEqual(ignored.state.fetchCombats(), false, 'the corpse, non-attackable NPCs and mobs outside the area must stay passive');
                    assert.strictEqual(EffectStore.hasDebuff(ignored, 'poison'), false);
                }
                assert.strictEqual(corpse.fetchHp(), 0);
                assert.strictEqual(caster.mp, 1000 - skill.fetchConsumedMp());
                const messages = castSession.packets.filter(packet => packet[0] === 0x64).map(packet => packet.readInt32LE(1));
                assert.deepStrictEqual(messages, resisted ? [46, 158, 158] : [46]);
            } finally {
                mobs.forEach(mob => mob.destructor(castSession));
                cast.destructor();
                invoke('GameServer/Actor/CombatStance').clear(caster);
            }
        }
    } finally {
        Math.random = savedRandom;
        World.fetchNpcsInRadius = savedRadiusLookup;
        World.user = savedUsers;
    }
}

const rangedNpc = npcWithRange(500);
const target = actorAt(1000);

class BotSession {
    constructor(actor) {
        this.actor = actor;
        this.accountId = 'bot_range_test';
        this.packets = [];
        this.moveTimer = null;
    }

    dataSendToMeAndOthers(packet) {
        this.packets.push(packet);
    }

    dataSendToMe(packet) {
        this.packets.push(packet);
    }
}

const npcChaseSession = new BotSession(target);
rangedNpc.automation.scheduleAction(npcChaseSession, rangedNpc, target, 500, () => {});
assert.strictEqual(
    npcChaseSession.moveTimer,
    null,
    'an NPC chase through a bot session must not use the bot-only coordinate interpolation timer'
);
rangedNpc.automation.abortAll(rangedNpc);

assert.strictEqual(
    rangedNpc.fetchCombatAttackRange(target),
    500,
    'NPC combat should use its own attack radius instead of the target collision radius'
);

assert.deepStrictEqual(
    rangedNpc.fetchCombatStopCoords(target),
    { locX: 500, locY: 0, locZ: 0 },
    'ranged NPC should stop at attack radius distance, not on the target coordinates'
);

rangedNpc.setLocXYZ(rangedNpc.fetchCombatStopCoords(target));
assert.strictEqual(rangedNpc.isTargetInAttackRange(target), true, 'ranged NPC should be able to attack from its stop point');
assert.notStrictEqual(rangedNpc.fetchLocX(), target.fetchLocX(), 'ranged NPC must not snap onto the player');

const meleeNpc = npcWithRange(40);
const deadTarget = actorAt(100);
deadTarget.state.fetchDead = () => true;
const corpseTargetNpc = npcWithRange(40, 900001);
const combatAbortSession = { packets: [], dataSendToMeAndOthers(packet) { this.packets.push(packet); } };
corpseTargetNpc.enterCombatState(combatAbortSession, deadTarget);
assert.strictEqual(corpseTargetNpc.state.fetchCombats(), false, 'an NPC must not enter combat against an already dead target');

EffectStore.apply(meleeNpc, {
    key: 'npc_debuff_regression',
    id: 9999,
    type: 'debuff',
    durationMs: 10000,
    stats: { pAtkMul: 0.8, pDefMul: 0.77, pAtkSpdMul: 0.77, runSpdMul: 0.7 }
});
assert.strictEqual(meleeNpc.fetchCollectivePAtk(), 80, 'NPC P.Atk should apply active effect modifiers');
assert.strictEqual(meleeNpc.fetchCollectivePDef(), 77, 'NPC P.Def should apply active effect modifiers');
assert.strictEqual(meleeNpc.fetchCollectiveAtkSpd(), 195, 'NPC attack speed should apply active effect modifiers');
assert.strictEqual(meleeNpc.fetchCollectiveRunSpd(), 84, 'NPC run speed should apply active effect modifiers');
EffectStore.remove(meleeNpc, 'npc_debuff_regression');
EffectStore.apply(meleeNpc, { key: 'stun', id: 100, type: 'debuff', durationMs: 10000 });
const stunnedNpcSession = { packets: [], dataSendToMeAndOthers(packet) { this.packets.push(packet); } };
meleeNpc.meleeHit(stunnedNpcSession, meleeNpc, target);
assert.strictEqual(stunnedNpcSession.packets.some((packet) => packet[0] === 0x05), false, 'A stunned NPC must not start a melee attack');
EffectStore.remove(meleeNpc, 'stun');
assert.strictEqual(
    Math.round(meleeNpc.fetchCollectiveAccur()),
    39,
    'NPC accuracy should include its base accuracy, DEX, and level'
);
assert.strictEqual(
    Math.round(meleeNpc.fetchCollectiveEvasion()),
    34,
    'NPC evasion should include its DEX and level like other creatures'
);
assert.strictEqual(
    Formulas.calcHitChance(meleeNpc, target, () => 0.85),
    true,
    'a low-level NPC should not be pinned to the 20% minimum hit chance against a low-level player'
);
assert.deepStrictEqual(
    meleeNpc.fetchCombatStopCoords(target),
    { locX: 960, locY: 0, locZ: 0 },
    'melee NPC should still close to melee attack radius'
);

const casterNpc = npcWithRange(40, 109);
casterNpc.setCollectiveCastSpd(999999);
casterNpc.automation.replenishVitals = () => {};
let casterRolls = [0.99, 0];
const casterSkill = casterNpc.selectCombatSkill(target, () => casterRolls.shift());
assert(casterSkill, 'NPC with sourced combat skills should select a spell before falling back to melee');
assert.strictEqual(casterSkill.fetchSelfId(), 4100, 'Salamander should select its sourced NPC Prominence skill');
casterSkill.model.reuse = 1;
assert.strictEqual(casterNpc.fetchSkillCastRange(casterSkill, target), 600, 'NPC spell should preserve sourced cast range');

const castStop = casterNpc.fetchCombatStopCoords(target, casterNpc.fetchSkillCastRange(casterSkill, target));
assert.deepStrictEqual(
    castStop,
    { locX: 400, locY: 0, locZ: 0 },
    'spellcasting NPC should stop at cast range instead of melee range'
);

casterNpc.setLocXYZ(castStop);
const session = {
    packets: [],
    clientPackets: [],
    dataSendToMe(packet) {
        this.clientPackets.push(packet);
    },
    dataSendToMeAndOthers(packet) {
        this.packets.push(packet);
    }
};
const originalRandom = Math.random;
Math.random = () => 0;
casterNpc.castSkill(session, target, casterSkill);

const castPacket = session.packets.find((packet) => packet[0] === 0x48);
assert(castPacket, 'spellcasting NPC should broadcast MagicSkillUse instead of opening with melee');
assert.strictEqual(castPacket.readInt32LE(9), casterSkill.fetchSelfId(),
    'MagicSkillUse should carry the selected NPC skill id');
assert.strictEqual(castPacket.readInt32LE(25), castStop.locX, 'MagicSkillUse should start from the ranged stop point');
assert.strictEqual(session.packets.some((packet) => packet[0] === 0x05), false, 'spellcasting path should not emit an immediate melee attack');
casterNpc.state.setCasts(false);
AttackHelperCleanup(casterNpc);

const originalCalcHitChance = Formulas.calcHitChance;
Formulas.calcHitChance = () => false;
meleeNpc.setCollectiveAtkSpd(999999);
meleeNpc.meleeHit(session, meleeNpc, target);
Formulas.calcHitChance = originalCalcHitChance;

// A started monster swing reaches a target that stepped away, not one out of view.
const originalTimeout = global.setTimeout;
const swingTimers = [], victims = [];
global.setTimeout = (callback) => { swingTimers.push(callback); return { unref() {} }; };
const swinger = npcWithRange(40, 900003);
const swingAt = (x) => {
    let locX = 20;
    const victim = { ...actorAt(20), fetchLocX: () => locX };
    victims.push(victim);
    Formulas.calcHitChance = () => true;
    swingTimers.length = 0;
    swinger.meleeHit(session, swinger, victim);
    locX = x;
    swingTimers[0]();
    Formulas.calcHitChance = originalCalcHitChance;
};
swingAt(300);
global.setTimeout = originalTimeout;
assert(victims[0].fetchHp() < 1000, 'a monster swing lands on a target that stepped out of range');
global.setTimeout = (callback) => { swingTimers.push(callback); return { unref() {} }; };
swingAt(7000);
global.setTimeout = originalTimeout;
assert.strictEqual(victims[1].fetchHp(), 1000, 'a monster swing takes nothing from a target that left the view');

const npcPhysicalSkill = new SkillModel({
    selfId: 4032,
    name: 'NPC Strike',
    passive: false,
    spell: false,
    distance: 40,
    hitTime: 1000,
    reuse: 1000,
    buff: 0,
    level: 1,
    power: 18,
    mp: 0,
    hp: 0,
    itemId: 0,
    itemCount: 0
});
assert.doesNotThrow(
    () => new Attack().prepareSkillDamage(meleeNpc, target, npcPhysicalSkill, false),
    'physical NPC skills should not require a player backpack'
);

const crossNpcTarget = npcWithRange(40, 900002);
assert.doesNotThrow(
    () => meleeNpc.hit(session, crossNpcTarget, 999999),
    'an NPC target must not fall through the player damage pipeline on a lethal hit'
);
assert.strictEqual(
    crossNpcTarget.fetchHp(),
    100,
    'a cross-NPC target should be discarded instead of being processed as a player'
);

// Exercise the real NPC combat entry and damage paths, not a retargeting stub.
const confusedNpc = npcWithRange(40, 900003);
confusedNpc.setId(900003);
crossNpcTarget.setId(900002);
const bystanderNpc = npcWithRange(40, 900004);
bystanderNpc.setId(900004);
const savedWorldNpcs = World.npc;
const savedRemoveNpc = World.removeNpc;
let removedCorpse = null;
try {
    World.npc = { spawns: [confusedNpc, crossNpcTarget] };
    const confusion = EffectStore.apply(confusedNpc, {
        key: 'confusion', id: 1163, type: 'debuff', durationMs: 30000, confusionMobOnly: true
    });
    EffectRestrictions.startConfusion(session, confusedNpc, confusion);
    assert.strictEqual(confusedNpc.state.fetchCombats(), true, 'Curse Discord must start real NPC combat');
    assert.strictEqual(confusedNpc.fetchCombatTarget(), crossNpcTarget, 'ConfuseMob selects the nearby attackable NPC');
    assert.strictEqual(confusedNpc.isValidAggroTarget(bystanderNpc), false, 'Confusion must not allow arbitrary cross-NPC targets');
    confusedNpc.addDamageHate(session, target, 0, 1000);
    assert.strictEqual(confusedNpc.fetchCombatTarget(), crossNpcTarget, 'Player hate must not override the confusion target');
    confusedNpc.hit(session, crossNpcTarget, 20);
    assert.strictEqual(crossNpcTarget.fetchHp(), 80, 'Curse Discord must cause real damage to its selected NPC');
    confusion.expiresAt = Date.now() - 1;
    assert.strictEqual(confusedNpc.isValidAggroTarget(crossNpcTarget), false, 'Expired confusion must revoke cross-NPC combat');
    confusedNpc.hit(session, crossNpcTarget, 20);
    assert.strictEqual(crossNpcTarget.fetchHp(), 80, 'Expired confusion must not deal another NPC hit');
    EffectRestrictions.stopConfusion(confusedNpc);
    assert.strictEqual(confusedNpc.confusionTarget, undefined, 'Stopping confusion clears its selected target');

    const reapplied = EffectStore.apply(confusedNpc, {
        key: 'confusion', id: 1163, type: 'debuff', durationMs: 30000, confusionMobOnly: true
    });
    EffectRestrictions.startConfusion(session, confusedNpc, reapplied);
    World.removeNpc = (transport, corpse) => {
        assert.strictEqual(transport.actor, undefined, 'A confusion kill must not inherit the original caster');
        removedCorpse = corpse;
    };
    assert.doesNotThrow(() => confusedNpc.hit(session, crossNpcTarget, 999999), 'Lethal confusion damage must use NPC death handling');
    assert.strictEqual(crossNpcTarget.state.fetchDead(), true, 'The confused NPC can kill its selected monster');
    assert.strictEqual(removedCorpse, crossNpcTarget, 'Confusion kills preserve corpse/respawn handling');
    assert.strictEqual(confusedNpc.confusionTarget, undefined, 'A kill ends the selected combat target');
    assert.strictEqual(confusedNpc.state.fetchCombats(), false, 'A confusion kill stops the completed combat loop');
} finally {
    EffectRestrictions.stopConfusion(confusedNpc);
    EffectStore.remove(confusedNpc, 'confusion');
    AttackHelperCleanup(confusedNpc);
    AttackHelperCleanup(crossNpcTarget);
    World.npc = savedWorldNpcs;
    World.removeNpc = savedRemoveNpc;
}

const sameTarget = actorAt(100, 2000003, 30);
const sameTargetSession = new BotSession(sameTarget);
meleeNpc.hit(sameTargetSession, sameTarget, 20);
assert.strictEqual(sameTarget.fetchCp(), 30, 'NPC damage must not consume CP on the current target');
assert.strictEqual(sameTarget.fetchHp(), 980, 'NPC damage must reduce HP on the current target');

const retargetedVictim = actorAt(100, 2000004, 30);
const originalAggroTarget = actorAt(100, 2000005);
const retargetedSession = new BotSession(originalAggroTarget);
meleeNpc.hit(retargetedSession, retargetedVictim, 20);
assert.strictEqual(retargetedVictim.fetchCp(), 30, 'NPC damage must not consume CP after aggro retargeting');
assert.strictEqual(retargetedVictim.fetchHp(), 980, 'NPC damage must reduce HP after aggro retargeting');

function AttackHelperCleanup(npc) {
    npc.abortCombatState({
        dataSendToMeAndOthers() {}
    });
}

const hasSystemMessage = (caption) => session.clientPackets.some((packet) => (
    packet[0] === 0x64 && packet.readInt32LE(1) === caption
));

function verifyCombatMessages() {
    const receivedHit = hasSystemMessage(ConsoleText.caption.actorHit);
    const receivedMiss = hasSystemMessage(ConsoleText.caption.missedHit);
    if (receivedHit && receivedMiss) {
        Math.random = originalRandom;
        console.log('NPC combat range checks passed');
        return;
    }

    if (Date.now() < verifyCombatMessages.deadline) {
        setTimeout(verifyCombatMessages, 5);
        return;
    }

    Math.random = originalRandom;
    assert(receivedHit, 'NPC skill damage should forward its hit system message to the targeted player');
    assert(receivedMiss, 'NPC melee misses should send the evasion system message to the targeted player');
}

verifyCombatMessages.deadline = Date.now() + Math.max(
    250,
    Number(casterSkill.fetchCalculatedHitTime?.()) + 250
);
verifyCombatMessages();
