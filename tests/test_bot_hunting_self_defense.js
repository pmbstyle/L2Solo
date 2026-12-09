const assert = require('assert');

require('../src/Global');
// The near body holds a decision without wishes (DecisionEvents.held): these
// fixtures have no economy datapack.
invoke('GameServer/Bot/AI/DecisionEvents').held = session => session.heldEconomy ||= {
    // A real context always carries its stock reader; these bots use no shots.
    stock: () => ({ itemId: 0, usePerHour: 0 }),
    network: { activity: null }, statsPacket: { decisionSeq: session.coldLifeState?.stats?.decisionSeq || 0,
        activityLeaf: 0, money: [1, 1, 0, 0] }
};

const World = invoke('GameServer/World/World');
const HuntingState = invoke('GameServer/Bot/AI/States/HuntingState');

function state() {
    let animated = false;
    return {
        fetchTowards: () => false,
        fetchHits: () => false,
        fetchCasts: () => false,
        fetchDead: () => false,
        fetchSeated: () => false,
        setSeated() {},
        fetchAnimated: () => animated,
        setAnimated(value) { animated = value; }
    };
}

function actor(id) {
    return {
        state: state(),
        fetchId: () => id,
        fetchName: () => `actor_${id}`,
        fetchLocX: () => 0,
        fetchLocY: () => 0,
        fetchLocZ: () => 0,
        fetchHp: () => 100,
        fetchMaxHp: () => 100,
        fetchMp: () => 100,
        fetchMaxMp: () => 100,
        fetchLevel: () => 5,
        fetchClassId: () => 0,
        fetchKarma: () => 0,
        fetchIsOnline: () => true,
        activeBuffs: {
            windWalk: Date.now() + 600000,
            shield: Date.now() + 600000,
            haste: Date.now() + 600000
        },
        backpack: {
            fetchEquippedWeapon: () => null,
            fetchItemFromSelfId: () => ({ fetchAmount: () => 100 })
        },
        select(data) {
            this.selected = data.id;
        },
        unselect() {
            this.selected = undefined;
        },
        moves: [],
        moveTo(coords) {
            this.moves.push(coords);
        }
    };
}

function tickHunting(session, bot, db, BotAI) {
    const originalRandom = Math.random;
    Math.random = () => 0.5;
    try {
        HuntingState.tick(session, bot, db, BotAI);
    } finally {
        Math.random = originalRandom;
    }
}

const threatNpc = {
    fetchId: () => 1101,
    fetchName: () => 'angry mob',
    fetchAttackable: () => true,
    isDead: () => false,
    fetchLocX: () => 120,
    fetchLocY: () => 0,
    fetchLocZ: () => 0
};

const bot = actor(2000010);
const session = {
    accountId: 'bot_self_defense',
    actor: bot,
    plan: 'hunting',
    incomingThreatId: threatNpc.fetchId(),
    incomingThreatAt: Date.now()
};
let attackedId = null;

World.user = { sessions: [session] };
World.npc = { spawns: [threatNpc] };
World.fetchNpcsInRadius = () => [];

tickHunting(session, bot, {}, {
    say() {},
    getStatus() { return {}; },
    executeCombat(_session, _bot, npc) {
        attackedId = npc.fetchId();
    }
});

assert.strictEqual(session.currentTargetId, threatNpc.fetchId(), 'solo hunter should target the mob that just hit it');
assert.strictEqual(bot.selected, threatNpc.fetchId(), 'solo hunter should select the incoming threat');
assert.strictEqual(attackedId, threatNpc.fetchId(), 'solo hunter should counterattack the incoming threat immediately');

const lowManaFighter = actor(2000015);
lowManaFighter.fetchMp = () => 10;
const lowManaSession = {
    accountId: 'bot_low_mana_fighter',
    actor: lowManaFighter,
    plan: 'hunting',
    incomingThreatId: threatNpc.fetchId(),
    incomingThreatAt: Date.now(),
    dataSendToOthers() {}, dataSendToMeAndOthers() {}
};
let lowManaAttackId = null;
World.user = { sessions: [lowManaSession] };
World.npc = { spawns: [threatNpc] };
World.fetchNpcsInRadius = () => [];
tickHunting(lowManaSession, lowManaFighter, {}, {
    say() {},
    getStatus() { return {}; },
    executeCombat(_session, _bot, npc) { lowManaAttackId = npc.fetchId(); }
});
assert.strictEqual(lowManaSession.plan, 'hunting', 'a fighter at full HP and 10% MP does not flee from a mob that hits it');
assert.strictEqual(lowManaAttackId, threatNpc.fetchId(), 'a melee bot with low MP counterattacks like at full MP');

