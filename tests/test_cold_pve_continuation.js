const assert = require('assert');
require('../src/Global');
invoke('GameServer/DataCache').init();
const Cold = invoke('GameServer/Bot/Population/ColdCombatProfile');
const Solo = invoke('GameServer/Bot/Population/BackgroundResolver');
const Party = invoke('GameServer/Bot/Population/BackgroundPartyResolver');
const Encounter = require('../src/GameServer/Bot/Population/ColdPveEncounter');
const original = Cold.npcForSpot;
const start = 1750000000000;
const base = { characterId: 901, name: 'Slow', level: 12, phase: 'cold', activity: 'hunting',
    loc: { locX: 0, locY: 0, locZ: 0 }, inventory: {},
    vitals: { hp: 500, maxHp: 500, mp: 200, maxMp: 200 },
    stats: { classId: 0, coldCombat: { version: 1, classId: 0,
        base: { str: 40, dex: 30, con: 43, int: 21, wit: 11, men: 25 },
        equipment: { weaponKind: 'Weapon.Sword', pAtk: 80, pAtkRnd: 0, mAtk: 40,
            atkSpd: 379, critical: 0, accur: 100, pDef: 120, mDef: 50, evasion: 0, bonusMp: 0, shieldPDef: 0 },
        skills: [], effects: [] } } };
const spot = { id: 'continuation', name: 'Long fights', minLevel: 12, maxLevel: 12, avgLevel: 12,
    // Dense enough that the walk to a mob (T106) fits the 12 s round.
    density: 30, rewards: { exp: 1000, sp: 10, adenaMin: 1, adenaMax: 1 } };
let selected = 0;
let mobHp = 1200;
Cold.npcForSpot = () => { selected++; return { level: 12, maxHp: mobHp, pAtk: 1, pAtkRnd: 0,
    pDef: 200, mDef: 100, accur: 1, evasion: 0, critical: 0, atkSpd: 253 }; };
const merge = (state, patch) => JSON.parse(JSON.stringify({ ...state, ...patch,
    stats: { ...state.stats, ...patch.stats }, vitals: { ...state.vitals, ...patch.vitals } }));
