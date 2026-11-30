const assert = require('assert');
const fs = require('fs'), os = require('os'), path = require('path');
require('../src/Global');
// U26 (user, 2026-10-05): can-I-win is a chance with one roll per decision. A fixed
// middle roll (0.49) makes each such decision the author's threshold (willing iff
// chance >= 0.5, i.e. ratio >= threshold); the chance itself is tested in test_visible_strength.
require('../src/GameServer/Bot/AI/TendencyRoll').roll = () => 0.49;
const Database = invoke('Database');
const Life = invoke('GameServer/Bot/Population/BotLifeState');
const Owner = invoke('GameServer/Bot/Population/ColdSimulationOwner');
const Parties = invoke('GameServer/Bot/Population/BackgroundPartyState');
const Memory = invoke('GameServer/Social/InteractionMemoryRuntime');
const Repository = invoke('GameServer/Social/InteractionMemoryRepository');
const Profile = invoke('GameServer/Bot/Population/ColdCombatProfile');
const Pvp = require('../src/GameServer/Bot/Population/ColdPvpResolver');
const { seeded } = require('../src/GameServer/Bot/AI/TendencyRoll');
const { ColdCompetitionActions } = require('../src/GameServer/Bot/Population/ColdCompetitionActions');
const Conflict = require('../src/GameServer/Bot/Population/ColdPartyConflict');
const Wait = require('../src/GameServer/Bot/Population/ColdCompetitionWait');
const Resolver = invoke('GameServer/Bot/Population/BackgroundResolver');
const PartyResolver = invoke('GameServer/Bot/Population/BackgroundPartyResolver');
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'l2-cold-pvp-'));
options.default.Database.path = path.join(dir, 'test.sqlite');
const at = Date.now();
const ids = Array.from({ length: 38 }, (_, i) => i + 1);
const traits = { empathy: 0, assertiveness: 1, commitment: 1, sociability: 1, caution: 0 };
const personaFor = () => ({ traits });
const state = id => Life.cachedState(id);
const ordinaryHunt = process.argv.includes('--ordinary-hunt');
const base = { life: Life, owner: Owner, parties: Parties, memory: Memory, now: () => at,
    participantAllowed: () => true, contestContextAllowed: () => true, onState() {},
    pvpEnabled: () => true, conflictsEnabled: () => true, personaFor,
    waitMs: 15000, rng: () => 0.2 };