const raidThreat = {
    ...threatNpc,
    fetchId: () => 1102,
    fetchName: () => 'raid boss',
    fetchIsRaidBoss: () => true,
    fetchDestId: () => bot.fetchId()
};
const raidBot = actor(2000014);
raidBot.selected = raidThreat.fetchId();
const raidSession = {
    accountId: 'bot_raid_self_defense',
    actor: raidBot,
    plan: 'hunting',
    currentTargetId: raidThreat.fetchId(),
    incomingThreatId: raidThreat.fetchId(),
    incomingThreatAt: Date.now()
};
let raidCounterattacks = 0;
World.user = { sessions: [raidSession] };
World.npc = { spawns: [raidThreat] };
World.fetchNpcsInRadius = () => [];
tickHunting(raidSession, raidBot, {}, {
    say() {},
    executeCombat() { raidCounterattacks++; }
});
assert.strictEqual(raidSession.plan, 'fleeing', 'a bot attacked by a raid entity must flee regardless of healthy resources');
assert.strictEqual(raidSession.currentTargetId, undefined, 'raid retreat must clear the protected target');
assert.strictEqual(raidCounterattacks, 0, 'self-defense must never retaliate against a raid entity');
assert.strictEqual(raidBot.moves.length, 1, 'raid retreat must immediately open distance from the boss');

// No held economic decision: the low-HP fallback must respect speed too,
// both when attacked while hunting and when woken from recovery.
const cornered = actor(2000041);
cornered.fetchHp = () => 20;
cornered.fetchCollectiveRunSpd = () => 124;
const fastMob = { ...threatNpc, fetchId: () => 1141,
    fetchCollectiveRunSpd: () => 191, fetchDestId: () => cornered.fetchId() };
const corneredSession = { accountId: 'bot_cornered', actor: cornered, plan: 'hunting',
    incomingThreatId: fastMob.fetchId(), incomingThreatAt: Date.now(), dataSendToOthers() {}, dataSendToMeAndOthers() {} };
World.user = { sessions: [corneredSession] };
World.npc = { spawns: [fastMob] };
World.fetchNpcsInRadius = () => [fastMob];
let counterattacks = 0;
const selfDefense = { say() {}, executeCombat() { counterattacks++; } };
for (let tick = 0; tick < 3; tick++) {
    tickHunting(corneredSession, cornered, {}, selfDefense);
    assert.strictEqual(corneredSession.plan, 'hunting', 'low HP must not restart an impossible escape');
}
assert.strictEqual(counterattacks, 3);
assert.strictEqual(cornered.moves.length, 0);
corneredSession.plan = 'resting';
corneredSession.recoveryLocked = true;
invoke('GameServer/Bot/AI/States/RestingState').tick(corneredSession, cornered, {}, selfDefense);
assert.strictEqual(corneredSession.plan, 'hunting', 'a recovering bot also defends against a faster pursuer');
assert.strictEqual(counterattacks, 4);

// A blocked escape with favorable speeds must not alternate hunting/fleeing.
const blockedSession = { ...corneredSession, plan: 'fleeing', fleeStart: Date.now() - 9000,
    lastRetreatPlan: { threatId: fastMob.fetchId() } };
cornered.fetchCollectiveRunSpd = () => 250;
blockedSession.retreatProgress = { threatId: fastMob.fetchId(), fleeStart: blockedSession.fleeStart,
    at: Date.now() - 9000, distance: 120 };
cornered.automation = { abortAll() {} };
invoke('GameServer/Bot/AI/States/FleeingState').tick(blockedSession, cornered, {}, selfDefense);
assert.strictEqual(blockedSession.plan, 'hunting');
assert.strictEqual(blockedSession.lastDecision.reason, 'retreat_no_progress');
for (let tick = 0; tick < 3; tick++) {
    tickHunting(blockedSession, cornered, {}, selfDefense);
    assert.strictEqual(blockedSession.plan, 'hunting', 'failed progress stays remembered while the mob pursues');
}
assert.strictEqual(cornered.moves.length, 0, 'a failed escape cannot issue another retreat movement');

const woundedBot = actor(2000011);
woundedBot.fetchHp = () => 20;
const woundedSession = {
    accountId: 'bot_wounded_self_defense',
    actor: woundedBot,
    plan: 'hunting',
    incomingThreatId: threatNpc.fetchId(),
    incomingThreatAt: Date.now(),
    dataSendToOthers() {}, dataSendToMeAndOthers() {}
};
const retreatHazard = {
    fetchId: () => 1102,
    fetchHostile: () => true,
    fetchLocX: () => -850,
    fetchLocY: () => 0,
    fetchLocZ: () => 0,
    isDead: () => false,
    state: { fetchDead: () => false }
};
let woundedAttackId = null;
World.user = { sessions: [woundedSession] };
World.npc = { spawns: [threatNpc] };
World.fetchNpcsInRadius = () => [retreatHazard];

tickHunting(woundedSession, woundedBot, {}, {
    say() {},
    executeCombat(_session, _bot, npc) {
        woundedAttackId = npc.fetchId();
    }
});