try {
    let state = structuredClone(base), previousHp = mobHp, won = false, first;
    for (let i = 0; i < 19; i++) {
        const result = Solo.resolveSolo({ state, spot, elapsedMs: 12000, timestamp: start + i * 60000, rng: () => .5 });
        assert(result.debug.combatActions <= 48 * 5);
        state = merge(state, result.patch);
        if (result.debug.wins) { won = true; assert(result.materialize.exp > 0); break; }
        first ||= structuredClone(result.patch.stats.pveEncounter);
        assert.strictEqual(result.debug.fights, 0);
        assert.strictEqual(result.materialize.exp, 0);
        assert(state.stats.pveEncounter.hp < previousHp, 'each slice must damage the same mob');
        previousHp = state.stats.pveEncounter.hp;
        assert.strictEqual(selected, 1, 'resume must not resample an opponent');
    }
    assert(won, 'solo must eventually finish a mob that exceeds one slice');
    assert.strictEqual(Encounter.read(first, Encounter.key([base], { ...spot, id: 'elsewhere' }), start + 60000), null);
    assert.strictEqual(Encounter.read(first, first.key, start + 11 * 60000), null, 'stale encounters expire');
    const fatal = Solo.resolveSolo({ state: { ...base, stats: { ...base.stats, pveEncounter: {
        ...first, mob: { ...first.mob, pAtk: 1e9, accur: 1000 }, mobReadyAt: 0, botReadyAt: 1000
    } } }, spot, elapsedMs: 12000, timestamp: start + 60000, rng: () => .5 });
    assert.strictEqual(fatal.debug.died, true);
    assert.strictEqual(fatal.patch.stats.pveEncounter, null);
    assert.strictEqual(fatal.debug.fights, 1);
    const exhausted = Solo.resolveSolo({ state: { ...base, stats: { ...base.stats, pveEncounter: {
        ...first, hp: 1e9, slices: Encounter.MAX_SLICES - 1
    } } }, spot, elapsedMs: 12000, timestamp: start + 60000, rng: () => .5 });
    assert.strictEqual(exhausted.patch.stats.pveEncounter, null, 'an unwinnable fight cannot continue forever');
    assert.strictEqual(exhausted.debug.fights, 1);
    // A fight begun late in a round stands in the next one, which starts before
    // that fight's clock: the same mob, nothing dropped.
    {
        const late = Solo.resolveSolo({ state: structuredClone(base), spot, elapsedMs: 60000, timestamp: start, rng: () => .5 });
        assert(late.debug.walkedMs > 500 && late.patch.stats.pveEncounter, 'the mob is met after a walk and outlives the round');
        const before = selected;
        const nextRound = Solo.resolveSolo({ state: merge(base, late.patch), spot, elapsedMs: 500, timestamp: start + 500, rng: () => .5 });
        assert.strictEqual(selected, before, 'the next round does not pick another mob');
        assert.strictEqual(nextRound.debug.pendingFight, true, 'the fight goes on');
    }
    // A rebuild that moves the step's target does not drop the engaged mob.
    {
        const before = selected;
        const moved = Solo.resolveSolo({ state: { ...base, stats: { ...base.stats, pveEncounter: first } }, spot, targetNpcId: 777,
            elapsedMs: 12000, timestamp: start + 60000, rng: () => .5 });
        assert.strictEqual(selected, before, 'no new mob is picked');
        assert(moved.patch.stats.pveEncounter?.hp < first.hp, 'the same mob takes the blows');
    }
    // A bot that wants a trip ends its engaged fight and starts no other: the
    // next step is free to go, whatever the rounds' budget.
    {
        const before = selected;
        const lastBlow = { ...first, hp: 1 };
        const fighting = { ...base, stats: { ...base.stats, pveEncounter: lastBlow } };
        assert.strictEqual(Encounter.holdsTrip(fighting, { needed: true }, start + 60000), true, 'the trip waits this step');
        const ended = Solo.resolveSolo({ state: fighting, spot, lastFight: true, elapsedMs: 60000, timestamp: start + 60000, rng: () => .5 });
        assert.strictEqual(ended.debug.wins, 1, 'the engaged mob falls');
        assert.strictEqual(selected, before, 'no new fight starts in a 60 s round');
        assert.strictEqual(ended.patch.stats.pveEncounter, null);
        assert.strictEqual(Encounter.holdsTrip(merge(fighting, ended.patch), { needed: true }, start + 90000), false, 'the next step goes');
        const noFight = Solo.resolveSolo({ state: structuredClone(base), spot, lastFight: true, elapsedMs: 60000, timestamp: start + 60000, rng: () => .5 });
        assert.strictEqual(noFight.debug.attemptedFights, 0, 'with no fight engaged none starts');
    }
    // A fight the round cut with the bot's HP below the rest line goes on against
    // a mob it cannot outrun: the mob does not vanish, no fight is counted, and
    // the next round picks it up.
    const cornered = { ...first, mob: { ...first.mob, runSpd: 1000 } };
    const hurt = Solo.resolveSolo({ state: { ...base, vitals: { ...base.vitals, hp: 100 }, stats: { ...base.stats, pveEncounter: cornered } },
        spot, elapsedMs: 12000, timestamp: start + 60000, rng: () => .5 });
    assert.strictEqual(hurt.patch.activity, 'hunting', 'a bot in a live fight does not sit down');
    assert(hurt.patch.stats.pveEncounter?.hp > 0 && hurt.patch.stats.pveEncounter.hp < first.hp, 'the same mob stays pending, with the damage done');
    assert.strictEqual(hurt.debug.pendingFight, true);
    assert.strictEqual(hurt.debug.fights, 0, 'a cut fight is not a finished one');
    assert.strictEqual(hurt.patch.stats.restUntil, null);
    // The same bot once its mob is dead sits down.
    const killed = Solo.resolveSolo({ state: { ...base, vitals: { ...base.vitals, hp: 100 },
        stats: { ...base.stats, pveEncounter: { ...first, hp: 1 } } }, spot, elapsedMs: 12000, timestamp: start + 60000, rng: () => .5 });
    assert.strictEqual(killed.debug.wins, 1);
    assert.strictEqual(killed.patch.activity, 'resting', 'the rest comes after the kill');
    assert.strictEqual(killed.patch.stats.pveEncounter, null);
    // A mage out of MP for any cast, against a mob it cannot outrun: the survival
    // floor waits for the fight's end too.
    const mageMob = { ...first.mob, hp: 1e6, runSpd: 1000 };
    const caster = { ...base, vitals: { ...base.vitals, mp: 0 }, stats: { ...base.stats, classId: 10, coldCombat: { ...base.stats.coldCombat, classId: 10,
        skills: [{ selfId: 1177, level: 1, mp: 10, passive: false }] } } };
    const casting = Solo.resolveSolo({ state: { ...caster, stats: { ...caster.stats, pveEncounter:
        Encounter.save(null, Encounter.key([caster], spot), mageMob, 1e6, start + 48000, { botReadyAt: 0, mobReadyAt: 0 }) } },
    spot, elapsedMs: 12000, timestamp: start + 60000, rng: () => .5 });
    assert(casting.patch.stats.pveEncounter?.hp > 0, 'the fight of a mage out of MP stays pending');
    assert.strictEqual(casting.patch.activity, 'hunting');
    // A record too old to go on is no fight: the floor reads, and the mage rests.
    const stale = Solo.resolveSolo({ state: { ...caster, stats: { ...caster.stats, pveEncounter:
        Encounter.save(null, Encounter.key([caster], spot), mageMob, 1e6, start - 3600000, { botReadyAt: 0, mobReadyAt: 0 }) } },
    spot, elapsedMs: 12000, timestamp: start + 60000, rng: () => .5 });
    assert.strictEqual(stale.patch.activity, 'resting', 'a stale record does not hold the survival floor back');
    const rest = Solo.resolveSolo({ state: { ...base, activity: 'resting', stats: { ...base.stats, pveEncounter: first } },
        spot, elapsedMs: 60000, timestamp: start + 60000, rng: () => .5 });
    assert.strictEqual(rest.patch.stats.pveEncounter, null, 'rest abandons the encounter');

    selected = 0; mobHp = 4000;
    let members = [901, 902].map(characterId => ({ ...structuredClone(base), characterId, activity: 'grouped',
        party: { partyId: 'test-party', role: 'dps' } }));
    let party = { partyId: 'test-party', memberIds: [901, 902], leaderId: 901, spotId: spot.id, stats: {} };
    // A slow pull uses the rest of a long round, without picking a new
    // target or getting paid for every slice.
    mobHp = 1e7;
    const long = Party.resolve({ party, members, spot, elapsedMs: 60000, timestamp: start, rng: () => .5 });
    assert(long.partyPatch.stats.pveEncounter.slices > 1);
    assert.strictEqual(selected, 1);
    assert.strictEqual(long.debug.fights, 0);
    assert(long.memberResults.every(m => m.result.materialize.exp === 0));
    selected = 0; mobHp = 4000;
    previousHp = mobHp; won = false;
    for (let i = 0; i < 19; i++) {
        const result = Party.resolve({ party, members, spot, elapsedMs: 12000, timestamp: start + i * 60000, rng: () => .5 });
        assert(result.debug.combatActions <= 96, 'party keeps its original per-slice action cap');
        const huntMs = result.partyPatch.stats.recommendationHunt.pending['901:902'];
        assert(huntMs > 0 && huntMs <= (i + 1) * 12000,
            'shared hunt records active simulated combat, excluding the longer wall-clock gaps between resolves');
        party = JSON.parse(JSON.stringify({ ...party, ...result.partyPatch, stats: { ...party.stats, ...result.partyPatch.stats } }));
        members = result.memberResults.map(({ state, result }) => merge(state, result.patch));
        if (result.debug.wins) { won = true; assert(result.memberResults.some(x => x.result.materialize.exp > 0)); break; }
        assert.strictEqual(party.stats.fightsResolved, 0, 'partial combat is not a loss or completed fight');
        assert(party.stats.pveEncounter.hp < previousHp);
        previousHp = party.stats.pveEncounter.hp;
        assert.strictEqual(selected, 1);
        assert(result.memberResults.every(x => x.result.debug.fights === 0 && x.result.materialize.exp === 0));
        const altered = Encounter.key(members.slice(1), spot, party.partyId);
        assert.strictEqual(Encounter.read(party.stats.pveEncounter, altered, start + i * 60000), null);
    }
    assert(won, 'party must eventually finish its shared mob');
    assert.strictEqual(party.stats.fightsResolved, 1);
    assert.strictEqual(party.stats.fightsWon, 1);
    // The round lives the rest of its time: the finished mob is not pending; the walk
    // to a next one may engage it (a newly picked mob).
    assert(party.stats.pveEncounter === null || selected === 2, 'the finished mob does not stay pending');
    // A fight the slice bound gives up is a fight's end: a member below its line rests then.
    {
        mobHp = 1e7;
        const fresh = Party.resolve({ party: { ...party, stats: {} }, members, spot, elapsedMs: 12000, timestamp: start + 21 * 60000, rng: () => .5 });
        const record = { ...fresh.partyPatch.stats.pveEncounter, slices: Encounter.MAX_SLICES - 1 };
        const hurt = members.map(member => ({ ...member, vitals: { ...member.vitals, hp: 50 } }));
        const given = Party.resolve({ party: { ...party, stats: { pveEncounter: record } }, members: hurt, spot, elapsedMs: 12000,
            timestamp: start + 22 * 60000, rng: () => .5 });
        assert.strictEqual(given.partyPatch.stats.pveEncounter, null, 'the bound drops the fight');
        assert(given.memberResults.every(({ result }) => result.patch.activity === 'resting'), 'the wounded party rests');
        // A party that wants a trip ends its engaged fight and starts no other.
        selected = 0; mobHp = 4000;
        const ending = Party.resolve({ party: { ...party, stats: { pveEncounter: { ...record, slices: 1, hp: 1 } } }, members, spot, lastFight: true,
            elapsedMs: 60000, timestamp: start + 22 * 60000, rng: () => .5 });
        assert.strictEqual(ending.debug.wins, 1, 'the engaged mob falls');
        assert.strictEqual(selected, 0, 'no new fight starts');
        assert.strictEqual(ending.partyPatch.stats.pveEncounter, null);
    }
    Cold.npcForSpot = () => ({ avoided: true, reason: 'target_resistance' });
    const avoided = Party.resolve({ party, members, spot, elapsedMs: 60000, timestamp: start + 20 * 60000, rng: () => .5 });
    assert.strictEqual(avoided.debug.fights, 0, 'an avoided encounter cannot inflate the planned fight count');
    assert.strictEqual(avoided.partyPatch.stats.recommendationHunt.pending['901:902'], party.stats.recommendationHunt.pending['901:902'],
        'an avoided fight adds no shared-hunt time');
    console.log('Cold PvE continuation: serialized solo/party damage, bounded slices, one reward, reset and honest counters passed');
} finally { Cold.npcForSpot = original; }