function event(a, b, key = `cold-pvp:${a}:${b}`) {
    const participant = id => {
        const p = Parties.find(state(id).party?.partyId);
        return { id, revision: state(id).simulation.revision, memoryRevision: Memory.snapshot(id).revision,
            partyId: p?.partyId, partyRevision: p?.revision, size: p?.memberIds.length || 1 };
    };
    // U26: each side's can-I-win, rolled once at the dispute and carried on the event.
    return { key, at, pressure: 3, spotId: 'test', npcId: 10, action: 'contest', pvpIntent: true, willing: [true, true],
        actor: participant(a), peer: participant(b) };
}
async function party(members) {
    const prepared = Parties.prepareCommit({ partyId: `pvp-party-${members[0]}`, leaderId: members[0], memberIds: members,
        spotId: 'test', status: 'active', startedAt: at, nextResolveAt: at + 45000,
        stats: ordinaryHunt ? {} : { objective: { npcId: 10 } } });
    const assigned = members.map(id => Life.preparePartyAssignment(state(id), prepared.row.partyId, 'dps', members[0], at + 45000));
    const formed = await Database.commitBackgroundPartyMembership({ party: prepared.row, members: assigned });
    assert(formed.ok);
    Life.acceptPartyAssignments(assigned, formed.lifeRows);
    return Parties.acceptRow(formed.partyRow);
}
async function main() {
    invoke('GameServer/DataCache').init();
    if (ordinaryHunt) invoke('GameServer/Bot/Population/SpotProfiles').cache = [
        { id: 'test', avgLevel: 40, npcEntries: [{ selfId: 10, level: 40, count: 10 }] }
    ];
    Database.init();
    for (const id of ids) {
        const stats = { classId: 0, equipmentPlan: ordinaryHunt ? { status: 'active', strategy: 'market', market: { town: 'Dion' } }
            : { status: 'active', next: { npcId: 10, spotId: 'test' } },
            coldCombat: { version: 1, classId: 0, cp: id % 3 === 1 ? 0 : 500, cpAt: at,
                base: { str: 40, dex: 30, con: 43, int: 21, wit: 11, men: 25 },
                equipment: { weaponKind: 'Weapon.Sword', pAtk: id % 3 === 0 ? 5000 : 300, pAtkRnd: 0,
                    mAtk: 100, atkSpd: 379, critical: 0, accur: 0, pDef: 200, mDef: 100, evasion: 0 },
                effects: [{ key: 'test_buff', id: 1040, level: 1, type: 'buff', expiresAt: at + 60000, stats: {} }],
                skills: [{ selfId: 1, level: 1, passive: true }] } };
        const hp = id % 3 === 1 ? 20 : 1000;
        await Database.execute(['INSERT INTO accounts(username,password) VALUES (?,?)', [`bot_pvp_${id}`, 'test']]);
        await Database.execute([`INSERT INTO characters(id,username,name,classId,race,level,hp,maxHp,mp,maxMp,sex,face,hair,hairColor,locX,locY,locZ)
            VALUES (?,?,?,0,0,40,?,1000,500,500,0,0,0,0,50000,15000,-5000)`, [id, `bot_pvp_${id}`, `Pvp${id}`, hp]]);
        await Database.execute([`INSERT INTO bot_life_state(characterId,accountName,characterName,phase,activity,spotId,hp,maxHp,mp,maxMp,level,
            locX,locY,locZ,nextResolveAt,lastResolvedAt,updatedAt,statsJson)
            VALUES (?,?,?,'cold','hunting','test',?,1000,500,500,40,50000,15000,-5000,?,?,?,?)`,
        [id, `bot_pvp_${id}`, `Pvp${id}`, hp, at + 30000, at - 30000, at, JSON.stringify(stats)]]);
    }
    await Life.init(); await Parties.init(); await Memory.ensureMany(ids);
    // Live profiles, fixed randomness, same result after serialization, no input mutation.
    const left = state(2), right = { ...state(5), stats: { ...state(5).stats, coldCombat: {
        ...state(5).stats.coldCombat, skills: [{ selfId: 1177, level: 5, spell: true, passive: false, power: 50, mp: 20, hitTime: 1000, reuse: 1000 }] } } };
    const sides = [{ principal: left, members: [left] }, { principal: right, members: [right] }];
    const original = JSON.stringify(sides);
    const run = input => Pvp.resolve({ sides: input, roles: new Map(), timestamp: at, rng: seeded('duel'), personaFor });
    const duel = run(sides);
    assert(duel.started);
    assert.deepStrictEqual(run(JSON.parse(original)), duel);
    assert.strictEqual(JSON.stringify(sides), original);
    // A worn Nightmare shield redirects part of an incoming melee hit before CP,
    // even when the defender never takes a turn of its own.
    const striker = structuredClone(left);
    const guard = structuredClone(right);
    for (const fighter of [striker, guard]) {
        fighter.inventory = undefined;
        Object.assign(fighter.stats.coldCombat, { skills: [], cp: 0, effects: [] });
    }
    const singleSwing = () => Pvp.resolve({
        sides: [{ principal: striker, members: [striker] }, { principal: guard, members: [guard] }],
        roles: new Map(), timestamp: at, rng: () => 0.5, personaFor, openingSide: 0,
        step: { until: at + 1, expiresAt: at + 30000, maxActions: 1 }
    });
    const withoutShield = singleSwing();
    assert.equal(withoutShield.actions, 1);
    const share = Math.floor((guard.vitals.hp - withoutShield.fighters[1].hp) * 0.05);
    assert(share > 0);
    guard.stats.coldCombat.effects = [{ key: 'armor_set:374:3551:shield', id: 3551, category: 'armor_set',
        type: 'item_passive', stats: { reflectDam: 5 } }];
    const withShield = singleSwing();
    assert.equal(withShield.fighters[0].hp, withoutShield.fighters[0].hp - share);
    assert.equal(withShield.fighters[1].hp, withoutShield.fighters[1].hp + share);
    // The Chain Mail passive changes the actual cold PvP hit against the
    // same defenses. A sword ignores dagger vulnerability.
    striker.stats.coldCombat.equipment.weaponKind = 'Weapon.Knife';
    guard.stats.coldCombat.effects = [];
    const bareDaggerHit = guard.vitals.hp - singleSwing().fighters[1].hp;
    guard.stats.coldCombat.effects = [{ key: 'armor_set:354:3509:set', id: 3509, category: 'armor_set',
        type: 'item_passive', stats: {} }];
    const protectedDaggerHit = guard.vitals.hp - singleSwing().fighters[1].hp;
    assert(bareDaggerHit > protectedDaggerHit);
    assert(Math.abs(protectedDaggerHit - bareDaggerHit * 0.9476) <= 1);
    striker.stats.coldCombat.equipment.weaponKind = 'Weapon.Sword';
    assert.equal(singleSwing().fighters[1].hp, withoutShield.fighters[1].hp);
    // C4 (Lisvus updatePvPStatus, onKillUpdatePvPKarma): hitting a character
    // with karma flags nobody and killing it is PvP; a killer with karma gets
    // nothing for a flagged victim.
    const strong = state(3), weak = { ...state(1), vitals: { ...state(1).vitals, hp: 900 } };
    const withStats = (s, stats) => ({ ...s, stats: { ...s.stats, ...stats } });
    const killFight = (killer, victim) => Pvp.resolve({ sides: [{ principal: killer, members: [killer] },
        { principal: victim, members: [victim] }], roles: new Map(), timestamp: at, rng: seeded('c4-kill'), personaFor, openingSide: 0 });
    const redVictim = killFight(strong, withStats(weak, { karma: 500 }));
    assert.deepStrictEqual(redVictim.fighters.find(f => f.id === strong.characterId).kills.map(k => k.outcome), ['pvp'],
        'killing a character with karma is PvP');
    assert.strictEqual(redVictim.updates.get(strong.characterId).stats.coldPvp.flagUntil, 0, 'hitting a character with karma does not flag');
    const redKiller = killFight(withStats(strong, { karma: 500 }), withStats(weak, { coldPvp: { flagUntil: at + 10000 } }));
    assert.deepStrictEqual(redKiller.fighters.find(f => f.id === strong.characterId).kills.map(k => k.outcome), ['none'],
        'a killer with karma gets nothing for a flagged victim');
    // Exercise mode propagation through the real resolver, including the MP
    // spent by its first completed action rather than only selector metadata.
    function modeFighter(classId, skillId, skillLevel) {
        const fighter = structuredClone(left);
        fighter.stats.classId = classId;
        fighter.stats.coldCombat.classId = classId;
        fighter.stats.coldCombat.skills = Profile.skillSnapshotsFromRecords([{ selfId: skillId, level: skillLevel }]);
        fighter.stats.coldCombat.equipment.weaponKind = classId === 9 ? 'Weapon.Bow' : 'Weapon.Sword';
        const profile = Profile.profileFor(fighter, at);
        fighter.vitals.hp = profile.maxHp;
        fighter.vitals.maxHp = profile.maxHp;
        fighter.vitals.maxMp = profile.maxMp;
        return { fighter, profile, cost: profile.skills[0].mp };
    }
    function firstModeAction(fighter, inParty = false) {
        const opponent = { ...structuredClone(fighter), characterId: 95 };
        const companion = { ...structuredClone(fighter), characterId: 90 };
        // A caster at its last MP is clearly weaker at the U26 start gate; this checks
        // its first action, so the gate's rare exception lets it open (roll under 0.02).
        const Tendency = require('../src/GameServer/Bot/AI/TendencyRoll');
        Tendency.roll = () => 0.01;
        const result = Pvp.resolve({
            sides: [{ principal: fighter, members: inParty ? [fighter, companion] : [fighter] },
                { principal: opponent, members: [opponent] }],
            roles: new Map([[90, 'support']]), timestamp: at, rng: seeded('class-mode'), personaFor,
            openingSide: 0, step: { until: at + 1, expiresAt: at + 30000, maxActions: 1 }
        });
        Tendency.roll = () => 0.49;
        assert(result.started && result.actions === 1, 'resolve exactly one hostile action');
        return result.fighters.find(f => f.id === fighter.characterId);
    }
    const archerMode = modeFighter(9, 56, 15);
    archerMode.fighter.vitals.mp = archerMode.cost;
    for (const inParty of [false, true]) {
        const action = firstModeAction(archerMode.fighter, inParty);
        assert.strictEqual(action.skills, 1, 'PvP archers spend their final affordable shot instead of applying a PvE reserve');
        assert.strictEqual(action.mp, 0);
    }
    const supportMode = modeFighter(15, 1177, 5);
    supportMode.fighter.vitals.mp = supportMode.profile.maxMp * 0.27 + supportMode.cost;
    assert.strictEqual(firstModeAction(supportMode.fighter).skills, 1, 'solo support keeps its 25% reserve');
    const partySupportAction = firstModeAction(supportMode.fighter, true);
    assert.strictEqual(partySupportAction.skills, 0, 'party PvP support keeps 30% MP for allies');
    assert.strictEqual(partySupportAction.mp, supportMode.fighter.vitals.mp);
    supportMode.fighter.vitals.mp = supportMode.profile.maxMp * 0.35 + supportMode.cost;
    assert.strictEqual(firstModeAction(supportMode.fighter, true).skills, 1, 'party PvP uses a 30%, not a 45% PvE reserve');
    const aggressionConfig = require('../src/GameServer/Bot/Population/PopulationConfig');
    const savedAggression = aggressionConfig.pvpAggression;
    try {
        aggressionConfig.pvpAggression = 0;
        assert.strictEqual(run(sides).reason, 'pvp_passive', 'zero aggression rejects even a stale cold initiation forecast');
        const injuredSides = JSON.parse(original);
        injuredSides[0].members[0].vitals.hp = Profile.profileFor(left, at).maxHp * 0.2;
        const resume = () => Pvp.resolve({ sides: injuredSides, roles: new Map(), timestamp: at,
            rng: seeded('aggression-retreat'), personaFor: () => ({ traits: { caution: 0.5 } }),
            step: { resuming: true, until: at + 1000, expiresAt: at + 30000 } });
        const passive = resume();
        assert(passive.started && passive.outcome === 'retreated', 'passive bots still resolve existing combat and retreat');
        aggressionConfig.pvpAggression = 0.25;
        assert.strictEqual(resume().outcome, 'retreated', 'calm bots withdraw earlier at low HP');
        aggressionConfig.pvpAggression = 1;
        assert(resume().actions > 0, 'aggressive bots accept another combat action at the same HP');
    } finally {
        aggressionConfig.pvpAggression = savedAggression;
    }
    assert(duel.actions <= Pvp.MAX_ACTIONS && duel.durationMs <= Pvp.MAX_DURATION_MS);
    assert(duel.fighters.some(f => f.cp < Profile.fightProfile(f.id === left.characterId ? left : right, at).cp));
    assert(duel.fighters.find(f => f.id === right.characterId).mp < right.vitals.mp, 'magic spends real MP');
    const protectedSides = sides.map(side => ({ ...side, members: side.members.map(s => ({ ...s, stats: { ...s.stats, clanId: 9 } })) }));
    assert.strictEqual(run(protectedSides).reason, 'pvp_protected_context');
    const peace = sides.map(side => ({ ...side, members: side.members.map(s => ({ ...s, loc: { locX: 83400, locY: 148600, locZ: -3400 } })) }));
    assert.strictEqual(run(peace).reason, 'pvp_protected_context');
    const fullSides = [0, 1].map(side => {
        const members = Array.from({ length: 9 }, (_, index) => ({ ...left, characterId: 100 + side * 9 + index,
            stats: { ...left.stats, coldCombat: { ...left.stats.coldCombat,
                equipment: { ...left.stats.coldCombat.equipment, pAtk: 1, pDef: 100000, mDef: 100000 } } } }));
        return { principal: members[0], members };
    });
    const fullRoles = new Map(fullSides.flatMap(s => s.members.map(m => [m.characterId, 'support'])));
    const measuredAt = performance.now();
    const fullFight = Pvp.resolve({ sides: fullSides, roles: fullRoles, timestamp: at, rng: seeded('9v9'), personaFor });
    const computeMs = performance.now() - measuredAt;
    assert(fullFight.started && fullFight.fighters.length === 18);
    assert(fullFight.actions <= Pvp.MAX_ACTIONS && fullFight.durationMs <= Pvp.MAX_DURATION_MS);
    assert(fullFight.incidents.length <= 18, 'actual attribution stays linear in roster size');
    const healer = { ...right, stats: { ...right.stats, coldCombat: { ...right.stats.coldCombat,
        // A real learned rank (Battle Heal 1): the kit a save rebuilds from the skill rows carries the same numbers.
        skills: Profile.skillSnapshotsFromRecords([{ selfId: 1015, level: 1 }]) } } };
    const injured = { ...right, characterId: 90, vitals: { ...right.vitals, hp: 350 } };
    const healedFight = Pvp.resolve({ sides: [sides[0], { principal: healer, members: [healer, injured] }],
        roles: new Map([[90, 'support']]), timestamp: at, rng: seeded('heal'), personaFor });
    assert(healedFight.started && healedFight.fighters.some(f => f.heals > 0), 'learned healing participates in the skirmish');
    assert(healedFight.fighters.find(f => f.id === healer.characterId).mp < healer.vitals.mp);
    const recentVictim = { ...injured, stats: { ...injured.stats, coldPvp: { lastVictimId: left.characterId, lastVictimAt: at } } };
    const waitingVictim = { ...left, stats: { ...left.stats, coldPvp: { readyAt: at + 1000 } } };
    const aidSides = [{ principal: waitingVictim, members: [waitingVictim] }, { principal: healer, members: [healer, recentVictim] }];
    const healOnly = input => Pvp.resolve({ sides: input, roles: new Map([[90, 'support']]), timestamp: at, rng: seeded('aid'), personaFor,
        step: { resuming: true, until: at + 1, expiresAt: at + 30000, maxActions: 1 } });
    const aid = healOnly(aidSides);
    assert.deepStrictEqual(aid.opponentAid, [{ sourceId: left.characterId, targetId: healer.characterId, type: 'aided_opponent' }]);
    assert.deepStrictEqual(healOnly(JSON.parse(JSON.stringify(aidSides))).opponentAid, aid.opponentAid);
    recentVictim.stats.coldPvp.lastVictimAt = at - 15000;
    assert.deepStrictEqual(healOnly(aidSides).opponentAid, [], 'stale damage cannot blame a cold healer');
    const noIntent = await Conflict.apply({ ...base, event: { ...event(25, 27), pvpIntent: false } });
    assert(noIntent.ok && !noIntent.pvp, 'resource disputes do not all become fights');
    const pvpMemoryFor = botId => invoke('GameServer/Bot/AI/BotEventJournal').search({ botId, combatKind: 'pvp' });
    assert.deepStrictEqual(await pvpMemoryFor(25), [], 'a dispute without combat makes no PvP memory');

    // A real accepted solo-vs-party episode commits health, death, PK and memory together.
    await party([1, 2]);
    await Database.execute(['UPDATE bot_life_state SET activity=? WHERE characterId=?', ['resting', 2]]);
    Life.acceptLifecycleRow((await Database.execute(['SELECT * FROM bot_life_state WHERE characterId=?', [2]]))[0]);
    const firstEvent = event(1, 3);
    const first = await new ColdCompetitionActions(base).apply(firstEvent);
    assert(first.ok && first.pvp, JSON.stringify(first));
    assert.strictEqual(state(2).stats.coldCompetition.key, firstEvent.key, 'a party with a recovering teammate can fight');
    assert.strictEqual(state(2).stats.coldCompetition.conflictUntil, undefined, 'and keeps no conflict window after it');
    assert.strictEqual(first.outcome, 'pvp_killed');
    const [firstMemory] = await pvpMemoryFor(1);
    assert.deepStrictEqual(firstMemory.meta.sides, [[1], [3]]);
    assert.deepStrictEqual(firstMemory.meta.kills, [{ killerId: 3, victimId: 1, credit: 'pk' }]);
    assert.strictEqual(firstMemory.meta.losingSide, 0);
    assert.deepStrictEqual(await pvpMemoryFor(2), [], 'a resting teammate was not observed fighting');
    assert.strictEqual(state(1).activity, 'dead');
    assert.strictEqual(state(1).vitals.hp, 0);
    assert.deepStrictEqual(state(1).stats.coldCombat.effects, []);
    assert.strictEqual(state(1).stats.deaths, 1);
    assert(state(1).stats.pvpEnemies.some(e => e.id === 3 && e.kills === 1));
    const killer = (await Database.execute(['SELECT pvp,pk,karma,exp FROM characters WHERE id=3', []]))[0];
    assert.deepStrictEqual({ ...killer }, { pvp: 0, pk: 1, karma: 240, exp: 0 }, 'white target killed before replying is PK');
    assert.strictEqual(state(3).stats.karma, 240, 'worker snapshot receives authoritative karma');
    const relation = Memory.inspect(1).relations.find(r => r.targetId === 3);
    assert(relation.reasons.some(r => r.type === 'attacked') && relation.reasons.some(r => r.type === 'killed'));
    assert.strictEqual((await new ColdCompetitionActions(base).apply(firstEvent)).ok, false, 'replay cannot kill or award karma twice');
    assert.strictEqual((await pvpMemoryFor(1)).length, 1, 'replay cannot make another memory');
    assert.strictEqual((await Database.execute(['SELECT pk FROM characters WHERE id=3', []]))[0].pk, 1);
    const wait = state(1).stats.coldCompetition.wait;
    assert(Wait.consume(state(1), 30000, at + 100).waiting);
    assert(Wait.consumeParty(Parties.find(state(1).party.partyId), [state(1), state(2)], 30000, at + 100).waiting,
        'resting party members cannot bypass the combat interval');
    const recovery = PartyResolver.resolve({ party: Parties.find(state(1).party.partyId), members: [state(1), state(2)],
        spot: { id: 'test' }, timestamp: wait.until + 1 });
    assert.strictEqual(recovery.debug.fights, 0);
    assert(recovery.memberResults.every(r => r.result.materialize.exp === 0));
    assert.strictEqual(recovery.memberResults[0].result.patch.vitals, undefined, 'dead member remains dead until recovery');
    const revived = Resolver.resolveDeathRecovery(state(1), state(1).stats.coldPvp.recoverUntil);
    assert(revived.patch.stats.coldPvp.recoverUntil === 0);
    assert.deepStrictEqual([revived.patch.vitals.hp, revived.patch.vitals.mp], [Math.round(revived.patch.vitals.maxHp * 0.7),
        Math.min(revived.patch.vitals.maxMp, state(1).vitals.mp)], 'a cold respawn, as hot: 70% HP, MP as death left it');

    // A flagged target awards PvP, not karma, through the same SQL transaction.
    const flagged = { ...state(4), stats: { ...state(4).stats, coldPvp: { flagUntil: at + 10000 } } };
    await Life.upsertState(flagged, 'test_flag');
    const mutual = await Conflict.apply({ ...base, event: event(4, 6) });
    assert(mutual.ok && mutual.pvp, JSON.stringify(mutual));
    const pvpKiller = (await Database.execute(['SELECT pvp,pk,karma FROM characters WHERE id=6', []]))[0];
    assert.deepStrictEqual({ ...pvpKiller }, { pvp: 1, pk: 0, karma: 0 });

    await party([7, 8]);
    const rejected = await Conflict.apply({ ...base, event: event(7, 9), owner: { ...Owner,
        commitBatch: async (entries, options) => {
            await Database.execute(['UPDATE bot_background_parties SET revision=revision+1 WHERE partyId=?', ['pvp-party-7']]);
            return Owner.commitBatch(entries, options);
        } } });
    assert.strictEqual(rejected.ok, false);
    assert.strictEqual((await Database.execute(['SELECT hp FROM characters WHERE id=7', []]))[0].hp, 20);
    assert.strictEqual((await Database.execute(['SELECT pk FROM characters WHERE id=9', []]))[0].pk, 0);
    assert.strictEqual((await Repository.load(7)).relations.length, 0);
    assert.deepStrictEqual(await pvpMemoryFor(7), [], 'a rejected group transaction cannot record a fight');
    assert.strictEqual((await Conflict.apply({ ...base, event: event(10, 12), participantAllowed: id => id !== 12 })).ok, false);
    await assert.rejects(Conflict.apply({ ...base, event: event(13, 15), owner: { ...Owner,
        commitBatch: (entries, options) => {
            entries.find(e => e.proposal.result.memoryEvents.length).proposal.result.memoryEvents[0].key = '';
            return Owner.commitBatch(entries, options);
        } } }), /memory/i);
    assert.strictEqual((await Database.execute(['SELECT hp FROM characters WHERE id=13', []]))[0].hp, 20);
    assert.strictEqual((await Database.execute(['SELECT pk FROM characters WHERE id=15', []]))[0].pk, 0);
    assert.deepStrictEqual(await pvpMemoryFor(13), [], 'a rolled-back fight creates no memory');
    const contextRace = await Conflict.apply({ ...base, event: event(16, 18), owner: { ...Owner,
        commitBatch: async (entries, options) => {
            await Database.execute(['UPDATE characters SET karma=7 WHERE id=18', []]);
            return Owner.commitBatch(entries, options);
        } } });
    assert.strictEqual(contextRace.ok, false, 'political/karma context is checked against character rows at commit');
    assert.strictEqual((await Database.execute(['SELECT hp FROM characters WHERE id=16', []]))[0].hp, 20);
    assert.strictEqual((await Repository.load(16)).relations.length, 0);

    // Independent revenge uses current social memory and a real physical fight,
    // even when neither principal is pursuing the same monster.
    async function grievance(a, b) {
        return Memory.recordBatch(['attacked', 'killed', 'killed'].map((type, i) => ({
            key: `grievance:${a}:${b}:${i}`, sourceId: a, targetId: b, type, at })));
    }
    const revengeEvent = (a, b) => ({ ...event(a, b, `revenge-test:${a}:${b}`),
        action: 'revenge', revengeRoll: 0, pressure: 0, npcId: 0 });
    await grievance(21, 22);
    await party([20, 21]); await party([22, 23]);
    const revenge = await new ColdCompetitionActions(base).apply(revengeEvent(21, 22));
    assert(revenge.ok && revenge.pvp, JSON.stringify(revenge));
    assert.strictEqual(state(22).activity, 'dead', 'the avenger opens the fight, not its unsuspecting target');
    assert.strictEqual(state(21).stats.coldCompetition.action, 'revenge');
    assert.strictEqual(state(21).stats.revengeUntil, undefined, 'no revenge window: the pair meets again only at an arrival');
    assert(!(await Repository.load(22)).relations.some(r => r.reasons.some(reason => reason.type === 'mob_contested')),
        'a revenge fight must not fabricate stolen monsters');
    assert.strictEqual((await Database.execute(['SELECT pk FROM characters WHERE id=21', []]))[0].pk, 1,
        'revenge against a white character still incurs normal PK consequences');
    assert.strictEqual((await new ColdCompetitionActions(base).apply(revengeEvent(21, 22))).ok, false);

    await grievance(29, 32);
    const refused = await new ColdCompetitionActions({ ...base, pvpEnabled: () => false }).apply(revengeEvent(29, 32));
    assert.strictEqual(refused.reason, 'forecast_only');
    const initial = await Conflict.apply({ ...base, event: revengeEvent(29, 32), incrementalPvp: true });
    assert(initial.ok && initial.encounter?.reason === 'revenge', JSON.stringify(initial));
    assert.deepStrictEqual(await pvpMemoryFor(29), [], 'an ongoing encounter has no result to remember');
    assert(state(29).stats.coldPvp.flagUntil > at, 'the initiating avenger carries a flag into hot activation');
    const continued = await Conflict.apply({ ...base, now: () => at + 1000,
        event: { ...revengeEvent(29, 32), at: at + 1000 }, resume: JSON.parse(JSON.stringify(initial.encounter)), incrementalPvp: true });
    assert(continued.ok, JSON.stringify(continued));
    assert(continued.encounter?.reason === 'revenge' || !continued.encounter);
    // The fight writes one journal row, when it ends: its whole length and every step's actions.
    const PvpJournal = require('../src/PvpJournal');
    const fightRows = () => PvpJournal.drain().filter(row => row.conflictKey === 'revenge-test:29:32');
    let resumed = initial.encounter, last = continued, stepAt = at + 1000;
    while (last.encounter) {
        assert.strictEqual(fightRows().length, 0, 'a fight still going writes no journal row');
        resumed = last.encounter; stepAt += 1000;
        const t = stepAt;
        last = await Conflict.apply({ ...base, now: () => t, event: { ...revengeEvent(29, 32), at: t },
            resume: JSON.parse(JSON.stringify(resumed)), incrementalPvp: true });
        assert(last.ok && stepAt < at + 120000, JSON.stringify(last));
    }
    const [fightRow, ...extraRows] = fightRows();
    assert(fightRow && !extraRows.length, 'one journal row per fight');
    assert.strictEqual(fightRow.action, 'revenge');
    assert.strictEqual(fightRow.outcome, last.outcome);
    const completedMemory = await pvpMemoryFor(29);
    assert.strictEqual(completedMemory.length, 1);
    assert.strictEqual(completedMemory[0].meta.outcome, last.outcome.replace(/^pvp_/, ''));
    assert.strictEqual(fightRow.actions, resumed.actions + last.combat.actions);
    assert.strictEqual(fightRow.durationMs, Math.min(Math.max(resumed.stepAt, stepAt - 1000) + last.combat.durationMs,
        resumed.expiresAt) - resumed.startedAt, 'the row spans the fight from its first step to its end');

    // A real accepted cold heal commits the grievance with its HP/MP outcome.
    await party([35, 36]);
    for (const skill of healer.stats.coldCombat.skills) await Database.setSkill({ ...skill, name: skill.name || '' }, 35);
    for (const id of [35, 36]) {
        const s = state(id);
        await Life.upsertState({ ...s, vitals: { ...s.vitals, hp: id === 36 ? 350 : 1000 },
            stats: { ...s.stats, coldPvp: { lastVictimId: id === 36 ? 38 : 0, lastVictimAt: at },
                coldCombat: { ...s.stats.coldCombat, equipment: { ...s.stats.coldCombat.equipment, pAtk: 300 },
                    ...(id === 35 ? { skills: healer.stats.coldCombat.skills } : {}) } } }, 'test_aid');
    }
    const beforeAid = await Repository.load(38), beforeHelper = state(35).vitals.mp;
    await assert.rejects(Conflict.apply({ ...base, event: event(38, 35), owner: { ...Owner,
        commitBatch: (entries, options) => {
            const aid = entries.flatMap(e => e.proposal.result.memoryEvents).find(e => e.type === 'aided_opponent');
            assert(aid, 'the rejected proposal contained a real aid event');
            aid.key = '';
            return Owner.commitBatch(entries, options);
        } } }), /memory/i);
    assert.deepStrictEqual(await Repository.load(38), beforeAid, 'a rejected fight cannot leave an aid grievance');
    assert.strictEqual(state(35).vitals.mp, beforeHelper);
    const aidedFight = await Conflict.apply({ ...base, event: event(38, 35) });
    assert(aidedFight.ok && aidedFight.pvp, JSON.stringify(aidedFight));
    const aidMemory = await Repository.load(38);
    assert(aidMemory.recent.some(e => e.type === 'aided_opponent' && e.targetId === 35), JSON.stringify(aidMemory));
    assert(state(35).vitals.mp < 500, 'the cold helper really spent MP');
    assert((await pvpMemoryFor(38)).some(event => event.meta.participantIds.includes(35)), 'a confirmed healer participates');
    const savedMemory = await Repository.load(1);
    await Database.close(); Database.init();
    assert.deepStrictEqual(await Repository.load(1), savedMemory);
    assert.deepStrictEqual(await Repository.load(38), aidMemory, 'cold aid consequences survive SQLite reopen');
    assert.deepStrictEqual(await pvpMemoryFor(29), completedMemory, 'outcomes survive SQLite reopen');
    assert.strictEqual((await Database.execute(['SELECT hp FROM characters WHERE id=1', []]))[0].hp, 0);
    assert.strictEqual((await Database.execute(['SELECT pk,karma FROM characters WHERE id=3', []]))[0].karma, 240);
    console.log('Cold PvP: deterministic bounded combat, CP/MP, PK/PvP, death/recovery, atomic rollback, replay and SQLite reopen passed');
    console.log(`Cold PvP 9v9: ${fullFight.actions} actions, ${computeMs.toFixed(2)} ms calculation`);
}
main().catch(error => { console.error(error); process.exitCode = 1; }).finally(async () => {
    await Database.close(); fs.rmSync(dir, { recursive: true, force: true });
});