assert.strictEqual(woundedSession.plan, 'fleeing', 'critically wounded solo hunter should retreat instead of re-entering combat');
assert.strictEqual(woundedAttackId, null, 'critically wounded solo hunter should not start a futile counterattack');
assert.notStrictEqual(woundedBot.moves[0].to.locY, 0, 'solo retreat should divert around a hostile mob on the direct escape line');
assert(
    Math.hypot(
        woundedBot.moves[0].to.locX - retreatHazard.fetchLocX(),
        woundedBot.moves[0].to.locY - retreatHazard.fetchLocY()
    ) > 500,
    'solo retreat destination should remain outside the hostile mob aggro radius'
);

let seated = true;
woundedBot.state.fetchSeated = () => seated;
woundedBot.state.setSeated = (value) => { seated = value; };
woundedSession.plan = 'resting';
woundedSession.incomingThreatId = threatNpc.fetchId();
woundedSession.incomingThreatAt = Date.now();
woundedAttackId = null;
const RestingState = invoke('GameServer/Bot/AI/States/RestingState');

RestingState.tick(woundedSession, woundedBot, {}, {
    say() {},
    executeCombat(_session, _bot, npc) {
        woundedAttackId = npc.fetchId();
    }
});

assert.strictEqual(woundedSession.plan, 'fleeing', 'resting solo hunter with critical HP should retreat when attacked');
assert.strictEqual(seated, false, 'resting solo hunter should stand before retreating');
assert.strictEqual(woundedAttackId, null, 'resting solo hunter with critical HP should not counterattack immediately');

woundedBot.fetchHp = () => 50;
woundedSession.plan = 'resting';
woundedSession.recoveryLocked = true;
woundedSession.incomingThreatId = threatNpc.fetchId();
woundedSession.incomingThreatAt = Date.now();
RestingState.tick(woundedSession, woundedBot, {}, { say() {}, executeCombat() {} });
assert.strictEqual(woundedSession.plan, 'fleeing',
    'a recovery-locked bot at half HP must keep escaping instead of re-entering combat');

const exhaustedBot = actor(2000013);
exhaustedBot.fetchClassId = () => 10;
exhaustedBot.fetchMp = () => 10;
exhaustedBot.selected = threatNpc.fetchId();
const exhaustedSession = {
    accountId: 'bot_exhausted',
    actor: exhaustedBot,
    plan: 'hunting',
    currentTargetId: threatNpc.fetchId(),
    lastTargetEvaluation: { targetId: threatNpc.fetchId(), score: 500 },
    lastCombatDecision: { action: 'cast_skill', skillId: 1097 },
    lastPvpDecision: { action: 'fight' },
    dataSendToOthers() {}, dataSendToMeAndOthers() {}
};
World.user = { sessions: [exhaustedSession] };
World.npc = { spawns: [] };
World.fetchNpcsInRadius = () => [];
tickHunting(exhaustedSession, exhaustedBot, {}, { say() {}, executeCombat() {} });
assert.strictEqual(exhaustedSession.plan, 'resting', 'low-MP hunter should enter recovery');
assert.strictEqual(exhaustedSession.currentTargetId, undefined, 'voluntary recovery should release the combat target');
assert.strictEqual(exhaustedBot.selected, undefined, 'voluntary recovery should clear the visible selection');
assert.strictEqual(exhaustedSession.lastTargetEvaluation, undefined, 'recovery should clear stale target scoring');
assert.strictEqual(exhaustedSession.lastCombatDecision, undefined, 'recovery should clear stale combat choices');
assert.strictEqual(exhaustedSession.lastPvpDecision, undefined, 'recovery should clear stale PvP choices');

// A wounded solo mystic (Self Heal: reuse 10 s, cast 5 s) below its rest line
// with MP, its heal on its reuse: it waits on its feet for the heal, which
// beats sitting, instead of sitting to a full bar; its heal in flight is not
// cut short by a seat; a ready heal is cast on itself.
function woundedMystic(id, { readyInMs, casting = false, hp = 30, mp = 100 }) {
    const bot = actor(id);
    let seated = false;
    const selfHeal = { fetchSelfId: () => 1216, fetchPassive: () => false, fetchSpell: () => true, fetchHitTime: () => 5000,
        fetchPower: () => 40, fetchConsumedMp: () => 10, fetchReuseTime: () => 10000, fetchTargetKind: () => 'self',
        fetchSemantic: () => ({ skillType: invoke('GameServer/Skills/C4SkillRules').HEAL, target: 'self' }) };
    Object.assign(bot, { fetchClassId: () => 10, fetchHp: () => hp, fetchMp: () => mp, fetchCastSpd: () => 333, fetchAtkSpd: () => 300,
        fetchSeatedHpPerMs: () => 0.0005, fetchSeatedMpPerMs: () => 0.001, skillset: { skills: [selfHeal] },
        skillReadyInMs: () => readyInMs, canUseSkill: () => readyInMs <= 0 });
    bot.state = { ...state(), fetchCasts: () => casting, fetchSeated: () => seated, setSeated(value) { seated = value; } };
    const session = { accountId: `bot_mystic_${id}`, actor: bot, plan: 'hunting', dataSendToOthers() {}, dataSendToMeAndOthers() {} };
    const execs = [];
    World.user = { sessions: [session] };
    tickHunting(session, bot, { skillExec: (_s, _b, data) => execs.push(data) }, { say() {}, executeCombat() {} });
    return { session, seated, execs };
}
const waiting = woundedMystic(2000030, { readyInMs: 4000 });
assert.strictEqual(waiting.session.plan, 'hunting', 'a mystic whose heal is back in 4 s does not go to rest');
assert.strictEqual(waiting.seated, false, 'it waits for its heal on its feet');
assert.deepStrictEqual(waiting.execs, [], 'nothing to cast while its heal is on its reuse');
const midCast = woundedMystic(2000031, { readyInMs: 6000, casting: true });
assert.strictEqual(midCast.seated, false, 'a mystic casting its heal is not seated mid-cast');
const ready = woundedMystic(2000032, { readyInMs: 0 });
assert.deepStrictEqual(ready.execs.map(data => [data.id, data.selfId]), [[2000032, 1216]], 'a ready heal is cast on itself');
assert.strictEqual(ready.seated, false);
// Its MP under the rest line after the heal (15 of 100, the heal 10), the
// mystic sits for MP, and that rest brings its HP back too: it neither waits
// for its heal nor casts it.
for (const [id, readyInMs] of [[2000033, 4000], [2000034, 0]]) {
    const lowMana = woundedMystic(id, { readyInMs, hp: 50, mp: 15 });
    assert.strictEqual(lowMana.session.plan, 'resting', `at 15% MP, its heal ${readyInMs ? 'on its reuse' : 'ready'}, the mystic sits`);
    assert.deepStrictEqual(lowMana.execs, [], 'it casts no heal before that rest');
}

const lowManaDps = actor(2000015);
lowManaDps.fetchMp = () => 10;
const lowManaDpsSession = {
    accountId: 'bot_low_mana_dps',
    actor: lowManaDps,
    plan: 'hunting',
    dataSendToOthers() {}, dataSendToMeAndOthers() {}
};
const lowManaDpsChat = [];
World.user = { sessions: [lowManaDpsSession] };
World.npc = { spawns: [] };
World.fetchNpcsInRadius = () => [];
tickHunting(lowManaDpsSession, lowManaDps, {}, {
    say(_session, text) {
        lowManaDpsChat.push(text);
    },
    getStatus() { return {}; },
    executeCombat() {}
});
assert.strictEqual(lowManaDpsSession.plan, 'hunting',
    'a melee/dps hunter must not enter a recovery loop only because MP is low');
assert(!lowManaDpsChat.includes('Phew! My HP/MP is low. Sitting down to recover.'),
    'low-MP melee/dps hunters must not emit the recovery spam line');

let openingAttackSeated = false;
const openingAttackBot = actor(2000022);
openingAttackBot.fetchHp = () => 30;
openingAttackBot.state.fetchHits = () => true;
openingAttackBot.state.fetchSeated = () => openingAttackSeated;
openingAttackBot.state.setSeated = (value) => { openingAttackSeated = value; };
const openingAttackSession = {
    accountId: 'bot_opening_attack_in_flight',
    actor: openingAttackBot,
    plan: 'hunting',
    currentTargetId: threatNpc.fetchId(),
    spotRelocation: { method: 'soe_gatekeeper', startedAt: Date.now() },
    dataSendToOthers() {}, dataSendToMeAndOthers() {}
};
World.user = { sessions: [openingAttackSession] };
World.npc = { spawns: [threatNpc] };
World.fetchNpcsInRadius = () => [];
tickHunting(openingAttackSession, openingAttackBot, {}, { say() {}, executeCombat() {} });
assert.strictEqual(openingAttackSession.plan, 'hunting',
    'a hunter must not enter resting while its opening attack is still in flight');
assert.strictEqual(openingAttackSeated, false, 'an in-flight combat action must keep the hunter standing');

let betweenSwingsSeated = false;
const betweenSwingsBot = actor(2000023);
betweenSwingsBot.fetchHp = () => 30;
betweenSwingsBot.state.fetchSeated = () => betweenSwingsSeated;
betweenSwingsBot.state.setSeated = (value) => { betweenSwingsSeated = value; };
betweenSwingsBot.selected = threatNpc.fetchId();
const betweenSwingsSession = {
    accountId: 'bot_low_hp_between_swings',
    actor: betweenSwingsBot,
    plan: 'hunting',
    currentTargetId: threatNpc.fetchId(),
    dataSendToOthers() {}, dataSendToMeAndOthers() {}
};
World.user = { sessions: [betweenSwingsSession] };
World.npc = { spawns: [threatNpc] };
World.fetchNpcsInRadius = () => [];
tickHunting(betweenSwingsSession, betweenSwingsBot, {}, { say() {}, executeCombat() {} });
assert.strictEqual(betweenSwingsSession.plan, 'fleeing',
    'a critically wounded hunter must retreat from its live target between attack animations');
assert.strictEqual(betweenSwingsSeated, false,
    'a critically wounded hunter must not sit while its selected target is still alive');
assert.strictEqual(betweenSwingsSession.currentTargetId, undefined,
    'retreating between attacks should release the old combat target');

let oldAggroSeated = false;
const oldAggroBot = actor(2000016);
oldAggroBot.fetchHp = () => 30;
oldAggroBot.state.fetchSeated = () => oldAggroSeated;
oldAggroBot.state.setSeated = (value) => { oldAggroSeated = value; };
const oldAggroNpc = {
    ...threatNpc,
    fetchId: () => 1103,
    fetchDestId: () => oldAggroBot.fetchId(),
    fetchLevel: () => 5
};
const oldAggroSession = {
    accountId: 'bot_old_aggro',
    actor: oldAggroBot,
    plan: 'hunting',
    currentTargetId: oldAggroNpc.fetchId(),
    dataSendToOthers() {}, dataSendToMeAndOthers() {}
};
World.user = { sessions: [oldAggroSession] };
World.npc = { spawns: [oldAggroNpc] };
World.fetchNpcsInRadius = () => [oldAggroNpc];
tickHunting(oldAggroSession, oldAggroBot, {}, { say() {}, executeCombat() {} });
assert.strictEqual(oldAggroSession.plan, 'fleeing',
    'a critically wounded hunter must react to persistent NPC targeting even after the recent-hit window expires');
assert.strictEqual(oldAggroSeated, false, 'a hunter must never sit while an NPC still targets it');

let prematureAttacks = 0;
let reserveSeated = false;
const reserveBot = actor(2000017);
let reserveHp = 60;
reserveBot.fetchHp = () => reserveHp;
reserveBot.fetchPDef = () => 40;
reserveBot.fetchPAtk = () => 100;
reserveBot.state.fetchSeated = () => reserveSeated;
reserveBot.state.setSeated = (value) => { reserveSeated = value; };
const fullHealthNpc = {
    ...threatNpc,
    fetchId: () => 1104,
    fetchLevel: () => 5,
    fetchHp: () => 140,
    fetchMaxHp: () => 140,
    // A mob the bot takes whole (its route gate admits it at full HP) but not at 60 HP:
    // that fight would end below its potion line (BotEncounterReadiness).
    fetchPAtk: () => 10,
    fetchPDef: () => 100
};
const reserveSession = {
    accountId: 'bot_encounter_reserve',
    actor: reserveBot,
    plan: 'hunting',
    dataSendToOthers() {}, dataSendToMeAndOthers() {}
};
World.user = { sessions: [reserveSession] };
World.npc = { spawns: [fullHealthNpc] };
World.fetchNpcsInRadius = () => [fullHealthNpc];
tickHunting(reserveSession, reserveBot, {}, {
    say() {},
    getStatus() { return {}; },
    executeCombat() { prematureAttacks++; }
});
assert.strictEqual(reserveSession.plan, 'resting',
    'a solo hunter without enough HP reserve for a fresh equal-level mob must recover before pulling');
assert.strictEqual(reserveSeated, true, 'pre-encounter recovery should seat the safe idle hunter');
assert.strictEqual(prematureAttacks, 0, 'pre-encounter readiness must block the opening attack');
assert.strictEqual(reserveSession.lastDecision.reason, 'no_reserve', 'the blocked pull should expose its reason');
// Once seated it rests to its rested line (RestPolicy.restOver, the cold rest's rule), as a
// player rests once and then chains kills: not up at the HP the refused fight would take.
{
    const Resting = invoke('GameServer/Bot/AI/States/RestingState');
    const hunt = session => tickHunting(session, reserveBot, {}, { say() {}, getStatus() { return {}; },
        executeCombat() { prematureAttacks++; } });
    for (const hp of [77, 94]) {
        reserveHp = hp;
        Resting.tick(reserveSession, reserveBot, {}, { say() {} });
        assert.strictEqual(reserveSession.plan, 'resting', `at ${hp} HP, past what the fight takes, the bot rests on`);
        assert.strictEqual(reserveSeated, true);
    }
    reserveHp = 95;
    Resting.tick(reserveSession, reserveBot, {}, { say() {} });
    assert.strictEqual(reserveSession.plan, 'hunting', 'at the rested line the rest is over');
    assert.strictEqual(reserveSeated, false);
    hunt(reserveSession);
    assert.strictEqual(prematureAttacks, 1, 'the rested bot takes the fight');
    // A fight its line does not carry (96.25 % HP): refused at the line, the bot rests to a full
    // bar, which the pull verdict that picked the fight admits: no stand, refuse and sit each tick.
    const harderNpc = { ...fullHealthNpc, fetchId: () => 1105, fetchPAtk: () => 15 };
    const harderSession = { accountId: 'bot_encounter_reserve_harder', actor: reserveBot, plan: 'hunting', dataSendToOthers() {}, dataSendToMeAndOthers() {} };
    World.npc = { spawns: [harderNpc] };
    World.fetchNpcsInRadius = () => [harderNpc];
    hunt(harderSession);
    assert.strictEqual(harderSession.plan, 'resting', 'refused at its rested line, the bot sits');
    let stands = 0;
    for (const hp of [95, 96, 97, 99]) {
        reserveHp = hp;
        Resting.tick(harderSession, reserveBot, {}, { say() {} });
        if (harderSession.plan !== 'resting') stands++;
    }
    assert.strictEqual(stands, 0, 'short of a full bar it stays seated');
    reserveHp = 100;
    Resting.tick(harderSession, reserveBot, {}, { say() {} });
    assert.strictEqual(harderSession.plan, 'hunting', 'on a full bar the rest is over');
    hunt(harderSession);
    assert.strictEqual(prematureAttacks, 2, 'and the bot takes the fight, without sitting again');
    assert.strictEqual(harderSession.plan, 'hunting');
    World.npc = { spawns: [fullHealthNpc] };
    World.fetchNpcsInRadius = () => [fullHealthNpc];
    reserveHp = 60;
}

let lowManaPulls = 0;
const lowManaMage = actor(2000019);
lowManaMage.fetchClassId = () => 10;
lowManaMage.fetchMp = () => 0;
lowManaMage.fetchPDef = () => 40;
lowManaMage.fetchPAtk = () => 100;
const lowManaPullSession = {
    accountId: 'bot_encounter_mana_reserve',
    actor: lowManaMage,
    plan: 'hunting',
    dataSendToOthers() {}, dataSendToMeAndOthers() {}
};
World.user = { sessions: [lowManaPullSession] };
World.npc = { spawns: [fullHealthNpc] };
World.fetchNpcsInRadius = () => [fullHealthNpc];
tickHunting(lowManaPullSession, lowManaMage, {}, {
    say() {},
    getStatus() { return {}; },
    executeCombat() { lowManaPulls++; }
});
assert.strictEqual(lowManaPullSession.plan, 'resting',
    'a mana-dependent solo hunter should recover before pulling without enough MP for the encounter');
assert.strictEqual(lowManaPulls, 0);

let companionPulls = 0;
const companionBot = actor(2000020);
companionBot.fetchHp = () => 60;
const companionSession = {
    accountId: 'bot_player_party_exclusion',
    actor: companionBot,
    plan: 'hunting',
    partyCompanion: true,
    followPlayerSession: { actor: actor(2000021) },
    dataSendToOthers() {}, dataSendToMeAndOthers() {}
};
World.user = { sessions: [companionSession] };
World.npc = { spawns: [fullHealthNpc] };
World.fetchNpcsInRadius = () => [fullHealthNpc];
tickHunting(companionSession, companionBot, {}, {
    say() {},
    getStatus() { return {}; },
    executeCombat() { companionPulls++; }
});
assert.strictEqual(companionPulls, 1,
    'the conservative solo encounter reserve must not change player-party hunting tactics');

let archerHits = true;
let archerTargetX = 120;
let archerAttacks = 0;
const kitingArcher = actor(2000018);
kitingArcher.fetchClassId = () => 9;
kitingArcher.backpack = { fetchTotalWeaponKind: () => 'Weapon.Bow' };
kitingArcher.state.fetchHits = () => archerHits;
const closeArcherThreat = {
    ...threatNpc,
    fetchId: () => 1105,
    fetchDestId: () => kitingArcher.fetchId(),
    fetchLevel: () => 5,
    fetchLocX: () => archerTargetX
};
const archerSession = {
    accountId: 'bot_archer_kite',
    actor: kitingArcher,
    plan: 'hunting',
    currentTargetId: closeArcherThreat.fetchId(),
    dataSendToOthers() {}, dataSendToMeAndOthers() {}
};
World.user = { sessions: [archerSession] };
World.npc = { spawns: [closeArcherThreat] };
World.fetchNpcsInRadius = () => [closeArcherThreat];
tickHunting(archerSession, kitingArcher, {}, {
    say() {},
    executeCombat() { archerAttacks++; }
});
assert.strictEqual(kitingArcher.moves.length, 1, 'an archer should queue movement away when its target reaches melee range');
assert.strictEqual(archerSession.lastCombatDecision.action, 'kite', 'the archer reposition should be visible as a combat decision');
assert.strictEqual(archerAttacks, 0, 'the archer should finish repositioning before firing again');

archerHits = false;
archerTargetX = 650;
tickHunting(archerSession, kitingArcher, {}, {
    say() {},
    executeCombat() { archerAttacks++; }
});
assert.strictEqual(archerAttacks, 1, 'the archer should resume attacking once distance has been restored');

async function targetLifecycleChecks() {
    const originalRandom = Math.random;
    Math.random = () => 0.5;

    try {
        const hunter = actor(2000031);
        const clanmate = actor(2000032);
        const stranger = actor(2000033);
        hunter.fetchClanId = clanmate.fetchClanId = () => 10;
        clanmate.fetchKarma = stranger.fetchKarma = () => 240;
        clanmate.fetchLocX = () => 50;
        stranger.fetchLocX = () => 100;
        const hunting = { actor: hunter, accountId: 'bot_pk_sighting', plan: 'hunting',
            incomingThreatId: threatNpc.fetchId(), incomingThreatAt: Date.now() };
        const clanmateSession = { actor: clanmate, accountId: 'bot_pk_clanmate' };
        const strangerSession = { actor: stranger, accountId: 'bot_pk_stranger' };
        const npcAttacks = [];
        const playerAttacks = [];
        const ai = {
            say() {},
            getStatus() { return {}; },
            executeCombat(_session, _bot, target) { npcAttacks.push(target.fetchId()); },
            executePvPCombat(_session, _bot, target) { playerAttacks.push(target.fetchId()); }
        };
        World.user = { sessions: [], revision: 0 };
        for (const member of [hunting, clanmateSession, strangerSession]) {
            member.fetchAccountId = () => member.accountId;
            member.actor.session = member;
        }
        World.insertUser(hunting);
        World.insertUser(clanmateSession);
        World.npc = { spawns: [threatNpc] };
        World.fetchNpcsInRadius = () => [];

        const Tendency = invoke('GameServer/Bot/AI/TendencyRoll');
        const originalRoll = Tendency.roll;
        try {
            Tendency.roll = () => 0;
            HuntingState.tick(hunting, hunter, {}, ai);
            assert.deepStrictEqual(playerAttacks, [], 'karma alone must not make a clanmate a PvP target');
            assert.deepStrictEqual(npcAttacks, [threatNpc.fetchId()], 'a red clanmate does not interrupt mob combat');
            assert.strictEqual(hunting.pkSighting, undefined);

            World.insertUser(strangerSession);
            HuntingState.tick(hunting, hunter, {}, ai);
        } finally {
            Tendency.roll = originalRoll;
        }
        assert.deepStrictEqual(playerAttacks, [stranger.fetchId()], 'a closer clanmate must not hide a hostile PK');

        stranger.fetchClanId = hunter.fetchClanId;
        hunting.incomingThreatId = undefined;
        let swinging = true;
        hunter.state.fetchHits = () => swinging;
        hunter.state.setHits = value => { swinging = value; };
        HuntingState.tick(hunting, hunter, {}, ai);
        await Promise.resolve();
        assert.strictEqual(hunting.currentTargetId, undefined, 'a PK who joins the hunter\'s clan must be dropped');
        assert.strictEqual(hunter.selected, undefined);
        assert.strictEqual(swinging, false, 'the attack against the old target must stop');

        const unreachableNpc = {
            fetchId: () => 1201,
            fetchName: () => 'unreachable mob',
            fetchAttackable: () => true,
            isDead: () => false,
            fetchLocX: () => 900,
            fetchLocY: () => 0,
            fetchLocZ: () => 0,
            fetchLevel: () => 5
        };
        const stalledBot = actor(2000012);
        stalledBot.state.fetchTowards = () => true;
        const stalledSession = {
            accountId: 'bot_stalled_target',
            actor: stalledBot,
            plan: 'hunting',
            currentTargetId: unreachableNpc.fetchId()
        };
        World.user = { sessions: [stalledSession] };
        World.npc = { spawns: [unreachableNpc] };
        World.fetchNpcsInRadius = () => [unreachableNpc];
        World.fetchUser = () => Promise.reject(new Error('user_not_found'));
        World.fetchNpc = () => Promise.resolve(unreachableNpc);

        for (let i = 0; i < 6; i++) {
            HuntingState.tick(stalledSession, stalledBot, {}, {
                say() {},
                getStatus() { return {}; },
                executeCombat() {}
            });
            await new Promise((resolve) => setImmediate(resolve));
        }

        assert.strictEqual(stalledSession.currentTargetId, undefined, 'hunter should abandon a target after repeated movement without progress');
        assert(stalledSession.targetRetryAfter?.[unreachableNpc.fetchId()] > Date.now(), 'abandoned target should receive a retry cooldown');
        assert.strictEqual(stalledSession.lastDecision.reason, 'no_progress', 'target abandonment should be observable');

        HuntingState.tick(stalledSession, stalledBot, {}, {
            say() {},
            getStatus() { return {}; },
            executeCombat() {}
        });
        assert.strictEqual(stalledSession.currentTargetId, undefined, 'hunter should not immediately reacquire a cooled-down target');

        let rejectOldLookup;
        let fetchedNpcId = null;
        stalledSession.currentTargetId = unreachableNpc.fetchId();
        World.fetchUser = () => new Promise((_resolve, reject) => { rejectOldLookup = reject; });
        World.fetchNpc = (id) => {
            fetchedNpcId = id;
            return Promise.resolve(unreachableNpc);
        };

        HuntingState.tick(stalledSession, stalledBot, {}, {
            say() {},
            getStatus() { return {}; },
            executeCombat() {}
        });
        stalledSession.currentTargetId = 9999;
        rejectOldLookup(new Error('user_not_found'));
        await new Promise((resolve) => setImmediate(resolve));

        assert.strictEqual(fetchedNpcId, unreachableNpc.fetchId(), 'NPC fallback should use the captured target id');
        assert.strictEqual(stalledSession.currentTargetId, 9999, 'stale target callbacks should not clear a newer target');
    } finally {
        Math.random = originalRandom;
    }
}

// C4 stand-up (Lisvus L2PcInstance.standUp/StandUpTask): a seated solo bot
// attacked while resting broadcasts its stand at once and swings only when the
// 2.5 s stand-up ends, not in the same turn as the stand.
{
    const State = invoke('GameServer/Model/State');
    const Attack = invoke('GameServer/Actor/Attack');
    const Generics = invoke('GameServer/Actor/Generics');
    const saved = [];
    const timers = new Map();
    const start = Date.now();
    let now = start;
    const patch = (object, key, value) => {
        const old = object[key];
        saved.push(() => { object[key] = old; });
        object[key] = value;
    };
    const advance = (ms) => {
        const end = now + ms;
        for (;;) {
            const next = [...timers].filter(([, timer]) => timer.at <= end).sort((a, b) => a[1].at - b[1].at)[0];
            if (!next) break;
            now = next[1].at;
            timers.delete(next[0]);
            next[1].fn();
        }
        now = end;
    };
    try {
        patch(global, 'setTimeout', (fn, ms) => {
            const id = { unref() {} };
            timers.set(id, { fn, at: now + ms });
            return id;
        });
        patch(global, 'clearTimeout', id => timers.delete(id));
        patch(Date, 'now', () => now);
        const swings = [];
        patch(Generics, 'attackExec', (_session, _actor, data) => swings.push({ at: now - start, id: data.id }));
        patch(Generics, 'stopAutomation', () => {});

        const restingBot = actor(2000030);
        restingBot.state = new State();
        restingBot.state.setSeated(true);
        restingBot.attack = new Attack();
        restingBot.effects = {};
        restingBot.isDead = () => false;
        restingBot.isBlocked = () => restingBot.state.isBlocked();
        const restingSession = {
            accountId: 'bot_resting_stand_up',
            actor: restingBot,
            plan: 'resting',
            incomingThreatId: threatNpc.fetchId(),
            incomingThreatAt: now,
            packets: [],
            dataSendToOthers(packet) { this.packets.push(packet); },
            dataSendToMeAndOthers(packet) { this.packets.push(packet); }
        };
        World.user = { sessions: [restingSession] };
        World.npc = { spawns: [threatNpc] };
        World.fetchNpcsInRadius = () => [];
        invoke('GameServer/Bot/AI/States/RestingState').tick(restingSession, restingBot, Generics, {
            say() {},
            executeCombat(combatSession, combatBot, npc) {
                Generics.attackRequest(combatSession, combatBot, { id: npc.fetchId() });
            }
        });

        const waitTypes = restingSession.packets.filter(packet => packet[0] === 0x2f);
        assert.strictEqual(waitTypes.length, 1, 'the resting bot broadcasts one stand-up');
        assert.strictEqual(waitTypes[0].readInt32LE(5), 1, 'the broadcast posture is standing');
        assert.strictEqual(restingSession.plan, 'hunting', 'a healthy resting bot fights back');
        assert.deepStrictEqual(swings, [], 'no swing starts in the same turn as the stand-up');
        advance(2499);
        assert.deepStrictEqual(swings, [], 'no swing starts while the 2.5 s stand-up plays');
        advance(1);
        assert.deepStrictEqual(swings, [{ at: 2500, id: threatNpc.fetchId() }], 'the swing starts once when the stand-up ends');
    } finally {
        saved.reverse().forEach(restore => restore());
    }
}

targetLifecycleChecks()
    .then(() => console.log('Bot hunting self-defense checks passed'))
    .catch((err) => {
        console.error(err);
        process.exitCode = 1;
    });
