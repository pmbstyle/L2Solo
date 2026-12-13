'use strict';
const assert = require('node:assert/strict');
require('../src/Global');
const Data = invoke('GameServer/DataCache');
Data.init({ validate: false });
const Policy = invoke('GameServer/Bot/Population/OpportunisticRaidPolicy');
invoke('GameServer/Bot/Population/RaidSupplyPolicy').useMarket(require('./helpers/crafterShotBoard').crafterShotMarket());
const Combat = invoke('GameServer/Bot/Population/ColdCombatProfile');
const Life = invoke('GameServer/Bot/Population/BotLifeState');
const Catalog = invoke('GameServer/RaidBoss/RaidBossSourceCatalog');
const { OpportunisticRaidDirector } = require('../src/GameServer/Bot/Population/OpportunisticRaidDirector');
const SearchWork = require('../src/GameServer/Bot/Population/RaidSearchWork');
const at = 1800000000000;
const neutral = () => ({ ready: true, disposition: 'neutral', effective: { hostility: 0 } });

function member(id, classId, level, weapon, healer = false) {
    const gear = [weapon, 40, 45, 50, ...(healer ? [432, 465] : [347, 376, 625])];
    const slot = [7, 12, 6, 9, 10, 11, 8];
    const items = gear.map((selfId, i) => ({ selfId, amount: 1, equipped: 1,
        slot: [93, 124, 178, 291].includes(selfId) ? 14 : slot[i], name: Data.items.find(t => t.selfId === selfId).template.name }));
    [114, 114, 118, 876, 876].forEach((selfId, i) => items.push({ selfId, amount: 1, equipped: 1,
        slot: i + 1, name: Data.items.find(t => t.selfId === selfId).template.name }));
    items.push({ selfId: weapon === 3 ? 1835 : 1463, amount: 2500, slot: 0, equipped: 0 });
    const s = { characterId: id, name: `adventurer_${id}`, accountName: `bot_${id}`, level, classId,
        // Keep every roster cohort funded for its kit. The no-funds case overwrites this below.
        adena: 5000000, phase: 'cold', activity: 'hunting', party: { partyId: null }, updatedAt: at,
        stats: { classId, coldCombat: { classId, skills: Combat.skillsFor({ classId, level }) } },
        inventory: Life.inventorySummaryFromItems(items) };
    const p = Combat.profileFor(s); s.vitals = { hp: p.maxHp, maxHp: p.maxHp, mp: p.maxMp, maxMp: p.maxMp };
    return s;
}

// Member 8 holds a Two-Handed Sword: a Human Warrior wears only two-handers or polearms (C4 masteries).
const party = [member(1, 32, 26, 3), member(2, 42, 29, 178, true), member(3, 29, 26, 178, true),
    member(4, 54, 31, 157), member(5, 56, 29, 93), member(6, 56, 28, 168),
    member(7, 54, 28, 156), member(8, 1, 29, 124), member(9, 56, 30, 291)];
const spot = Catalog.findById('raid:10366');

// Frozen synchronous behavior for a narrow population: scheduling preserves
// score ties and tank order. Mixed level cohorts have separate coverage below.
function legacyShortlist(pool, cooldowns, cursor) {
    const all = pool.filter(s => (cooldowns.get(s.characterId) || 0) <= at && Policy.candidateReady(s, at));
    const tanks = all.filter(s => Policy.role(s) === 'tank');
    const offset = tanks.length ? cursor % tanks.length : 0;
    const anchors = [...tanks.slice(offset), ...tanks.slice(0, offset)].slice(0, 8);
    const nearby = all.filter(s => anchors.some(t => Math.abs(t.level - s.level) <= 7));
    const power = new Map(nearby.map(s => [s.characterId, Policy.candidatePower(s)]));
    const ranked = wanted => nearby.filter(s => Policy.role(s) === wanted)
        .sort((a, b) => power.get(b.characterId) - power.get(a.characterId) || a.characterId - b.characterId);
    return { candidates: [...anchors, ...ranked('healer').slice(0, 40), ...ranked('damage').slice(0, 112)], tankCursor: offset + 8 };
}

function legacyRosters(candidates, assess) {
    const pool = candidates.filter(s => Policy.candidateReady(s, at));
    const power = new Map(pool.map(s => [s.characterId, Policy.candidatePower(s)]));
    const ranked = [...pool].sort((a, b) => power.get(b.characterId) - power.get(a.characterId) || a.characterId - b.characterId);
    const result = [], seen = new Set();
    for (const tank of pool.filter(s => Policy.role(s) === 'tank')) {
        for (const upper of [0, 3, 7]) {
            const members = [tank];
            for (const wanted of ['healer', 'healer', ...Array(6).fill('damage')]) {
                const next = ranked.find(s => Policy.role(s) === wanted && !members.includes(s)
                    && s.level >= tank.level + upper - 7 && s.level <= tank.level + upper
                    && Math.max(...members.map(m => m.level), s.level) - Math.min(...members.map(m => m.level), s.level) <= 7
                    && members.every(peer => Policy.compatible(s, peer, assess, at)));
                if (!next) break;
                members.push(next);
            }
            const key = members.map(s => s.characterId).sort((a, b) => a - b).join(':');
            if (Policy.composition(members).ready && !seen.has(key)) { result.push(members); seen.add(key); }
            if (result.length >= 8) return result;
        }
    }
    return result;
}

async function run() {
    assert(Policy.composition(party).ready, 'the proven 1 tank, 2 oracles, 6 physical DD shape includes dwarves');
    const beforeForecast = JSON.stringify(party);
    const fit = Policy.assessment(party, spot, { timestamp: at });
    assert.equal(JSON.stringify(party), beforeForecast, 'forecast preparation never consumes the real inventory or mutates real vitals');
    assert(fit.ready, JSON.stringify(fit));
    assert(fit.seconds > 100 && fit.seconds <= 720, 'forecast includes boss regeneration and add waves');
    assert(fit.shotPlans.every(p => p.required > 0 && p.required < p.stock));
    const weaker = structuredClone(party); weaker[4].level = 24;
    assert(Policy.assessment(weaker, spot, { timestamp: at }).ready,
        'the lower level boundary is a power/gear check, not the original DD +5 observation');
    const cursed = structuredClone(party); cursed[1].level = 32;
    assert.equal(Policy.assessment(cursed, spot).reason, 'raid_level', 'support above +8 is also forbidden');
    const poor = structuredClone(party); poor[5].inventory[1463].amount = 1;
    assert.equal(Policy.candidatePower(poor[5]), Policy.candidatePower(party[5]),
        'purchasable shots do not rank otherwise identical fighters');
    assert(Policy.candidateReady(poor[5], at), 'a funded fighter can replenish before the raid');
    const fundedFit = Policy.assessment(poor, spot, { timestamp: at, fundSupplies: true });
    assert(fundedFit.ready && fundedFit.supplies.some(s => s.missing > 0), JSON.stringify(fundedFit));
    const broke = structuredClone(poor); broke[5].adena = 0;
    assert.equal(Policy.assessment(broke, spot, { timestamp: at, fundSupplies: true }).reason, 'raid_consumables_funds');
    assert.equal(Policy.assessment(poor, spot, { timestamp: at }).reason, 'raid_shot_reserve');
    const wrongGrade = structuredClone(party); wrongGrade[4].inventory[1464] = { selfId: 1464, amount: 9000 };
    delete wrongGrade[4].inventory[1463];
    assert.equal(Policy.assessment(wrongGrade, spot, { timestamp: at }).reason, 'raid_shot_reserve');
    const naked = structuredClone(party); delete naked[0].inventory[347]; delete naked[0].inventory[376];
    assert.equal(Policy.assessment(naked, spot).reason, 'raid_tank_body');
    const older = structuredClone(party).map(s => ({ ...s, level: s.level + 30 }));
    const higherBoss = Catalog.all().find(s => s.avgLevel >= 53 && s.avgLevel <= 55);
    assert(!Policy.assessment(older, higherBoss).ready,
        'higher boss tiers still require the unchanged combat safety margins');
    assert(Policy.levelAllowed({ level: 78 }, 80), 'the curse gate must not permanently exclude endgame bosses above the player cap');
    assert(Policy.levelAllowed({ level: 29 }, 21));
    assert(!Policy.recruitLevelAllowed({ level: 29 }, 21), 'recruitment leaves room for a level from ordinary mobs before the pull');
    assert(Policy.recruitLevelAllowed({ level: 29 }, 22));
    const npcRows = Data.npcs;
    Data.npcs = npcRows.map(n => n.selfId === 10366 ? { ...n, stats: { ...n.stats, mAtk: 1000000 } } : n);
    try { assert.equal(Policy.assessment(party, spot, { timestamp: at }).reason, 'raid_skill_burst_survival',
        'armor and physical DPS alone cannot admit a party that dies to the boss spell'); }
    finally { Data.npcs = npcRows; }
    const unlearned = structuredClone(party); unlearned[1].stats.coldCombat.skills = [];
    assert(!Policy.composition(unlearned).ready, 'a class name alone does not provide learned healing');
    for (const change of [{ karma: 1 }, { pk: 1 }, { pkProfile: {} }, { strategy: 'pk_hunting' }]) {
        assert(!Policy.available({ ...party[3], stats: { ...party[3].stats, ...change } }, at));
    }
    const hates = (source, target) => source.id === 9 && target.id === 4
        ? { ready: true, disposition: 'hostile', effective: { hostility: 20 } } : neutral();
    assert.equal(Policy.rosters(party, hates, at).length, 0, 'hostility between two DDs, in either direction, rejects the roster');
    assert.equal(Policy.rosters(party, () => ({ ready: false }), at).length, 0, 'unloaded social state fails closed');
    assert.equal(Policy.rosters(party, neutral, at).length, 1);
    const objective = { sourceKind: 'raid', opportunisticRaid: true, raidBossTemplateId: 10366,
        sourceLevel: 23, spotId: spot.id, assessment: fit };
    assert.equal(Policy.pullAdmission(party, objective), null);
    assert.equal(Policy.pullAdmission(poor, objective), 'raid_shot_reserve', 'native activation rereads depleted stock');

    const grouped = party.map(s => ({ ...s, activity: 'grouped', spotId: spot.id, loc: spot.center }));
    const formation = { partyId: 'native_raid_test', memberIds: grouped.map(s => s.characterId), leaderId: 1,
        status: 'active', spotId: spot.id, startedAt: at, stats: { objective } };
    const Population = invoke('GameServer/Bot/Population/PopulationService');
    const mission = JSON.stringify(formation);
    Population.applyWorkerPartyRequirements(formation, { requirementRefreshedAt: at });
    assert.equal(JSON.stringify(formation), mission, 'ordinary gear replanning cannot replace or release an agreed raid expedition');
    const Calculation = invoke('GameServer/Bot/Population/PartyGoalCalculation');
    const Protocol = invoke('GameServer/Bot/Population/ColdSimulationProtocol');
    const joint = await Calculation.calculate(formation, grouped, () => { throw Error('raid forecast must not build personal wishes'); }, at);
    const payload = { ok: true, joint, sources: Calculation.sources(grouped) };
    assert(Protocol.validateEnvelope(Protocol.envelope('party_goal_result', 'raid_test_epoch', payload), 'worker').ok,
        'the real worker forecast packet must pass transport validation');
    const fundedParty = { ...formation, stats: { objective: { ...objective, fundRaidSupplies: true } } };
    const fundedJoint = await Calculation.calculate(fundedParty, poor, () => { throw Error('no personal wishes'); }, at);
    const fundedPayload = { ok: true, joint: fundedJoint, sources: Calculation.sources(poor) };
    assert(fundedJoint.raidAssessment.ready && fundedJoint.raidAssessment.supplies.some(s => s.missing > 0));
    assert(Protocol.validateEnvelope(Protocol.envelope('party_goal_result', 'raid_test_epoch', fundedPayload), 'worker').ok);
    const corruptSupply = structuredClone(fundedPayload); corruptSupply.joint.raidAssessment.supplies[0].cost = Infinity;
    assert(!Protocol.validateEnvelope(Protocol.envelope('party_goal_result', 'raid_test_epoch', corruptSupply), 'worker').ok);
    const unsafe = structuredClone(payload); unsafe.joint.raidAssessment.seconds = Infinity;
    assert(!Protocol.validateEnvelope(Protocol.envelope('party_goal_result', 'raid_test_epoch', unsafe), 'worker').ok);
    const held = invoke('GameServer/Bot/Population/BackgroundPartyResolver').resolve({ party: formation,
        members: grouped, spot, elapsedMs: 60000, timestamp: at, targetNpcId: 10366 });
    assert.equal(held.debug.reason, 'raid_wait_native_activation', JSON.stringify(held.debug));
    assert.equal(held.debug.fights, 0, 'the invisible simplified resolver never rewards these raids');
    const clanPolicy = invoke('GameServer/Clan/ClanRaidPolicy');
    const originalComposition = clanPolicy.composition;
    clanPolicy.composition = () => ({ ready: true }); // This case owns execution routing, not roster composition.
    try { for (const npcId of [12001, 12052, 12169]) {
        const epic = Catalog.findById(`raid:${npcId}`);
        const epicParty = { ...formation, spotId: epic.id, stats: { objective: {
            sourceKind: 'raid', npcId, spotId: epic.id, clanGoalKey: `epic:${npcId}`
        } } };
        const epicMembers = grouped.map(s => ({ ...s, spotId: epic.id, loc: epic.center }));
        const native = invoke('GameServer/Bot/Population/BackgroundPartyResolver').resolve({
            party: epicParty, members: epicMembers, spot: epic, elapsedMs: 60000, timestamp: at, targetNpcId: npcId
        });
        assert.equal(native.debug.reason, 'raid_wait_native_activation', 'clan epics also require native actors');
        assert.equal(native.debug.fights, 0);
        assert(native.memberResults.every(({ result }) => result.materialize.items.length === 0));
    } } finally { clanPolicy.composition = originalComposition; }
    // Main activates or dissolves it (each writes its members); the cold roster
    // steps again only at the expedition's end, its wait lived, not hunted.
    const expedition = { ...formation, stats: { objective: { ...objective, expiresAt: at + 600000 } } };
    const waiting = invoke('GameServer/Bot/Population/BackgroundPartyResolver').resolve({ party: expedition,
        members: grouped, spot, elapsedMs: 60000, timestamp: at, targetNpcId: 10366 });
    assert.equal(waiting.debug.reason, 'raid_wait_native_activation');
    assert.equal(waiting.nextResolveAt, at + 600000, 'no 10 s step while main activates the roster');
    assert(waiting.memberResults.every(({ result }) => result.nextResolveAt === at + 600000
        && result.eventWait === 'raid_wait_native_activation'));

    const Safety = invoke('GameServer/Bot/AI/BotRaidSafety'), World = invoke('GameServer/World/World');
    const actor = (id, selfId, boss = false) => ({ fetchId: () => id, fetchSelfId: () => selfId,
        fetchLevel: () => 23, fetchMaxHp: () => 1922, fetchHp: () => 1922, isDead: () => false,
        fetchIsRaidBoss: () => boss, ...(boss ? {} : { minionBossObjectId: 900 }), state: {} });
    const boss = actor(900, 10366, true), follower = actor(901, 10367), healer = actor(902, 10368);
    World.npc = { spawns: [boss, follower, healer], grid: {} };
    const owner = { backgroundRaidTactics: { bossId: 900, focusMinionId: 901 } };
    assert.equal(Safety.botClanRaidCombatPlan(owner, boss).focusMinion, healer, 'a healer preempts a sticky ordinary focus');
    const Effects = invoke('GameServer/Effects/EffectStore');
    Effects.apply(healer, { id: 100, key: 'stun', category: 'stun', type: 'debuff', duration: 30000 });
    assert.equal(Safety.botClanRaidCombatPlan(owner, boss).focusMinion, healer, 'stunning a healer must not move damage off it');
    Effects.remove(healer, 'stun');
    Effects.apply(healer, { id: 1069, key: 'sleep', category: 'sleep', type: 'debuff', duration: 30000 });
    assert.equal(Safety.botClanRaidCombatPlan(owner, boss).focusMinion, follower, 'sleep remains protected');
    Effects.remove(healer, 'sleep');

    let publications, formations = 0, selectedLevel;
    const crowd = [...party.map(s => Policy.role(s) === 'damage' ? { ...s, level: 31 } : s),
        ...Array.from({ length: 90 }, (_, i) => member(100 + i, 56, 31, 168))];
    const config = { opportunisticRaidMemberCooldownMs: 1800000, opportunisticRaidIntervalMs: 900000,
        opportunisticRaidMaxParties: 2, opportunisticRaidAliveFraction: .5 };
    const secondSpot = { ...spot, id: 'raid:10362', raidBossTemplateId: 10362, avgLevel: 24 };
    const director = new OpportunisticRaidDirector({ config, database: { execute: async () => [] },
        life: { cachedState: id => crowd.find(s => s.characterId === id),
            statesByIds: async ids => { assert(ids.length <= 16, 'main-thread normalization is paged below the native 64-owner limit');
                return crowd.filter(s => ids.includes(s.characterId)); },
            subscribePublications: listener => { publications = listener; crowd.forEach(s => listener({ characterId: s.characterId })); return () => {}; } },
        parties: { admitted: () => [], subscribeChanges: () => () => {} },
        catalog: { all: () => [spot, secondSpot], liveTemplateIds: () => new Set([10366, 10362]) },
        memory: { ensureMany: async () => {}, assess: neutral }, canWork: () => true, bossFree: () => true,
        assess: async () => fit,
        form: async (members, o) => { formations++; selectedLevel = o.sourceLevel;
            return { partyId: 'new', memberIds: members.map(s => s.characterId), stats: { objective: o } }; }
    });
    await director.start();
    await director.pulse(at); assert.equal(formations, 1, 'a compatible available roster autonomously creates one expedition');
    assert.equal(director.snapshot().search.total.formations, 1);
    assert.equal(director.rosterWindowCursor, 1, 'a completed search rotates the preferred member-level window');
    assert.equal(selectedLevel, 24, 'choose the first boss with preparation headroom, rather than the younger boss at the curse boundary');
    await director.pulse(at + 120000); assert.equal(formations, 1, 'the global cadence stops a second kill sweep');
    assert.equal(director.rosterWindowCursor, 1, 'a cadence-only tick does not consume a search-window turn');
    assert.equal(director.room(spot, [spot, secondSpot], new Set([10366]), []), false,
        'the last living boss in a band remains available to players');
    director.stop();
    publications({ characterId: 1 });

    // Searches run at their situations, never on a clock: one that formed nothing waits
    // for the pool to grow by a roster or a boss to spawn.
    const few = crowd.slice(0, 5), joined = [...few];
    let bossListener = null, publishIdle = null;
    const idle = new OpportunisticRaidDirector({ config, database: { execute: async () => [] },
        life: { cachedState: id => joined.find(s => s.characterId === id),
            statesByIds: async ids => joined.filter(s => ids.includes(s.characterId)),
            subscribePublications: fn => { publishIdle = fn; few.forEach(s => fn({ characterId: s.characterId })); return () => {}; } },
        parties: { admitted: () => [], subscribeChanges: () => () => {} },
        catalog: { all: () => [spot], liveTemplateIds: () => new Set([10366]) },
        memory: { ensureMany: async () => {}, assess: neutral }, canWork: () => true, bossFree: () => true,
        onBossChanged: listener => { bossListener = listener; return () => {}; }, bossAlive: () => true,
        assess: async () => fit, form: async () => null });
    await idle.start();
    await idle.pulse(at);
    await idle.pulse(at + 60000);
    await idle.pulse(at + 3600000);
    assert.equal(idle.snapshot().search.total.searches, 1, 'no situation, no search: the clock wakes none');
    for (const s of crowd.slice(5, 14)) { joined.push(s); publishIdle({ characterId: s.characterId }); }
    await idle.pulse(at + 3600001);
    assert.equal(idle.snapshot().search.total.searches, 2, 'a roster more of available adventurers searches again');
    bossListener(10366);
    await idle.pulse(at + 3600002);
    assert.deepEqual(idle.snapshot().search.woken, { start: 1, raid_opportunity: 1, boss_spawned: 1 });
    idle.stop();

    const rotatedCrowd = Array.from({ length: 8 }, (_, i) => party.map((s,j) => ({ ...s,
        characterId: 9000 + i * 9 + j, level: 28 }))).flat();
    const bosses = Array.from({ length: 7 }, (_, i) => ({ ...spot, id: `raid:${11000+i}`,
        raidBossTemplateId: 11000+i, avgLevel: 24 }));
    const visited = new Set(); let forecasts = 0;
    const rotating = new OpportunisticRaidDirector({ config, database: { execute: async () => [] },
        life: { cachedState: id => rotatedCrowd.find(s => s.characterId === id),
            statesByIds: async ids => rotatedCrowd.filter(s => ids.includes(s.characterId)),
            subscribePublications: fn => { rotatedCrowd.forEach(s => fn({characterId:s.characterId})); return () => {}; } },
        parties: { admitted: () => [], subscribeChanges: () => () => {} },
        catalog: { all: () => bosses, liveTemplateIds: () => new Set(bosses.map(s => s.raidBossTemplateId)) },
        memory: { ensureMany: async () => {}, assess: neutral }, canWork: () => true, bossFree: () => true,
        assess: async (_m, target) => { forecasts++; visited.add(target.raidBossTemplateId);
            return {ready:false,reason:'raid_fight_too_long'}; }
    });
    await rotating.start();
    for (let i = 0; i < 8; i++) { const prior = forecasts; rotating.wake('raid_opportunity');
        for (let slot = 0; slot < 12; slot++) await rotating.pulse(at+i*60000+slot*5000);
        assert(forecasts-prior <= 12, 'boss rotation retains the worker forecast cap'); }
    assert.equal(visited.size, bosses.length, 'later suitable bosses are not starved by restarting every queue at the first boss');
    rotating.stop();

    let released = 0;
    const stranded = new OpportunisticRaidDirector({ config,
        parties: { admitted: () => [formation], find: () => formation, createOrUpdate: async () => formation },
        life: { statesByIds: async () => grouped }, canWork: () => true,
        catalog: { findById: () => spot }, assembly: { ready: () => true },
        memory: { ensureMany: async () => {}, assess: neutral }, assess: async () => fit,
        bossFree: () => true, hot: { activate: async () => ({ ok: false, reason: 'party_no_safe_placement' }) },
        dissolve: async () => { released++; }
    });
    stranded.active = true;
    const unexpired = formation.stats.objective.expiresAt;
    formation.stats.objective.expiresAt = at + 600000;
    for (let i = 0; i < 3; i++) await stranded.maintain(at + i * 4000);
    formation.stats.objective.expiresAt = unexpired;
    assert.equal(released, 1, 'an unreachable encounter releases the adventurers after bounded native placement attempts');
    assert.equal(stranded.lastResult.reason, 'raid_boss_unreachable');
    assert(stranded.unreachableBosses.has(10366), 'a broken spawn is skipped by roster proposals until its next spawn');

    const young = [member(4000, 32, 26, 3), member(4001, 29, 26, 178, true), member(4002, 42, 26, 178, true),
        ...Array.from({ length: 6 }, (_, i) => member(4010 + i, 56, 26, 168))];
    const olderCrowd = [member(4100, 32, 36, 3),
        ...Array.from({ length: 50 }, (_, i) => member(4200 + i, i % 2 ? 29 : 42, 36, 178, true)),
        ...Array.from({ length: 140 }, (_, i) => member(4300 + i, 56, 36, 168))];
    const mixed = [...young, ...olderCrowd];
    const oldMixed = legacyShortlist(mixed, new Map(), 0);
    assert(!oldMixed.candidates.some(s => s.characterId === 4001),
        'the previous global power cutoff reproduces the observed starvation of ready young healers');
    const fairMixed = await SearchWork.run(Policy.candidateSteps(mixed, new Map(), 0, at));
    assert(young.every(s => fairMixed.candidates.some(c => c.characterId === s.characterId)),
        'a complete ready junior cohort survives the shortlist beside a larger, stronger cohort');
    assert(fairMixed.candidates.length <= 160, 'level diversity retains the existing hydration and social-work cap');
    for (const wanted of ['healer', 'damage']) {
        const retained = fairMixed.candidates.filter(s => s.level === 36 && Policy.role(s) === wanted).map(s => s.characterId);
        assert.deepEqual(retained, oldMixed.candidates.filter(s => Policy.role(s) === wanted)
            .slice(0, retained.length).map(s => s.characterId), 'power ranking and stable ties inside a level cohort are unchanged');
    }
    const mixedRosters = await SearchWork.run(Policy.rosterSteps(fairMixed.candidates, neutral, at));
    assert(mixedRosters.some(r => r.every(s => s.level === 26)), 'the planner can actually assemble the retained young cohort');
    assert(mixedRosters.some(r => r.every(s => s.level === 36)), 'young candidates do not displace the senior cohort');
    assert(!Policy.rosters(fairMixed.candidates, (source, target) => source.id === 4001 && target.id === 4010
        ? { ready: true, disposition: 'hostile', effective: { hostility: 20 } } : neutral(), at)
        .some(r => r.every(s => s.level === 26)), 'diverse shortlisting must still reject hostile junior teammates');

    const tiers = [20, 26, 35, 44, 53, 62, 71, 78];
    const spread = tiers.flatMap((level, i) => [member(5000 + i, 32, level, 3),
        ...Array.from({ length: 10 }, (_, n) => member(5100 + i * 10 + n, n % 2 ? 29 : 42, level, 178, true)),
        ...Array.from({ length: 30 }, (_, n) => member(6000 + i * 30 + n, 56, level, 168))]);
    const wideShortlist = await SearchWork.run(Policy.candidateSteps(spread, new Map(), 0, at));
    assert(wideShortlist.candidates.length <= 160);
    assert.deepEqual(wideShortlist.candidates.filter(s => Policy.role(s) === 'tank').map(s => s.level), tiers,
        'fair support and DD selection preserves the rotating tank order');
    for (const level of tiers) {
        assert(wideShortlist.candidates.filter(s => s.level === level && Policy.role(s) === 'healer').length >= 2,
            `two learned healers remain represented at level ${level}`);
        assert(wideShortlist.candidates.filter(s => s.level === level && Policy.role(s) === 'damage').length >= 6,
            `six armed DDs remain represented at level ${level}`);
    }

    const variantTanks = Array.from({ length: 8 }, (_, i) => member(8000 + i, 32, 26, 3));
    const variants = [...variantTanks, ...[26, 29, 33].flatMap((level, i) => [
        member(8100 + i * 10, 29, level, 178, true), member(8101 + i * 10, 42, level, 178, true),
        ...Array.from({ length: 6 }, (_, n) => member(8200 + i * 10 + n, 56, level, 168))])];
    for (let cursor = 0; cursor < 3; cursor++) {
        const proposals = await SearchWork.run(Policy.rosterSteps(variants, neutral, at, 8, cursor));
        assert.deepEqual(proposals.map(r => r.find(s => Policy.role(s) === 'tank').characterId), variantTanks.map(s => s.characterId),
            'the eight-proposal budget gives each tank a turn before considering another variant of the same tank');
        assert(proposals.every(r => r.filter(s => Policy.role(s) !== 'tank').every(s => s.level === [26, 29, 33][cursor])),
            'rotating the preferred level window also exposes stronger alternatives when the first window cannot win');
    }

    // A roster with many level-compatible bosses must not consume every
    // worker forecast before a different, viable roster gets one attempt.
    const budgetPool = [...crowd, ...Array.from({ length: 7 }, (_, i) => member(9001 + i, 32, 26, 3))];
    const budgetSpots = Array.from({ length: 20 }, (_, i) => ({ ...secondSpot,
        id: `raid:${50000 + i}`, raidBossTemplateId: 50000 + i }));
    function budgetSearch(acceptedTank) {
        const assessed = [], formed = [];
        const service = new OpportunisticRaidDirector({ config, database: { execute: async () => [] },
            life: { cachedState: id => budgetPool.find(s => s.characterId === id),
                statesByIds: async ids => budgetPool.filter(s => ids.includes(s.characterId)),
                subscribePublications: listener => { budgetPool.forEach(s => listener({ characterId: s.characterId })); return () => {}; } },
            parties: { admitted: () => [], subscribeChanges: () => () => {} },
            memory: { ensureMany: async () => {}, assess: neutral }, canWork: () => true, bossFree: () => true,
            catalog: { all: () => budgetSpots, liveTemplateIds: () => new Set(budgetSpots.map(s => s.raidBossTemplateId)) },
            assess: async members => { assessed.push(members[0].characterId);
                return members[0].characterId === acceptedTank ? fit : { ready: false, reason: 'raid_fight_too_long' }; },
            form: async (members, objective) => { formed.push(members[0].characterId);
                return { partyId: 'budget-test', memberIds: members.map(s => s.characterId), stats: { objective } }; }
        });
        return { service, assessed, formed };
    }
    const viableLater = budgetSearch(9001);
    await viableLater.service.start(); await viableLater.service.pulse(at);
    await viableLater.service.pulse(at + 5000); viableLater.service.stop();
    assert.deepEqual(viableLater.assessed, [1, 9001], 'give the next roster a forecast before retrying the first roster on another boss');
    assert.deepEqual(viableLater.formed, [9001], 'the later viable roster can form under the existing forecast cap');
    const rejectedBudget = budgetSearch(-1);
    await rejectedBudget.service.start();
    for (let i = 0; i < 12; i++) await rejectedBudget.service.pulse(at + i * 5000);
    rejectedBudget.service.stop();
    assert.equal(rejectedBudget.assessed.length, 12, 'fair scheduling preserves the per-search worker forecast limit');
    assert.equal(new Set(rejectedBudget.assessed.slice(0, 8)).size, 8, 'all eight proposed rosters get their first assessment');
    assert.equal(rejectedBudget.formed.length, 0);
    const counted = rejectedBudget.service.snapshot().search;
    assert.equal(counted.total.searches, 1);
    assert.equal(counted.total.rosterAttempts, 8);
    assert.equal(counted.total.rostersAssessed, 8);
    assert.equal(counted.total.forecasts, 12);
    assert.equal(counted.rejections.forecast.raid_fight_too_long, 12,
        'a refusal is counted once per actual worker forecast, not once per roster');
    assert(counted.total.hydratedBots <= 72 && counted.total.socialChecks <= 288);

    const heavyReady = budgetSearch(1);
    heavyReady.service.assess = async () => ({ ...fit, workMs: 200 });
    await heavyReady.service.start(); await heavyReady.service.pulse(at); heavyReady.service.stop();
    assert.deepEqual(heavyReady.formed, [1], 'a completed successful forecast may form even if that one forecast exceeded the CPU budget');

    const cpuLimited = budgetSearch(-1);
    cpuLimited.service.assess = async members => {
        cpuLimited.assessed.push(members[0].characterId);
        return { ready: false, reason: 'raid_fight_too_long', workMs: 60,
            reasons: ['raid_fight_too_long', 'raid_tank_survival'], unchecked: ['supplies'] };
    };
    await cpuLimited.service.start(); await cpuLimited.service.pulse(at);
    await cpuLimited.service.pulse(at + 30000);
    assert(cpuLimited.service.due && cpuLimited.service.poolAtFailure === null,
        'a search its CPU allowance cut stays due: it goes on once the allowance is full, not on pool churn');
    cpuLimited.service.stop();
    const cpuCounted = cpuLimited.service.snapshot().search;
    assert.equal(cpuLimited.assessed.length, 2, 'stop before another worker forecast once its CPU budget is spent');
    assert.equal(cpuCounted.lastSearch.status, 'forecast_cpu_budget');
    assert.equal(cpuCounted.total.forecastWorkMs, 120);
    assert.equal(cpuCounted.total.forecastFailures, 2);
    assert.equal(cpuCounted.rejections.forecast.raid_fight_too_long, 2);
    assert.equal(cpuCounted.additionalReasons.raid_tank_survival, 2);
    assert.equal(cpuCounted.unchecked.supplies, 2);

    const queued = budgetSearch(-1);
    queued.service.assess = async members => {
        queued.assessed.push(members[0].characterId);
        return { ready: false, reason: 'raid_fight_too_long', workMs: 60 };
    };
    await queued.service.start(); await queued.service.pulse(at); await queued.service.pulse(at + 30000);
    const awaiting = queued.service.deferredRosters.map(ids => ids[0]);
    assert.equal(awaiting.length, 6, 'the CPU limit preserves unforecasted combinations');
    queued.service.wake('raid_opportunity');
    await queued.service.pulse(at + 60000); await queued.service.pulse(at + 90000);
    assert(queued.assessed.slice(2).every(id => awaiting.includes(id)), 'deferred combinations get forecasts before newly sampled ones');
    assert.equal(queued.service.deferredRosters.filter(ids => awaiting.includes(ids[0])).length, 4,
        'only the two forecasted deferred rosters are retired; fresh proposals remain bounded');
    assert(queued.service.snapshot().search.lastSearch.hydratedBots <= 72);
    queued.service.stop();

    // A search carried on past its allowance with no new situation drains only its deferred
    // rosters (fresh ones wait for the next situation) and ends when that queue is empty.
    const draining = budgetSearch(-1);
    draining.service.assess = async members => {
        draining.assessed.push(members[0].characterId);
        return { ready: false, reason: 'raid_fight_too_long', workMs: 60 };
    };
    await draining.service.start(); await draining.service.pulse(at); await draining.service.pulse(at + 30000);
    const queuedFirst = draining.service.deferredRosters.map(ids => ids[0]);
    let windows = 0;
    while (draining.service.due && windows < 10) {
        await draining.service.pulse(at + ++windows * 60000);
        await draining.service.pulse(at + windows * 60000 + 30000);
    }
    assert(draining.assessed.slice(2).every(id => queuedFirst.includes(id)), 'a continuation forecasts only its deferred rosters');
    assert.equal(draining.assessed.length, 8, 'each proposed roster is forecast once, no fresh one is added');
    assert(!draining.service.due && windows === 3 && draining.service.poolAtFailure !== null,
        'the search ends with its queue: the next one waits for a situation');
    draining.service.stop();

    // A full deferred queue leaves room for just one fresh anchor per pass.
    // Rotation must advance only past tanks actually examined, or the same
    // two blocks of anchors repeatedly hide the tail of a stable tank pool.
    const tankPool = Array.from({ length: 16 }, (_, i) => member(10000 + i, 32, 28, 3));
    const sustainedPool = [...tankPool, member(10100, 42, 28, 178, true), member(10101, 29, 28, 178, true),
        ...Array.from({ length: 18 }, (_, i) => member(10200 + i, 56, 28, 168))];
    const tankForecasts = new Map();
    const sustained = new OpportunisticRaidDirector({ config,
        database: { execute: async () => [] },
        life: { cachedState: id => sustainedPool.find(s => s.characterId === id),
            statesByIds: async ids => sustainedPool.filter(s => ids.includes(s.characterId)),
            subscribePublications: listener => { sustainedPool.forEach(s => listener({ characterId: s.characterId })); return () => {}; } },
        parties: { admitted: () => [], subscribeChanges: () => () => {} },
        memory: { ensureMany: async () => {}, assess: neutral }, canWork: () => true, bossFree: () => true,
        catalog: { all: () => [spot, secondSpot], liveTemplateIds: () => new Set([spot.raidBossTemplateId, secondSpot.raidBossTemplateId]) },
        assess: async members => {
            const id = members[0].characterId;
            tankForecasts.set(id, (tankForecasts.get(id) || 0) + 1);
            return { ready: false, reason: 'raid_fight_too_long', workMs: 120 };
        }, form: async () => assert.fail('rejected forecasts must never form a party') });
    await sustained.start();
    try {
        for (let turn = 0; turn < 120; turn++) {
            sustained.wake('raid_opportunity');
            await sustained.pulse(at + turn * 60000);
            const report = sustained.snapshot().search;
            assert.equal(report.lastSearch.forecasts, 1, 'the same 120 ms CPU budget permits only one forecast per window');
            assert(report.lastSearch.rosterAttempts <= 8 && report.lastSearch.hydratedBots <= 72
                && report.lastSearch.socialChecks <= 288 && report.pendingRosters <= 7,
            'sustained coverage retains the existing per-window work and queue bounds');
        }
        assert.equal(tankForecasts.size, 16, 'every eligible tank reaches the actual forecast despite the persisted queue');
        assert(tankPool.every(s => tankForecasts.get(s.characterId) >= 2), 'all tanks keep receiving turns after first coverage');
        assert(tankPool.every(s => [...sustained.coverage.tanks.get(s.characterId).combinations.values()]
            .reduce((sum, c) => sum + c.turn, 0) >= 2), 'fresh combinations continue rotating for every tank');
    } finally { sustained.stop(); }

    const overrun = budgetSearch(-1);
    overrun.service.assess = async () => ({ ready: false, reason: 'raid_fight_too_long', workMs: 300 });
    await overrun.service.start(); await overrun.service.pulse(at);
    assert.equal(overrun.service.snapshot().search.total.forecasts, 1);
    overrun.service.wake('raid_opportunity');
    await overrun.service.pulse(at + 60000);
    assert.equal(overrun.service.snapshot().search.total.forecasts, 1, 'a CPU overrun is repaid by deferring the following window');
    assert.equal(overrun.service.snapshot().search.pacing.nextForecastAt, at + 150000,
        'the measured overrun holds the next forecast until its earned spacing');
    overrun.service.wake('raid_opportunity');
    await overrun.service.pulse(at + 120000);
    assert.equal(overrun.service.snapshot().search.total.forecasts, 1, 'a part allowance starts no search');
    await overrun.service.pulse(at + 180000);
    assert.equal(overrun.service.snapshot().search.total.forecasts, 2, 'a full allowance resumes the search still due');
    overrun.service.stop();

    const hotParty = { partyId: 'progress', status: 'hot', startedAt: at,
        stats: { objective: { sourceKind: 'raid', opportunisticRaid: true, sourceLevel: 26, expiresAt: at + 2700000 },
            hotLifecycle: { startedAt: at } } };
    let guardHp = 2000, guardsPresent = true;
    const progressBoss = { fetchId: () => 1, fetchHp: () => 17694, isDead: () => false };
    const guard = { fetchId: () => 2, fetchHp: () => guardHp, fetchMaxHp: () => 2000 };
    const hotSession = { hotBackgroundPartyId: 'progress', actor: { fetchLevel: () => 31 } };
    const abandoned = [];
    const progressing = new OpportunisticRaidDirector({ config,
        parties: { admitted: () => [hotParty] }, sessions: () => [hotSession],
        bossFor: () => progressBoss, defeated: () => null,
        raidEntities: () => [progressBoss, ...(guardsPresent ? [guard] : [])],
        lod: { promote() {} }, hot: { abandonRaid: async (_s, reason) => { abandoned.push(reason); } }
    });
    progressing.active = true;
    await progressing.maintain(at);
    guardHp = 1000;
    await progressing.maintain(at + 7 * 60000);
    await progressing.maintain(at + 9 * 60000);
    assert.equal(abandoned.length, 0, 'real damage to the guard is progress while the boss regenerates to full');
    guardsPresent = false;
    await progressing.maintain(at + 10 * 60000);
    await progressing.maintain(at + 17 * 60000);
    assert.equal(abandoned.length, 0, 'a killed guard removed from the world index is also progress');
    await progressing.maintain(at + 18 * 60000 + 1);
    assert.deepEqual(abandoned, ['raid_no_progress'], 'idle target decisions cannot keep an expedition alive');

    abandoned.length = 0;
    progressing.encounters.clear();
    await progressing.maintain(at);
    hotSession.lastSupportOutcome = { outcome: 'landed', at: at + 7 * 60000 };
    await progressing.maintain(at + 7 * 60000);
    await progressing.maintain(at + 9 * 60000);
    assert.equal(abandoned.length, 0, 'native landed preparation buffs prevent a false pre-pull timeout');
    hotSession.lastSupportOutcome = { outcome: 'failed', at: at + 14 * 60000 };
    await progressing.maintain(at + 15 * 60000 + 1);
    assert.deepEqual(abandoned, ['raid_no_progress'], 'rejected casts and regeneration do not count as progress');

    abandoned.length = 0;
    progressing.encounters.clear();
    hotSession.raidPreparationComplete = true;
    hotSession.lastSupportOutcome = null;
    await progressing.maintain(at);
    hotSession.lastSupportOutcome = { outcome: 'landed', at: at + 7 * 60000 };
    await progressing.maintain(at + 8 * 60000 + 1);
    assert.deepEqual(abandoned, ['raid_no_progress'], 'combat rebuffs cannot conceal a stalled fight');

    abandoned.length = 0;
    progressing.encounters.clear();
    hotSession.raidPreparationComplete = false;
    hotSession.lastSupportOutcome = null;
    await progressing.maintain(at);
    for (const minute of [7, 14, 21, 28, 35, 42]) {
        hotSession.lastSupportOutcome = { outcome: 'landed', at: at + minute * 60000 };
        await progressing.maintain(at + minute * 60000);
    }
    assert.deepEqual(abandoned, [], 'a fight that progresses is not cut by a clock: only its stall insurance ends it');
    await progressing.maintain(at + 45 * 60000);
    assert.deepEqual(abandoned, ['raid_admission_expired'], 'the expedition ends at its expiry');
    abandoned.length = 0;
    progressing.encounters.clear();
    await progressing.maintain(at + 46 * 60000);
    assert.deepEqual(abandoned, ['raid_admission_expired'], 'the native hot start keeps the expiry across a director restart');

    const large = [...crowd, ...Array.from({ length: 12 }, (_, i) => member(1000 + i, 32, 26, 3)),
        ...Array.from({ length: 1400 }, (_, i) => ({ ...crowd[9], characterId: 2000 + i }))];
    const cooldowns = new Map([[1003, at + 1000]]);
    const slices = [];
    let heartbeat = false;
    setImmediate(() => { heartbeat = true; });
    const shortlist = await SearchWork.run(Policy.candidateSteps(large, cooldowns, 5, at), {
        onSlice: slice => slices.push(slice)
    });
    assert(heartbeat, 'game-loop callbacks run before the large equipment scan finishes');
    assert(slices.length > 10 && slices.every(s => s.steps <= 32), 'both expensive and cheap scans have bounded portions');
    assert.deepEqual(shortlist, legacyShortlist(large, cooldowns, 5), 'same scores, cooldowns and rotating anchors as the synchronous picker');
    const rows = rosters => rosters.map(r => r.map(s => s.characterId));
    for (const relations of [neutral, (source, target) => source.id % 4 === target.id % 4
        ? { ready: true, disposition: 'hostile', effective: { hostility: 20 } } : neutral()]) {
        heartbeat = false;
        setImmediate(() => { heartbeat = true; });
        const selected = await SearchWork.run(Policy.rosterSteps(shortlist.candidates, relations, at));
        assert(heartbeat, 'relationship search yields inside the greedy member loop');
        assert.deepEqual(rows(selected), rows(legacyRosters(shortlist.candidates, relations)), 'relationship and tie decisions are unchanged');
    }

    let clock = 0, timeYields = 0;
    function* timedWork() { for (let i = 0; i < 12; i++) { clock += .75; yield; } return 'done'; }
    const timedSlices = [];
    assert.equal(await SearchWork.run(timedWork(), { now: () => clock, sliceMs: 2, maxSteps: 100,
        yieldNow: async () => { timeYields++; }, onSlice: s => timedSlices.push(s) }), 'done');
    assert(timeYields > 0 && timedSlices.filter(s => !s.done).every(s => s.steps === 3),
        'the time budget yields before the item-count limit, allowing at most one indivisible step over budget');
    let alive = true, closed = false;
    function* cancelledWork() { try { while (true) yield; } finally { closed = true; } }
    assert.equal(await SearchWork.run(cancelledWork(), { current: () => alive, now: () => 0, maxSteps: 2,
        yieldNow: async () => { alive = false; } }), null);
    assert(closed, 'cancellation closes suspended generator state');

    for (const reason of ['stop', 'reset', 'memory_reset', 'hydration_stop', 'assessment_stop']) {
        let publish, commits = 0, assessments = 0, reads = 0, interrupted = false;
        const cancelled = new OpportunisticRaidDirector({ config, database: { execute: async () => [] },
            life: { cachedState: id => crowd.find(s => s.characterId === id), statesByIds: async ids => {
                reads++;
                if (reason === 'hydration_stop') cancelled.stop();
                return crowd.filter(s => ids.includes(s.characterId));
            },
                subscribePublications: listener => { publish = listener; crowd.forEach(s => listener({ characterId: s.characterId })); return () => {}; } },
            parties: { admitted: () => [], subscribeChanges: () => () => {} },
            memory: { ensureMany: async () => { if (reason === 'memory_reset') publish({ kind: 'reset' }); }, assess: neutral },
            catalog: { all: () => [spot, secondSpot], liveTemplateIds: () => new Set([10366, 10362]) },
            canWork: () => true, bossFree: () => true,
            assess: async () => { assessments++; if (reason === 'assessment_stop') cancelled.stop(); return fit; },
            form: async () => { commits++; return null; },
            searchScheduling: { maxSteps: 2, yieldNow: async () => {
                if (!['stop', 'reset'].includes(reason) || interrupted) return;
                interrupted = true;
                if (reason === 'stop') cancelled.stop(); else publish({ kind: 'reset' });
            } }
        });
        await cancelled.start();
        await cancelled.pulse(at);
        assert.equal(commits, 0, `${reason}: a suspended proposal cannot commit after shutdown or a world reset`);
        assert.equal(cancelled.running, false);
        assert.equal(assessments, reason === 'assessment_stop' ? 1 : 0);
        if (reason === 'memory_reset') assert.equal(reads, 0, 'no hydration starts after a reset during social loading');
        if (reason === 'hydration_stop') assert.equal(reads, 1, 'shutdown stops the remaining hydration pages');
        cancelled.stop();
    }

    // 1. Plateau keystone readiness wake: at constant pool size (15 bots),
    //    idle HP/MP/position publications and unchanged town bounces wake no search,
    //    while a tank transitioning from unready (missing heavy armor) to ready wakes immediately.
    {
        const armoredTank = member(12001, 32, 26, 3);
        const nakedInv = { ...armoredTank.inventory };
        delete nakedInv[347];
        delete nakedInv[376];
        const tank = { ...armoredTank, inventory: nakedInv };
        assert.equal(Policy.available(tank, at), true, 'unarmored tank is still in the available pool');
        assert.equal(Policy.candidateReady(tank, at), false, 'unarmored tank is not yet raid-ready');
        const plateauMap = new Map([
            [tank.characterId, tank],
            [12002, member(12002, 42, 26, 178, true)],
            [12003, member(12003, 29, 26, 178, true)],
            ...Array.from({ length: 12 }, (_, i) => [12010 + i, member(12010 + i, 56, 26, 168)])
        ]);
        let publishPlateau = null, plateauFormations = 0;
        const plateau = new OpportunisticRaidDirector({
            config,
            database: { execute: async () => [] },
            life: {
                cachedState: id => plateauMap.get(id),
                statesByIds: async ids => ids.map(id => plateauMap.get(id)).filter(Boolean),
                subscribePublications: fn => {
                    publishPlateau = fn;
                    for (const s of plateauMap.values()) fn({ characterId: s.characterId });
                    return () => {};
                }
            },
            parties: { admitted: () => [], subscribeChanges: () => () => {} },
            catalog: { all: () => [spot, secondSpot], liveTemplateIds: () => new Set([10366, 10362]) },
            memory: { ensureMany: async () => {}, assess: neutral },
            canWork: () => true,
            bossFree: () => true,
            assess: async () => fit,
            form: async (members, o) => {
                plateauFormations++;
                return { partyId: 'plateau-raid', memberIds: members.map(s => s.characterId), startedAt: at, stats: { objective: o } };
            }
        });
        try {
            await plateau.start();
            await plateau.pulse(at);
            assert.equal(plateau.pool.size, 15);
            assert.equal(plateau.poolAtFailure, 15);
            assert.equal(plateau.nextCooldownWakeAt, 0);
            assert.equal(plateau.snapshot().search.total.searches, 1);
            assert.equal(plateauFormations, 0);

            // Idle HP/MP/position publications must not thrash, wake searches, or re-run candidateReady.
            const originalReady = Policy.candidateReady;
            let readyCalls = 0;
            Policy.candidateReady = (...args) => { readyCalls++; return originalReady(...args); };
            try {
                for (const [id, s] of plateauMap) {
                    plateauMap.set(id, { ...s, vitals: { ...s.vitals, hp: Math.max(1, s.vitals.hp - 10), mp: Math.max(0, s.vitals.mp - 5) }, loc: { locX: id, locY: 1, locZ: 0 } });
                    publishPlateau({ characterId: id });
                }
            } finally { Policy.candidateReady = originalReady; }
            assert.equal(readyCalls, 0, 'idle HP/MP/position publications take the fast path without calling Policy.candidateReady');
            await plateau.pulse(at + 60000);
            await plateau.pulse(at + 3600000);
            assert.equal(plateau.due, null);
            assert.equal(plateau.snapshot().search.total.searches, 1, 'idle HP/MP/position updates wake no search');

            // An already-ready healer leaving for town and returning unchanged must not wake a search.
            const healerState = plateauMap.get(12002);
            plateauMap.set(12002, { ...healerState, activity: 'shopping' });
            publishPlateau({ characterId: 12002 });
            plateauMap.set(12002, { ...healerState, activity: 'hunting' });
            publishPlateau({ characterId: 12002 });
            await plateau.pulse(at + 3600001);
            assert.equal(plateau.snapshot().search.total.searches, 1, 'unchanged town bounce of ready healer wakes no search');

            // Tank equips heavy armor at constant pool size 15 -> keystone wake fires and raid forms.
            plateauMap.set(tank.characterId, { ...armoredTank, inventory: { ...armoredTank.inventory } });
            assert.equal(Policy.candidateReady(plateauMap.get(tank.characterId), at), true);
            publishPlateau({ characterId: tank.characterId });
            assert.equal(plateau.pool.size, 15);
            assert.equal(plateau.due, 'raid_opportunity', 'tank becoming ready wakes raid_opportunity immediately');
            await plateau.pulse(at + 3600002);
            assert.equal(plateau.snapshot().search.total.searches, 2);
            assert.equal(plateauFormations, 1, 'search woken by tank readiness forms the raid');
        } finally { plateau.stop(); }
    }

    // 2. Constant-pool turnover and progression wakes (changedSinceFailure >= ROSTER).
    {
        // 2a. Pool turnover at constant pool.size = 15 (9 DDs leave, 9 new ready DDs enter).
        const turnoverMap = new Map([
            [12101, member(12101, 32, 26, 3)],
            [12102, member(12102, 42, 26, 178, true)],
            [12103, member(12103, 29, 26, 178, true)],
            ...Array.from({ length: 12 }, (_, i) => [12110 + i, member(12110 + i, 56, 26, 168)])
        ]);
        let publishTurnover = null, turnoverFormations = 0;
        const turnover = new OpportunisticRaidDirector({
            config,
            database: { execute: async () => [] },
            life: {
                cachedState: id => turnoverMap.get(id),
                statesByIds: async ids => ids.map(id => turnoverMap.get(id)).filter(Boolean),
                subscribePublications: fn => {
                    publishTurnover = fn;
                    for (const s of turnoverMap.values()) fn({ characterId: s.characterId });
                    return () => {};
                }
            },
            parties: { admitted: () => [], subscribeChanges: () => () => {} },
            catalog: { all: () => [spot, secondSpot], liveTemplateIds: () => new Set([10366, 10362]) },
            memory: { ensureMany: async () => {}, assess: neutral },
            canWork: () => true,
            bossFree: () => true,
            assess: async members => members.some(s => s.characterId >= 12150) ? fit : { ready: false, reason: 'raid_fight_too_long' },
            form: async (members, o) => {
                turnoverFormations++;
                return { partyId: 'turnover-raid', memberIds: members.map(s => s.characterId), startedAt: at, stats: { objective: o } };
            }
        });
        try {
            await turnover.start();
            let t = at;
            for (let step = 0; step < 12 && turnover.due; step++, t += 5000) await turnover.pulse(t);
            assert.equal(turnover.pool.size, 15);
            assert.equal(turnover.poolAtFailure, 15);
            assert.equal(turnover.snapshot().search.total.searches, 1);

            for (let i = 0; i < 8; i++) {
                const leavingId = 12110 + i;
                const enteringId = 12150 + i;
                turnoverMap.set(leavingId, { ...turnoverMap.get(leavingId), activity: 'shopping' });
                publishTurnover({ characterId: leavingId });
                turnoverMap.set(enteringId, member(enteringId, 56, 26, 168));
                publishTurnover({ characterId: enteringId });
            }
            assert.equal(turnover.pool.size, 15);
            assert.equal(turnover.due, null, '8 DD replacements stay below the ROSTER threshold');
            await turnover.pulse(t + 60000);
            assert.equal(turnover.snapshot().search.total.searches, 1);

            turnoverMap.set(12118, { ...turnoverMap.get(12118), activity: 'shopping' });
            publishTurnover({ characterId: 12118 });
            turnoverMap.set(12158, member(12158, 56, 26, 168));
            publishTurnover({ characterId: 12158 });
            assert.equal(turnover.pool.size, 15);
            assert.equal(turnover.due, 'raid_opportunity', '9th replacement at constant pool size wakes search');
            for (let step = 0; step < 12 && turnover.due; step++) await turnover.pulse(t + 60001 + step * 5000);
            assert.equal(turnover.snapshot().search.total.searches, 2);
            assert.equal(turnoverFormations, 1);
        } finally { turnover.stop(); }

        // 2b. Progression (level-up) of 9 existing pool members at constant pool.size = 15.
        const progMap = new Map([
            [12201, member(12201, 32, 26, 3)],
            [12202, member(12202, 42, 26, 178, true)],
            [12203, member(12203, 29, 26, 178, true)],
            ...Array.from({ length: 12 }, (_, i) => [12210 + i, member(12210 + i, 56, 26, 168)])
        ]);
        let publishProg = null, progFormations = 0;
        const prog = new OpportunisticRaidDirector({
            config,
            database: { execute: async () => [] },
            life: {
                cachedState: id => progMap.get(id),
                statesByIds: async ids => ids.map(id => progMap.get(id)).filter(Boolean),
                subscribePublications: fn => {
                    publishProg = fn;
                    for (const s of progMap.values()) fn({ characterId: s.characterId });
                    return () => {};
                }
            },
            parties: { admitted: () => [], subscribeChanges: () => () => {} },
            catalog: { all: () => [spot, secondSpot], liveTemplateIds: () => new Set([10366, 10362]) },
            memory: { ensureMany: async () => {}, assess: neutral },
            canWork: () => true,
            bossFree: () => true,
            assess: async members => members.filter(s => s.level >= 27).length >= 6 ? fit : { ready: false, reason: 'raid_fight_too_long' },
            form: async (members, o) => {
                progFormations++;
                return { partyId: 'prog-raid', memberIds: members.map(s => s.characterId), startedAt: at, stats: { objective: o } };
            }
        });
        try {
            await prog.start();
            let t = at;
            for (let step = 0; step < 12 && prog.due; step++, t += 5000) await prog.pulse(t);
            assert.equal(prog.poolAtFailure, 15);
            assert.equal(prog.snapshot().search.total.searches, 1);

            for (let i = 0; i < 8; i++) {
                const id = 12210 + i;
                progMap.set(id, { ...progMap.get(id), level: 27 });
                publishProg({ characterId: id });
            }
            assert.equal(prog.due, null);
            progMap.set(12218, { ...progMap.get(12218), level: 27 });
            publishProg({ characterId: 12218 });
            assert.equal(prog.pool.size, 15);
            assert.equal(prog.due, 'raid_opportunity', '9 members leveling up at constant pool size wakes search');
            for (let step = 0; step < 12 && prog.due; step++) await prog.pulse(t + 60000 + step * 5000);
            assert.equal(prog.snapshot().search.total.searches, 2);
            assert.equal(progFormations, 1);
        } finally { prog.stop(); }
    }

    // 3. Cooldown expiry wake: failed search arms nextCooldownWakeAt when ready pool members
    //    are on raid cooldown, wakes at expiry, and stays silent with no cooldowns.
    {
        const cdRoster = party.map((s, idx) => ({ ...structuredClone(s), characterId: 12300 + idx }));
        const cdMap = new Map(cdRoster.map(s => [s.characterId, s]));
        let cdFormations = 0;
        const cdDirector = new OpportunisticRaidDirector({
            config,
            database: { execute: async () => [] },
            life: {
                cachedState: id => cdMap.get(id),
                statesByIds: async ids => ids.map(id => cdMap.get(id)).filter(Boolean),
                subscribePublications: fn => {
                    for (const s of cdMap.values()) fn({ characterId: s.characterId });
                    return () => {};
                }
            },
            parties: { admitted: () => [], subscribeChanges: () => () => {} },
            catalog: { all: () => [spot, secondSpot], liveTemplateIds: () => new Set([10366, 10362]) },
            memory: { ensureMany: async () => {}, assess: neutral },
            canWork: () => true,
            bossFree: () => true,
            assess: async () => fit,
            form: async (members, o) => {
                cdFormations++;
                return { partyId: 'cooldown-raid', memberIds: members.map(s => s.characterId), startedAt: at, stats: { objective: o } };
            }
        });
        try {
            await cdDirector.start();
            cdDirector.remember(cdRoster.map(s => s.characterId), at);
            await cdDirector.pulse(at);
            assert.equal(cdDirector.snapshot().search.total.searches, 1);
            assert.equal(cdDirector.poolAtFailure, 9);
            assert.equal(cdDirector.nextCooldownWakeAt, at + config.opportunisticRaidMemberCooldownMs);
            assert.equal(cdFormations, 0);

            await cdDirector.pulse(at + 60000);
            await cdDirector.pulse(at + config.opportunisticRaidMemberCooldownMs - 1);
            assert.equal(cdDirector.snapshot().search.total.searches, 1, 'no search runs before cooldown expiry');

            await cdDirector.pulse(at + config.opportunisticRaidMemberCooldownMs);
            assert.equal(cdDirector.snapshot().search.total.searches, 2, 'cooldown expiry wakes search');
            assert.equal(cdFormations, 1, 'expired cooldown roster forms raid');
        } finally { cdDirector.stop(); }
    }

    // 4. Cancelled preparation recovery wired through real RaidSupplyPreparation.cancel() -> onReleased,
    //    plus boot-cleanup check that orphaned preparation cancellation during start() keeps wake reason 'start'.
    {
        const { RaidSupplyPreparation } = require('../src/GameServer/Bot/Population/RaidSupplyPreparation');
        const prepRoster = party.map((s, idx) => ({ ...structuredClone(s), characterId: 12400 + idx }));
        const prepMap = new Map(prepRoster.map(s => [s.characterId, s]));
        // Seed one orphaned preparation marker on a single member to verify start() cleanup preserves wake 'start'.
        const orphanPlan = { id: 'orphan-prep', memberIds: prepRoster.map(s => s.characterId), startedAt: at - 60000,
            expiresAt: at + 600000, objective: { sourceKind: 'raid', opportunisticRaid: true, raidBossTemplateId: 10366, sourceLevel: 23, spotId: spot.id } };
        prepMap.set(12400, { ...prepMap.get(12400), activity: 'party_wait', stats: { ...prepMap.get(12400).stats, raidSupplyPreparation: orphanPlan } });
        let prepClock = at, prepFormations = 0, requireSupplies = true, publishPrep = null;
        const prepLife = {
            cachedState: id => prepMap.get(id),
            statesByIds: async ids => ids.map(id => prepMap.get(id)).filter(Boolean),
            populationSeedStates: () => [...prepMap.values()],
            upsertState: async next => {
                prepMap.set(next.characterId, next);
                publishPrep?.({ characterId: next.characterId });
                return next;
            },
            subscribePublications: fn => {
                publishPrep = fn;
                for (const s of prepMap.values()) fn({ characterId: s.characterId });
                return () => {};
            }
        };
        const prepDirector = new OpportunisticRaidDirector({
            config,
            now: () => prepClock,
            database: { execute: async () => [] },
            life: prepLife,
            parties: { admitted: () => [], subscribeChanges: () => () => {} },
            catalog: { all: () => [spot, secondSpot], findById: id => id === secondSpot.id ? secondSpot : spot,
                liveTemplateIds: () => new Set([10366, 10362]) },
            memory: { ensureMany: async () => {}, assess: neutral },
            canWork: () => true,
            bossFree: () => true,
            assess: async members => requireSupplies
                ? { ...fit, kits: members.map(s => [s.characterId, Combat.kitEvents(s).join(':')]),
                    supplies: [{ id: 12403, selfId: 1463, target: 2600, missing: 100 }] }
                : fit,
            form: async (members, o) => {
                prepFormations++;
                return { partyId: 'post-cancel-raid', memberIds: members.map(s => s.characterId), startedAt: prepClock, stats: { objective: o } };
            }
        });
        const realPreps = new RaidSupplyPreparation({
            life: prepLife,
            coordinator: {
                fenceBot: async () => ({ ok: true, fenceToken: 1 }),
                notifyState: () => {},
                releaseFence: () => {}
            },
            memory: { ensureMany: async () => {}, assess: neutral },
            market: {
                planPurchase: (_state, _selfId, missing) => ({ units: missing, cost: missing * 10, landed: missing * 10, npcPrice: 10, town: 'Gludio', lines: [] }),
                tripFrom: () => () => 0
            },
            catalog: { findById: id => id === secondSpot.id ? secondSpot : spot },
            assess: async () => fit,
            bossFree: () => true,
            form: prepDirector.form,
            onReleased: ids => prepDirector.onPreparationReleased(ids, prepClock)
        });
        prepDirector.preparations = realPreps;
        try {
            await prepDirector.start();
            assert.equal(prepDirector.due, 'start', 'orphaned preparation cleanup during start() must not override wake reason start');
            // Clear the orphan-cleanup cooldown so the first search can reserve the supply preparation immediately.
            prepDirector.cooldowns.clear();
            await prepDirector.pulse(at);
            assert.equal(prepDirector.snapshot().search.total.preparationsStarted, 1);
            assert.equal(realPreps.plans.size, 1);
            assert.equal(prepDirector.due, null);
            assert.equal(prepDirector.poolAtFailure, null);

            // Real RaidSupplyPreparation.cancel() releases bots and invokes onReleased -> onPreparationReleased.
            const cancelAt = at + 120000;
            prepClock = cancelAt;
            requireSupplies = false;
            const [reservedPlan] = realPreps.plans.values();
            await realPreps.cancel(reservedPlan, 'raid_supplies_unavailable');
            assert.equal(realPreps.plans.size, 0);
            assert.equal(prepDirector.due, 'raid_ended', 'real RaidSupplyPreparation.cancel() wakes the director via onReleased');

            // Within interval, pulse arms pacingAt; at pacingAt search runs, sees released bots
            // on cooldown, and arms nextCooldownWakeAt so cooldown expiry forms the raid.
            await prepDirector.pulse(cancelAt);
            assert.equal(prepDirector.pacingAt, at + config.opportunisticRaidIntervalMs);
            prepClock = at + config.opportunisticRaidIntervalMs;
            await prepDirector.pulse(prepClock);
            assert.equal(prepDirector.snapshot().search.total.searches, 2);
            assert.equal(prepDirector.poolAtFailure, 9);
            assert.equal(prepDirector.nextCooldownWakeAt, cancelAt + config.opportunisticRaidMemberCooldownMs);
            assert.equal(prepFormations, 0);

            prepClock = cancelAt + config.opportunisticRaidMemberCooldownMs - 1;
            await prepDirector.pulse(prepClock);
            assert.equal(prepDirector.snapshot().search.total.searches, 2);
            prepClock = cancelAt + config.opportunisticRaidMemberCooldownMs;
            await prepDirector.pulse(prepClock);
            assert.equal(prepDirector.snapshot().search.total.searches, 3);
            assert.equal(prepFormations, 1, 'director recovers from cancelled preparation and forms once cooldown expires');
        } finally { prepDirector.stop(); }
    }

    // 5. Anti-storm guards: ready keystone transiently in town during finishSearch returning unchanged,
    //    cash oscillation with ample ready keystones, and DD de-levels must NOT wake searches.
    {
        const stormMap = new Map([
            [12501, member(12501, 32, 26, 3)],
            [12502, member(12502, 32, 26, 3)],
            [12503, member(12503, 32, 26, 3)],
            [12504, member(12504, 42, 26, 178, true)],
            [12505, member(12505, 29, 26, 178, true)],
            ...Array.from({ length: 12 }, (_, i) => [12510 + i, member(12510 + i, 56, 26, 168)])
        ]);
        // Tank 12503 starts temporarily out of cash while tanks 12501 & 12502 are ready (scarce === false).
        stormMap.set(12503, { ...stormMap.get(12503), adena: 0 });
        let publishStorm = null, hostileStorm = false;
        const storm = new OpportunisticRaidDirector({
            config,
            database: { execute: async () => [] },
            life: {
                cachedState: id => stormMap.get(id),
                statesByIds: async ids => ids.map(id => stormMap.get(id)).filter(Boolean),
                subscribePublications: fn => {
                    publishStorm = fn;
                    for (const s of stormMap.values()) fn({ characterId: s.characterId });
                    return () => {};
                }
            },
            parties: { admitted: () => [], subscribeChanges: () => () => {} },
            catalog: { all: () => [spot], liveTemplateIds: () => new Set([10366]) },
            memory: {
                ensureMany: async () => {},
                assess: () => hostileStorm ? { ready: true, disposition: 'hostile', effective: { hostility: 20 } } : neutral()
            },
            canWork: () => true,
            bossFree: () => true,
            assess: async () => ({ ready: false, reason: 'raid_fight_too_long' }),
            form: async () => assert.fail('must not form')
        });
        try {
            await storm.start();
            // First search fails 'complete' -> records all 17 bots (including tank 12502) in lastKnownMeta.
            let t = at;
            for (let step = 0; step < 12 && storm.due; step++, t += 5000) await storm.pulse(t);
            assert.equal(storm.snapshot().search.total.searches, 1);

            // Tank 12502 leaves for town BEFORE the second search runs and fails with 'no_roster'.
            const tank2 = stormMap.get(12502);
            stormMap.set(12502, { ...tank2, activity: 'shopping' });
            publishStorm({ characterId: 12502 });
            assert.equal(storm.pool.has(12502), false);
            hostileStorm = true;
            storm.wake('boss_spawned');
            t += 60000;
            await storm.pulse(t);
            assert.equal(storm.snapshot().search.total.searches, 2);
            assert.equal(storm.failureStatus, 'no_roster');

            // Tank 12502 returns from town unchanged -> metaAtFailure preserved from lastKnownMeta -> NO wake!
            stormMap.set(12502, { ...tank2, activity: 'hunting' });
            publishStorm({ characterId: 12502 });
            assert.equal(storm.due, null, 'already-ready tank returning from town after being absent at finishSearch must not cause a wake storm');

            // With 2 ready tanks (12501, 12502) at failure, tank 12503 oscillating cash only (no gear/level/class/role upgrade)
            // must not trigger a single-keystone immediate wake.
            storm.wake('boss_spawned');
            t += 60000;
            await storm.pulse(t);
            assert.equal(storm.snapshot().search.total.searches, 3);
            assert.equal(storm.keystonesAtFailure.tank, 2);
            stormMap.set(12503, { ...stormMap.get(12503), adena: 5000000 });
            publishStorm({ characterId: 12503 });
            assert.equal(storm.due, null, 'cash-only oscillation with >=2 ready tanks must not wake immediately');

            // De-leveling 9 DDs (26 -> 25) is not progression and must not wake a search.
            for (let i = 0; i < 9; i++) {
                const id = 12510 + i;
                stormMap.set(id, { ...stormMap.get(id), level: 25 });
                publishStorm({ characterId: id });
            }
            assert.equal(storm.due, null, 'de-leveling 9 DDs must not count as progression');
            assert.equal(storm.changedSinceFailure.size, 1, 'only tank 12503 readiness change counted, not the 9 de-levels');
        } finally { storm.stop(); }
    }

    // 6. Live clock freshness: when this.now() advances past lastPulseAt, publications evaluate
    //    Policy.available against the fresh clock instead of stale lastPulseAt.
    {
        const t0 = at;
        let liveClock = t0;
        const waitingBot = {
            ...member(12601, 56, 26, 168),
            stats: { ...member(12601, 56, 26, 168).stats, coldCompetition: { wait: { until: t0 + 3000 } } }
        };
        const liveMap = new Map([[12601, waitingBot]]);
        let publishLive = null;
        const fresh = new OpportunisticRaidDirector({
            config,
            now: () => liveClock,
            database: { execute: async () => [] },
            life: {
                cachedState: id => liveMap.get(id),
                statesByIds: async ids => ids.map(id => liveMap.get(id)).filter(Boolean),
                subscribePublications: fn => {
                    publishLive = fn;
                    fn({ characterId: 12601 });
                    return () => {};
                }
            },
            parties: { admitted: () => [], subscribeChanges: () => () => {} },
            catalog: { all: () => [spot], liveTemplateIds: () => new Set([10366]) },
            memory: { ensureMany: async () => {}, assess: neutral },
            canWork: () => true,
            bossFree: () => true,
            assess: async () => fit,
            form: async () => null
        });
        try {
            await fresh.start();
            await fresh.pulse(t0);
            assert.equal(fresh.pool.has(12601), false, 'bot with active wait timer is excluded at t0');
            // Advance live wall clock 5s without another pulse: wait expired at t0 + 3000.
            liveClock = t0 + 5000;
            publishLive({ characterId: 12601 });
            assert.equal(fresh.pool.has(12601), true, 'fresh this.now() admits bot whose wait expired after lastPulseAt');
        } finally { fresh.stop(); }
    }

    // 7. candidatePower() accounts for bow reuseDelay via Formulas.normalAttackMs so
    //    melee DDs outrank archers instead of ranking by raw pAtk * atkSpd.
    {
        const Shots = invoke('GameServer/Inventory/ShotStock');
        const highMember = (id, classId, level, weaponId, healer = false) => {
            const armor = [40, 45, 50, ...(healer ? [432, 465] : [347, 376, 625])];
            const armorSlots = [12, 6, 9, 10, 11, 8];
            const items = armor.map((selfId, i) => ({
                selfId, amount: 1, equipped: 1, slot: armorSlots[i],
                name: Data.items.find(t => t.selfId === selfId).template.name
            }));
            if (weaponId != null) {
                const weaponTpl = Data.items.find(t => t.selfId === weaponId);
                items.unshift({
                    selfId: weaponId, amount: 1, equipped: 1,
                    slot: weaponTpl.etc.slot, name: weaponTpl.template.name
                });
            }
            [114, 114, 118, 876, 876].forEach((selfId, i) => items.push({
                selfId, amount: 1, equipped: 1, slot: i + 1,
                name: Data.items.find(t => t.selfId === selfId).template.name
            }));
            const s = {
                characterId: id, name: `headless_char_${id}`, accountName: `headless_${id}`,
                level, classId, adena: 5000000, phase: 'cold', activity: 'hunting',
                party: { partyId: null }, updatedAt: at,
                stats: { classId, coldCombat: { classId, skills: Combat.skillsFor({ classId, level }) } },
                inventory: Life.inventorySummaryFromItems(items)
            };
            const shotPlan = Shots.planForState(s);
            if (shotPlan?.selfId) {
                s.inventory[shotPlan.selfId] = { selfId: shotPlan.selfId, amount: 2500, slot: 0, equipped: 0 };
            }
            const p = Combat.profileFor(s);
            s.vitals = { hp: p.maxHp, maxHp: p.maxHp, mp: p.maxMp, maxMp: p.maxMp };
            return s;
        };

        const melee70 = highMember(13101, 46, 70, 78);      // Great Sword (B-grade 2H)
        const weakerMelee70 = highMember(13199, 46, 70, 124); // Two-Handed Sword (D-grade 2H)
        const archer70 = highMember(13001, 9, 70, 287);     // Bow of Peril (B-grade bow)
        const archer69 = highMember(13002, 9, 69, 287);     // Bow of Peril (Lv 69)
        const weakerArcher70 = highMember(13099, 9, 70, 286); // Eminence Bow (C-grade bow)
        const unarmed70 = highMember(13198, 46, 70, null);

        assert(Policy.candidatePower(melee70) > Policy.candidatePower(archer70),
            'Lv 70 Great Sword melee DD strictly outranks Lv 70 Bow of Peril archer');
        assert(Policy.candidatePower(melee70) > Policy.candidatePower(archer69),
            'Lv 70 Great Sword melee DD strictly outranks Lv 69 Bow of Peril archer');
        assert(Policy.candidatePower(archer70) > Policy.candidatePower(weakerArcher70),
            'positive control: higher-pAtk bow still beats lower-pAtk bow');
        assert(Policy.candidatePower(melee70) > Policy.candidatePower(weakerMelee70),
            'positive control: non-bow melee ordering is preserved');
        assert.equal(Policy.candidatePower(unarmed70), 0,
            'positive control: unarmed damage candidate has zero power');

        // Put archers first with lower characterIds so only candidatePower can place melee ahead.
        const archers = Array.from({ length: 6 }, (_, i) => highMember(13001 + i, 9, i === 0 ? 70 : 69, 287));
        const melees = Array.from({ length: 6 }, (_, i) => highMember(13101 + i, 46, 70, 78));
        const tank70 = highMember(13000, 33, 70, 3);
        const healers70 = [highMember(13050, 30, 70, 178, true), highMember(13051, 43, 70, 178, true)];
        const highPool = [tank70, ...healers70, ...archers, ...melees];
        assert(highPool.every(s => Policy.candidateReady(s, at)),
            'positive control: all high-level tank, healers, archers and melee DDs are candidateReady');

        const shortlisted = await SearchWork.run(Policy.candidateSteps(highPool, new Map(), 0, at));
        const rankedDamage = shortlisted.candidates.filter(s => Policy.role(s) === 'damage').map(s => s.characterId);
        const meleeIds = melees.map(s => s.characterId);
        assert.deepEqual(rankedDamage.slice(0, 6), meleeIds,
            'candidateSteps() ranks Lv 70 Great Sword melee DDs ahead of Bow of Peril archers');

        const assembled = Policy.rosters(highPool, neutral, at, 1);
        assert.equal(assembled.length, 1);
        const pickedDamage = assembled[0].filter(s => Policy.role(s) === 'damage').map(s => s.characterId);
        assert.deepEqual(pickedDamage, meleeIds,
            'rosters() selects Lv 70 Great Sword melee DDs ahead of Bow of Peril archers');
    }

    // 8. Live queue churn recovery: lazy per-turn hydration, live replacement on transient
    //    pveEncounter churn, single-turn deferral for sole unreplaceable pveEncounter tanks,
    //    deferred-drain repair across CPU-cut windows, and fullForecast supply-batch pruning.
    {
        const syntheticMember = (id, classId, level, weapon, healer = false) => ({
            ...member(id, classId, level, weapon, healer),
            name: `headless_char_${id}`,
            accountName: `headless_${id}`
        });
        const makeDirector = (stateMap, spots, assessFn, onForm, extra = {}) => {
            let publish = null;
            const service = new OpportunisticRaidDirector({
                config,
                database: { execute: async () => [] },
                life: {
                    cachedState: id => stateMap.get(id),
                    statesByIds: async ids => ids.map(id => stateMap.get(id)).filter(Boolean),
                    subscribePublications: fn => {
                        publish = fn;
                        for (const s of stateMap.values()) fn({ characterId: s.characterId });
                        return () => {};
                    }
                },
                parties: { admitted: () => [], subscribeChanges: () => () => {} },
                catalog: { all: () => spots, liveTemplateIds: () => new Set(spots.map(s => s.raidBossTemplateId)) },
                memory: { ensureMany: async () => {}, assess: neutral },
                canWork: () => true,
                bossFree: () => true,
                assess: assessFn,
                form: onForm,
                ...extra
            });
            return { service, publish: id => publish?.({ characterId: id }) };
        };
        const pveMarker = { version: 1, key: 'mob', hp: 500, at, slices: 1 };

        // 8a. Live slot repair across 15s CPU pacing + lazy hydration.
        {
            const churnMap = new Map([
                [14001, syntheticMember(14001, 32, 26, 3)],
                [14002, syntheticMember(14002, 32, 26, 3)],
                [14003, syntheticMember(14003, 32, 26, 3)],
                [14011, syntheticMember(14011, 42, 26, 178, true)],
                [14012, syntheticMember(14012, 29, 26, 178, true)],
                [14013, syntheticMember(14013, 42, 26, 178, true)],
                [14014, syntheticMember(14014, 29, 26, 178, true)],
                ...Array.from({ length: 14 }, (_, i) => [14020 + i, syntheticMember(14020 + i, 56, 26, 168)])
            ]);
            let formedMembers = null;
            const assessedTanks = [];
            const { service, publish } = makeDirector(
                churnMap,
                [spot, secondSpot],
                async members => {
                    assessedTanks.push(members[0].characterId);
                    if (assessedTanks.length === 1) {
                        return { ready: false, reason: 'raid_tank_survival', workMs: 30 };
                    }
                    return { ...fit, workMs: 30 };
                },
                async (members, objective) => {
                    formedMembers = members;
                    return { partyId: 'churn-repaired', memberIds: members.map(s => s.characterId), startedAt: at + 15000, stats: { objective } };
                }
            );
            try {
                await service.start();
                await service.pulse(at);
                assert.equal(assessedTanks.length, 1);
                assert.equal(service.snapshot().search.total.hydratedBots, 9,
                    'lazy hydration hydrates only the evaluated 9-bot roster on the first forecast');
                assert(service.pendingSearch && service.pendingSearch.queues.length >= 2);

                const nextQueue = service.pendingSearch.queues[service.pendingSearch.cursor % service.pendingSearch.queues.length];
                const nextOriginalIds = [...nextQueue.ids];
                const nextMembers = nextOriginalIds.map(id => churnMap.get(id));
                const busyIds = [
                    nextMembers.find(s => Policy.role(s) === 'healer').characterId,
                    ...nextMembers.filter(s => Policy.role(s) === 'damage').slice(0, 2).map(s => s.characterId)
                ];
                const keptOriginalIds = nextOriginalIds.filter(id => !busyIds.includes(id));
                for (const id of busyIds) {
                    const prev = churnMap.get(id);
                    const busy = { ...prev, stats: { ...prev.stats, pveEncounter: pveMarker } };
                    churnMap.set(id, busy);
                    publish(id);
                    assert.equal(Policy.candidateReady(busy, at + 15000), false, 'positive control: pveEncounter excludes bot from candidateReady');
                    assert.equal(Policy.transientPveBlocked(busy, at + 15000), true, 'positive control: pveEncounter is detected as transient');
                }

                await service.pulse(at + 15000);
                assert(formedMembers && formedMembers.length === 9,
                    'queued roster repairs transiently busy healer and DDs from live pool instead of aborting');
                assert.equal(formedMembers[0].characterId, nextOriginalIds[0],
                    'repaired roster preserves the targeted queue anchor tank rather than skipping to another queue');
                assert(keptOriginalIds.every(id => formedMembers.some(m => m.characterId === id)),
                    'repaired roster retains all surviving non-busy members of the queued roster');
                assert(busyIds.every(id => !formedMembers.some(m => m.characterId === id)),
                    'repaired roster excludes all pveEncounter bots');
                assert(Policy.composition(formedMembers).ready,
                    'repaired roster satisfies full composition and raid buff coverage');
                const report = service.snapshot().search;
                assert.equal(report.rejections.assembly.raid_members_changed || 0, 0,
                    'transient pveEncounter churn causes zero raid_members_changed aborts when live replacements exist');
                assert(report.total.hydratedBots <= 72 && report.total.socialChecks <= 288);
            } finally { service.stop(); }
        }

        // 8b. Sole unreplaceable tank in transient pveEncounter defers once vs permanent unavailability rejecting.
        {
            const buildTwoBandMap = () => new Map([
                [14101, syntheticMember(14101, 32, 26, 3)],
                [14102, syntheticMember(14102, 42, 26, 178, true)],
                [14103, syntheticMember(14103, 29, 26, 178, true)],
                ...Array.from({ length: 6 }, (_, i) => [14110 + i, syntheticMember(14110 + i, 56, 26, 168)]),
                [14201, syntheticMember(14201, 32, 36, 3)],
                [14202, syntheticMember(14202, 42, 36, 178, true)],
                [14203, syntheticMember(14203, 29, 36, 178, true)],
                ...Array.from({ length: 6 }, (_, i) => [14210 + i, syntheticMember(14210 + i, 56, 36, 168)])
            ]);
            const lv34Spot = { ...spot, id: 'raid:54001', raidBossTemplateId: 54001, avgLevel: 34 };
            const lv34Spot2 = { ...spot, id: 'raid:54002', raidBossTemplateId: 54002, avgLevel: 34 };
            const twoBandSpots = [spot, secondSpot, lv34Spot, lv34Spot2];

            // Positive case: sole tank of the second queue transiently enters pveEncounter, then finishes before next tick.
            const transientMap = buildTwoBandMap();
            let transientFormedTank = null, firstAssessedTank = null;
            const transientRun = makeDirector(
                transientMap,
                twoBandSpots,
                async members => {
                    const tankId = members[0].characterId;
                    if (firstAssessedTank === null) firstAssessedTank = tankId;
                    if (tankId === firstAssessedTank) return { ready: false, reason: 'raid_tank_survival', workMs: 30 };
                    return { ...fit, workMs: 30 };
                },
                async (members, objective) => {
                    transientFormedTank = members[0].characterId;
                    return { partyId: 'deferred-tank-raid', memberIds: members.map(s => s.characterId), startedAt: at + 30000, stats: { objective } };
                }
            );
            try {
                await transientRun.service.start();
                await transientRun.service.pulse(at);
                const secondTankId = firstAssessedTank === 14101 ? 14201 : 14101;
                const savedTank = transientMap.get(secondTankId);
                transientMap.set(secondTankId, { ...savedTank, stats: { ...savedTank.stats, pveEncounter: pveMarker } });
                transientRun.publish(secondTankId);

                await transientRun.service.pulse(at + 15000);
                assert.equal(transientFormedTank, null);
                assert.equal(transientRun.service.snapshot().search.rejections.assembly.raid_members_changed || 0, 0,
                    'sole unreplaceable tank with transient pveEncounter defers once instead of aborting');

                transientMap.set(secondTankId, savedTank);
                transientRun.publish(secondTankId);
                await transientRun.service.pulse(at + 30000);
                assert.equal(transientFormedTank, secondTankId,
                    'deferred queue succeeds and forms once the tank finishes its transient mob fight');
                assert.equal(transientRun.service.snapshot().search.rejections.assembly.raid_members_changed || 0, 0);
            } finally { transientRun.service.stop(); }

            // Negative control: permanent unavailability (shopping, not pveEncounter) immediately rejects with raid_members_changed.
            const permMap = buildTwoBandMap();
            let permFirstTank = null, permFormed = 0;
            const permRun = makeDirector(
                permMap,
                twoBandSpots,
                async members => {
                    const tankId = members[0].characterId;
                    if (permFirstTank === null) permFirstTank = tankId;
                    if (tankId === permFirstTank) return { ready: false, reason: 'raid_tank_survival', workMs: 30 };
                    return { ...fit, workMs: 30 };
                },
                async (members, objective) => {
                    permFormed++;
                    return { partyId: 'perm-raid', memberIds: members.map(s => s.characterId), startedAt: at + 15000, stats: { objective } };
                }
            );
            try {
                await permRun.service.start();
                await permRun.service.pulse(at);
                const secondTankId = permFirstTank === 14101 ? 14201 : 14101;
                permMap.set(secondTankId, { ...permMap.get(secondTankId), activity: 'shopping' });
                permRun.publish(secondTankId);

                await permRun.service.pulse(at + 15000);
                assert.equal(permFormed, 0);
                assert.equal(permRun.service.snapshot().search.rejections.assembly.raid_members_changed, 1,
                    'negative control: permanently unavailable unreplaceable tank still rejects with raid_members_changed');
            } finally { permRun.service.stop(); }
        }

        // 8c. Deferred roster survives CPU-cut draining window when non-tank members enter pveEncounter,
        //     and empty drain closes cleanly without false raid_candidates_small.
        {
            const buildDrainMap = () => new Map([
                [14301, syntheticMember(14301, 32, 26, 3)],
                [14302, syntheticMember(14302, 32, 26, 3)],
                [14311, syntheticMember(14311, 42, 26, 178, true)],
                [14312, syntheticMember(14312, 29, 26, 178, true)],
                [14313, syntheticMember(14313, 42, 26, 178, true)],
                [14314, syntheticMember(14314, 29, 26, 178, true)],
                ...Array.from({ length: 12 }, (_, i) => [14320 + i, syntheticMember(14320 + i, 56, 26, 168)])
            ]);

            const drainMap = buildDrainMap();
            let drainFormed = null, firstTank = null;
            const drainRun = makeDirector(
                drainMap,
                [spot, secondSpot],
                async members => {
                    if (firstTank === null) firstTank = members[0].characterId;
                    if (members[0].characterId === firstTank) return { ready: false, reason: 'raid_tank_survival', workMs: 120 };
                    return { ...fit, workMs: 120 };
                },
                async (members, objective) => {
                    drainFormed = members;
                    return { partyId: 'drain-repaired', memberIds: members.map(s => s.characterId), startedAt: at + 60000, stats: { objective } };
                }
            );
            try {
                await drainRun.service.start();
                await drainRun.service.pulse(at);
                assert.equal(drainRun.service.draining, true);
                assert.equal(drainRun.service.deferredRosters.length, 1);
                const deferredIds = drainRun.service.deferredRosters[0];
                const busyDds = deferredIds.filter(id => Policy.role(drainMap.get(id)) === 'damage').slice(0, 2);
                for (const id of busyDds) {
                    const prev = drainMap.get(id);
                    drainMap.set(id, { ...prev, stats: { ...prev.stats, pveEncounter: pveMarker } });
                    drainRun.publish(id);
                }
                await drainRun.service.pulse(at + 60000);
                assert(drainFormed && drainFormed.length === 9,
                    'draining continuation repairs deferred roster whose DDs entered pveEncounter instead of aborting');
                assert.equal(drainFormed[0].characterId, deferredIds[0], 'repaired deferred roster preserves its anchor tank');
                assert(busyDds.every(id => !drainFormed.some(m => m.characterId === id)));
            } finally { drainRun.service.stop(); }

            // Positive control (no wake mid-drain): if the sole deferred tank drops out during drain, draining finishes cleanly without false raid_candidates_small.
            const emptyDrainMap = buildDrainMap();
            const emptyDrain = makeDirector(
                emptyDrainMap,
                [spot, secondSpot],
                async () => ({ ready: false, reason: 'raid_tank_survival', workMs: 120 }),
                async () => assert.fail('must not form')
            );
            try {
                await emptyDrain.service.start();
                await emptyDrain.service.pulse(at);
                assert.equal(emptyDrain.service.draining, true);
                const deferredTankId = emptyDrain.service.deferredRosters[0][0];
                const prevTank = emptyDrainMap.get(deferredTankId);
                emptyDrainMap.set(deferredTankId, { ...prevTank, stats: { ...prevTank.stats, pveEncounter: pveMarker } });
                emptyDrain.publish(deferredTankId);
                await emptyDrain.service.pulse(at + 60000);
                assert.equal(emptyDrain.service.due, null);
                assert.equal(emptyDrain.service.deferredRosters.length, 0, 'empty drain clears stale deferredRosters');
                assert.equal(emptyDrain.service.snapshot().search.lastSearch.status, 'complete');
                assert.equal(emptyDrain.service.snapshot().search.rejections.assembly.raid_candidates_small || 0, 0,
                    'empty drain must not falsely report raid_candidates_small when pool is healthy');
            } finally { emptyDrain.service.stop(); }

            // Mid-drain async wake race: wake('raid_ended') arriving during SearchWork.run on an empty drain
            // must not report no_candidates or swallow this.due; next pulse runs a fresh non-draining search.
            const midWakeMap = buildDrainMap();
            let midWakeTriggered = false, midWakeFormed = 0, midWakeSearchCount = 0;
            const midWake = makeDirector(
                midWakeMap,
                [spot, secondSpot],
                async () => {
                    midWakeSearchCount++;
                    return midWakeSearchCount === 1
                        ? { ready: false, reason: 'raid_tank_survival', workMs: 120 }
                        : { ...fit, workMs: 120 };
                },
                async (members, objective) => {
                    midWakeFormed++;
                    return { partyId: 'mid-drain-wake', memberIds: members.map(s => s.characterId), startedAt: at + 60001, stats: { objective } };
                },
                {
                    searchScheduling: {
                        maxSteps: 2,
                        yieldNow: async () => {
                            if (midWake.service.draining && !midWakeTriggered) {
                                midWakeTriggered = true;
                                midWake.service.wake('raid_ended');
                            }
                        }
                    }
                }
            );
            try {
                await midWake.service.start();
                await midWake.service.pulse(at);
                assert.equal(midWake.service.draining, true);
                const deferredTankId = midWake.service.deferredRosters[0][0];
                midWakeMap.set(deferredTankId, { ...midWakeMap.get(deferredTankId), stats: { ...midWakeMap.get(deferredTankId).stats, pveEncounter: pveMarker } });
                midWake.publish(deferredTankId);

                await midWake.service.pulse(at + 60000);
                assert.equal(midWakeTriggered, true, 'positive control: wake fired mid-SearchWork.run during drain');
                assert(midWake.service.due, 'mid-drain wake remains armed instead of being swallowed');
                assert.equal(midWake.service.draining, false);
                assert.equal(midWake.service.failureStatus, null, 'mid-drain wake does not arm no_candidates failure state');
                assert.equal(midWake.service.deferredRosters.length, 0);
                assert.equal(midWake.service.snapshot().search.rejections.assembly.raid_candidates_small || 0, 0);

                // Next pulse immediately executes the fresh non-draining search and forms with the surviving tank.
                await midWake.service.pulse(at + 60001);
                assert.equal(midWakeFormed, 1, 'fresh non-draining search runs on next pulse and forms raid');
            } finally { midWake.service.stop(); }
        }

        // 8d. targetSelection failure cursor advancement: exhausted targetSelection batches advance past
        //     all 24 evaluated bosses (preventing O(N^2) re-evaluation), while intrinsic failures retire
        //     all >24 bosses immediately, and non-targetSelection failures or refused ready formations
        //     advance by 1 boss cleanly.
        {
            const singleRosterMap = new Map(party.map((s, idx) => [14400 + idx, {
                ...structuredClone(s), characterId: 14400 + idx, name: `headless_char_${14400 + idx}`, accountName: `headless_${14400 + idx}`
            }]));
            // 30 eligible bosses (> LIMITS.targetCandidates = 24) distinguishes batch-skip from full retirement.
            const batchSpots = Array.from({ length: 30 }, (_, i) => ({
                ...secondSpot, id: `raid:${55000 + i}`, raidBossTemplateId: 55000 + i
            }));

            // Monotonic supply failure with targetSelection skips the first 24-boss batch, checks the remaining 6, then completes in 2 forecasts.
            const supplyCalls = [];
            const supplyRun = makeDirector(
                singleRosterMap,
                batchSpots,
                async (_members, _spot, _now, terms) => {
                    supplyCalls.push({ count: terms.targets.length, firstBoss: terms.targets[0].raidBossTemplateId });
                    return {
                        ready: false,
                        reason: 'raid_supplies_unavailable',
                        reasons: ['raid_supplies_unavailable'],
                        targetSelection: {
                            bossId: terms.targets[0].raidBossTemplateId,
                            considered: terms.targets.length,
                            rejected: {},
                            unknown: 0,
                            fullForecast: true,
                            seconds: 240
                        }
                    };
                },
                async () => assert.fail('must not form')
            );
            try {
                await supplyRun.service.start();
                for (let step = 0; step < 5; step++) await supplyRun.service.pulse(at + step * 5000);
                assert.deepEqual(supplyCalls, [
                    { count: 24, firstBoss: 55000 },
                    { count: 6, firstBoss: 55024 }
                ], 'monotonic supply failure skips each 24-boss screened batch instead of retrying every boss individually');
                assert.equal(supplyRun.service.due, null);
                assert.equal(supplyRun.service.snapshot().search.lastSearch.status, 'complete');
            } finally { supplyRun.service.stop(); }

            // Exhausted targetSelection batch failure (raid_healing_mana) advances across the 24-boss batch
            // to bosses 24..29 instead of re-evaluating 23 remaining bosses from the same exhausted batch.
            const exhaustedBatches = [];
            let exhaustedFormed = 0;
            const exhaustedRun = makeDirector(
                singleRosterMap,
                batchSpots,
                async (_members, _spot, _now, terms) => {
                    exhaustedBatches.push({ count: terms.targets.length, firstBoss: terms.targets[0].raidBossTemplateId });
                    if (exhaustedBatches.length === 1) {
                        return {
                            ready: false,
                            reason: 'raid_healing_mana',
                            reasons: ['raid_healing_mana'],
                            targetSelection: {
                                bossId: terms.targets[0].raidBossTemplateId,
                                considered: terms.targets.length,
                                rejected: {},
                                unknown: 0,
                                fullForecast: true,
                                seconds: 240
                            }
                        };
                    }
                    return {
                        ...fit,
                        targetSelection: {
                            bossId: terms.targets[0].raidBossTemplateId,
                            considered: terms.targets.length,
                            rejected: {},
                            unknown: 0,
                            fullForecast: true,
                            seconds: 260
                        }
                    };
                },
                async (members, objective) => {
                    exhaustedFormed++;
                    return { partyId: 'exhausted-second-batch', memberIds: members.map(s => s.characterId), startedAt: at + 5000, stats: { objective } };
                }
            );
            try {
                await exhaustedRun.service.start();
                await exhaustedRun.service.pulse(at);
                await exhaustedRun.service.pulse(at + 5000);
                assert.deepEqual(exhaustedBatches, [
                    { count: 24, firstBoss: 55000 },
                    { count: 6, firstBoss: 55024 }
                ], 'exhausted targetSelection batch advances past all 24 evaluated bosses to the next batch');
                assert.equal(exhaustedFormed, 1);
            } finally { exhaustedRun.service.stop(); }

            // Regression check: a 9-boss untankable batch completes in 1 forecast (no O(N^2) re-evaluation).
            const nineSpots = batchSpots.slice(0, 9);
            const nineCalls = [];
            const nineRun = makeDirector(
                singleRosterMap,
                nineSpots,
                async (_members, _spot, _now, terms) => {
                    nineCalls.push({ count: terms.targets.length, firstBoss: terms.targets[0].raidBossTemplateId });
                    return {
                        ready: false,
                        reason: 'raid_tank_survival',
                        reasons: ['raid_tank_survival'],
                        targetSelection: {
                            bossId: terms.targets[0].raidBossTemplateId,
                            considered: terms.targets.length,
                            rejected: {},
                            unknown: 0,
                            fullForecast: true,
                            seconds: 200
                        }
                    };
                },
                async () => assert.fail('must not form')
            );
            try {
                await nineRun.service.start();
                for (let step = 0; step < 6; step++) await nineRun.service.pulse(at + step * 5000);
                assert.deepEqual(nineCalls, [{ count: 9, firstBoss: 55000 }],
                    'a 9-boss untankable targetSelection batch runs only 1 forecast instead of retrying 8..1 remaining bosses');
                assert.equal(nineRun.service.due, null);
                assert.equal(nineRun.service.snapshot().search.lastSearch.status, 'complete');
            } finally { nineRun.service.stop(); }

            // Use exactly 24 bosses (= LIMITS.targetCandidates) for positive controls so a wrongful batch skip
            // leaves 0 remaining targets and fails instead of falling through to bosses 24..29.
            const singleBatchSpots = batchSpots.slice(0, 24);

            // Positive control 1: single-target non-targetSelection failure advances cursor by 1 (55000 -> 55001) and forms.
            const singleTargetBatches = [];
            let singleTargetFormed = 0;
            const singleTargetRun = makeDirector(
                singleRosterMap,
                singleBatchSpots,
                async (_members, _spot, _now, terms) => {
                    singleTargetBatches.push({ count: terms.targets.length, firstBoss: terms.targets[0].raidBossTemplateId });
                    if (singleTargetBatches.length === 1) {
                        return {
                            ready: false,
                            reason: 'raid_healing_mana',
                            reasons: ['raid_healing_mana']
                        };
                    }
                    return { ...fit };
                },
                async (members, objective) => {
                    singleTargetFormed++;
                    return { partyId: 'single-target-second-boss', memberIds: members.map(s => s.characterId), startedAt: at + 5000, stats: { objective } };
                }
            );
            try {
                await singleTargetRun.service.start();
                await singleTargetRun.service.pulse(at);
                await singleTargetRun.service.pulse(at + 5000);
                assert.deepEqual(singleTargetBatches, [
                    { count: 24, firstBoss: 55000 },
                    { count: 23, firstBoss: 55001 }
                ], 'positive control: single-target failure without targetSelection advances by 1 boss');
                assert.equal(singleTargetFormed, 1);
            } finally { singleTargetRun.service.stop(); }

            // Positive control 2: a ready targetSelection verdict whose formation is refused advances by 1 (55000 -> 55001).
            const refusedReadyBatches = [];
            let refusedReadyFormed = 0;
            let formAttempts = 0;
            const refusedReadyRun = makeDirector(
                singleRosterMap,
                singleBatchSpots,
                async (_members, _spot, _now, terms) => {
                    refusedReadyBatches.push({ count: terms.targets.length, firstBoss: terms.targets[0].raidBossTemplateId });
                    return {
                        ...fit,
                        targetSelection: {
                            bossId: terms.targets[0].raidBossTemplateId,
                            considered: terms.targets.length,
                            rejected: {},
                            unknown: 0,
                            fullForecast: true,
                            seconds: 180
                        }
                    };
                },
                async (members, objective) => {
                    formAttempts++;
                    if (formAttempts === 1) return null;
                    refusedReadyFormed++;
                    return { partyId: 'ready-refused-second-boss', memberIds: members.map(s => s.characterId), startedAt: at + 5000, stats: { objective } };
                }
            );
            try {
                await refusedReadyRun.service.start();
                await refusedReadyRun.service.pulse(at);
                await refusedReadyRun.service.pulse(at + 5000);
                assert.deepEqual(refusedReadyBatches, [
                    { count: 24, firstBoss: 55000 },
                    { count: 23, firstBoss: 55001 }
                ], 'positive control: refused ready targetSelection advances by 1 boss instead of skipping the batch');
                assert.equal(refusedReadyFormed, 1);
            } finally { refusedReadyRun.service.stop(); }

            // Roster-intrinsic failure (raid_tank_body) immediately retires the queue across all 30 bosses in 1 forecast.
            let intrinsicCalls = 0;
            const intrinsicRun = makeDirector(
                singleRosterMap,
                batchSpots,
                async () => {
                    intrinsicCalls++;
                    return { ready: false, reason: 'raid_tank_body', reasons: ['raid_tank_body'] };
                },
                async () => assert.fail('must not form')
            );
            try {
                await intrinsicRun.service.start();
                for (let step = 0; step < 5; step++) await intrinsicRun.service.pulse(at + step * 5000);
                assert.equal(intrinsicCalls, 1, 'roster-intrinsic raid_tank_body retires all 30 bosses in 1 forecast');
                assert.equal(intrinsicRun.service.due, null);
                assert.equal(intrinsicRun.service.snapshot().search.lastSearch.status, 'complete');
            } finally { intrinsicRun.service.stop(); }
        }

        // 8e. Already-validated queue repair on turn 2+ and accurate raid_social_conflict attribution.
        {
            const buildValidatedMap = () => new Map([
                [14501, syntheticMember(14501, 32, 26, 3)],
                [14502, syntheticMember(14502, 42, 26, 178, true)],
                [14503, syntheticMember(14503, 29, 26, 178, true)],
                ...Array.from({ length: 7 }, (_, i) => [14510 + i, syntheticMember(14510 + i, 56, 26, 168)])
            ]);
            const vMap = buildValidatedMap();
            let vCalls = 0, vFormed = null;
            const vRun = makeDirector(
                vMap,
                [spot, secondSpot],
                async () => {
                    vCalls++;
                    return vCalls === 1 ? { ready: false, reason: 'raid_healing_mana', workMs: 20 } : { ...fit, workMs: 20 };
                },
                async (members, objective) => {
                    vFormed = members;
                    return { partyId: 'validated-repaired', memberIds: members.map(s => s.characterId), startedAt: at + 10000, stats: { objective } };
                }
            );
            try {
                await vRun.service.start();
                await vRun.service.pulse(at);
                assert.equal(vCalls, 1);
                assert.equal(vRun.service.pendingSearch.queues[0].validated, true);
                const droppedDd = vRun.service.pendingSearch.queues[0].ids.find(id => Policy.role(vMap.get(id)) === 'damage');
                vMap.set(droppedDd, { ...vMap.get(droppedDd), stats: { ...vMap.get(droppedDd).stats, pveEncounter: pveMarker } });
                vRun.publish(droppedDd);

                await vRun.service.pulse(at + 10000);
                assert(vFormed && vFormed.length === 9, 'already-validated queue repairs missing DD on turn 2 and forms');
                assert(!vFormed.some(m => m.characterId === droppedDd));
                const vReport = vRun.service.snapshot().search;
                assert.equal(vReport.rejections.assembly.raid_members_changed || 0, 0);
                assert(vReport.lastSearch.socialChecks > 36 && vReport.lastSearch.socialChecks <= 288,
                    'validated-queue repair counts its base and replacement social checks within LIMITS.socialChecks');
            } finally { vRun.service.stop(); }

            // Social budget cap check: when socialChecks is already at LIMITS.socialChecks (288), validated repair stops without exceeding 288.
            const budgetMap = buildValidatedMap();
            let budgetCalls = 0;
            const budgetSocialRun = makeDirector(
                budgetMap,
                [spot, secondSpot],
                async () => {
                    budgetCalls++;
                    return { ready: false, reason: 'raid_healing_mana', workMs: 20 };
                },
                async () => assert.fail('must not form when social budget is exhausted')
            );
            try {
                await budgetSocialRun.service.start();
                await budgetSocialRun.service.pulse(at);
                assert.equal(budgetCalls, 1);
                budgetSocialRun.service.searchCounters.add('socialChecks', 288 - budgetSocialRun.service.searchCounters.last.socialChecks);
                const droppedDd = budgetSocialRun.service.pendingSearch.queues[0].ids.find(id => Policy.role(budgetMap.get(id)) === 'damage');
                budgetMap.set(droppedDd, { ...budgetMap.get(droppedDd), stats: { ...budgetMap.get(droppedDd).stats, pveEncounter: pveMarker } });
                budgetSocialRun.publish(droppedDd);
                await budgetSocialRun.service.pulse(at + 10000);
                assert.equal(budgetCalls, 1, 'exhausted socialChecks budget blocks validated-queue repair before forecasting');
                assert.equal(budgetSocialRun.service.snapshot().search.lastSearch.socialChecks, 288,
                    'LIMITS.socialChecks (288) is strictly enforced on validated-queue repair');
            } finally { budgetSocialRun.service.stop(); }

            // Negative control: if the only replacement DD is hostile once hydrated, records raid_social_conflict (not raid_members_changed).
            const hMap = buildValidatedMap();
            let hCalls = 0, hostileIds = new Set();
            const hRun = makeDirector(
                hMap,
                [spot, secondSpot],
                async () => {
                    hCalls++;
                    return { ready: false, reason: 'raid_healing_mana', workMs: 20 };
                },
                async () => assert.fail('hostile replacement must not form'),
                {
                    memory: {
                        ensureMany: async ids => { for (const id of ids) hostileIds.add(Number(id)); },
                        assess: (src, dst) => {
                            if (!hostileIds.has(src.id) || !hostileIds.has(dst.id)) return { ready: false };
                            if (src.id === 14516 || dst.id === 14516) {
                                return { ready: true, disposition: 'hostile', effective: { hostility: 25 } };
                            }
                            return neutral();
                        }
                    }
                }
            );
            try {
                await hRun.service.start();
                await hRun.service.pulse(at);
                assert.equal(hCalls, 1);
                const queueIds = hRun.service.pendingSearch.queues[0].ids;
                assert(!queueIds.includes(14516), 'positive control: 14516 is the unhydrated spare DD');
                const droppedDd = queueIds.find(id => Policy.role(hMap.get(id)) === 'damage');
                hMap.set(droppedDd, { ...hMap.get(droppedDd), stats: { ...hMap.get(droppedDd).stats, pveEncounter: pveMarker } });
                hRun.publish(droppedDd);

                await hRun.service.pulse(at + 10000);
                assert.equal(hCalls, 1, 'hostile replacement does not invoke worker forecast');
                assert.equal(hRun.service.snapshot().search.rejections.assembly.raid_social_conflict, 1,
                    'social incompatibility on validated-queue repair is attributed to raid_social_conflict');
                assert.equal(hRun.service.snapshot().search.rejections.assembly.raid_members_changed || 0, 0);
            } finally { hRun.service.stop(); }
        }

        // 8f. Duplicate-queue collapse prevention + deferredOnce retirement when sole tank stays in pveEncounter.
        {
            const dupMap = new Map([
                [14601, syntheticMember(14601, 32, 26, 3)],
                [14602, syntheticMember(14602, 32, 26, 3)],
                [14603, syntheticMember(14603, 32, 26, 3)],
                [14611, syntheticMember(14611, 42, 26, 178, true)],
                [14612, syntheticMember(14612, 29, 26, 178, true)],
                ...Array.from({ length: 6 }, (_, i) => [14620 + i, syntheticMember(14620 + i, 56, 26, 168)])
            ]);
            const dupAssessed = [];
            const dupRun = makeDirector(
                dupMap,
                [spot, secondSpot],
                async members => {
                    dupAssessed.push(members[0].characterId);
                    return { ready: false, reason: 'raid_tank_survival', workMs: 30 };
                },
                async () => assert.fail('must not form')
            );
            try {
                await dupRun.service.start();
                await dupRun.service.pulse(at);
                assert.equal(dupAssessed.length, 1);
                const q1 = dupRun.service.pendingSearch.queues[1];
                const q2 = dupRun.service.pendingSearch.queues[2];
                const q1Tank = q1.ids[0];
                const q2Tank = q2.ids[0];
                assert.notEqual(q1Tank, q2Tank);

                // Put q1's tank into transient pveEncounter: q1 must NOT collapse into q2's exact roster.
                dupMap.set(q1Tank, { ...dupMap.get(q1Tank), stats: { ...dupMap.get(q1Tank).stats, pveEncounter: pveMarker } });
                dupRun.publish(q1Tank);

                await dupRun.service.pulse(at + 15000);
                assert.deepEqual(dupAssessed.slice(1), [q2Tank], 'q1 defers instead of collapsing into active q2');
                assert.equal(q1.deferredOnce, true);
                assert.equal(dupRun.service.deferredRosters.filter(r => r[0] === q1Tank).length, 1,
                    'q1 remains uniquely tracked in deferredRosters while q2 retires cleanly');
                assert.equal(dupRun.service.deferredRosters.filter(r => r[0] === q2Tank).length, 0);

                // Keep q1's tank in pveEncounter through its retry turn -> retires cleanly with raid_members_changed.
                await dupRun.service.pulse(at + 30000);
                await dupRun.service.pulse(at + 45000);
                assert.equal(dupRun.service.snapshot().search.rejections.assembly.raid_members_changed, 1,
                    'persisting pveEncounter retires deferredOnce queue cleanly on retry without double-assessing q2');
            } finally { dupRun.service.stop(); }
        }

        // 8g. Buff-bearing healer preservation behind non-buff healers + hydratedBots <= 72 cap enforcement.
        {
            const makeHealOnly = (id, level) => {
                const s = syntheticMember(id, 30, level, 178, true);
                // Keep only pure healing skills (no Might/Shield) to test buff-aware healer shortlisting.
                const healOnly = s.stats.coldCombat.skills.filter(sk => ![1068, 1040, 1007, 1006, 1240, 1242].includes(Number(sk.selfId)));
                s.stats.coldCombat.skills = healOnly.filter(sk => {
                    const sem = invoke('GameServer/Skills/C4SkillRules').resolveCached(sk);
                    return sem.effectType !== 'buff';
                });
                return s;
            };
            const tank = syntheticMember(14700, 32, 26, 3);
            const nonBuffKeptHealer = makeHealOnly(14701, 26);
            const highNonBuffHealers = Array.from({ length: 12 }, (_, i) => makeHealOnly(14710 + i, 33));
            const lowBuffHealer = syntheticMember(14730, 42, 26, 178, true);
            const dds = Array.from({ length: 6 }, (_, i) => syntheticMember(14740 + i, 56, 26, 168));
            assert.equal(Policy.composition([tank, nonBuffKeptHealer, highNonBuffHealers[0], ...dds]).ready, false,
                'positive control: non-buff healers alone fail composition raid-buff coverage');
            assert.equal(Policy.composition([tank, nonBuffKeptHealer, lowBuffHealer, ...dds]).ready, true,
                'positive control: buff-bearing healer completes composition raid-buff coverage');

            const selected = Policy.selectReplacements(
                [tank, nonBuffKeptHealer, ...dds],
                { healer: [...highNonBuffHealers, lowBuffHealer] }
            );
            assert(selected && selected.some(m => m.characterId === lowBuffHealer.characterId),
                'selectReplacements retains buff-bearing healer even behind 12 higher-level non-buff healers');

            // Clan-aura-only Overlord in kept must not prevent shortlistHealers from retaining a party-buff healer
            // when a clanless DD replacement joins.
            const overlordKept = { ...syntheticMember(14702, 51, 40, 178, true), clanId: 77 };
            overlordKept.stats = {
                ...overlordKept.stats,
                coldCombat: {
                    ...overlordKept.stats.coldCombat,
                    // Strip party/friendly Might & Shield, leaving only Overlord clan-aura buffs (1003/1005) and heals.
                    skills: overlordKept.stats.coldCombat.skills.filter(sk => ![1007, 1009, 1010].includes(Number(sk.selfId)))
                }
            };
            const clanTank = { ...syntheticMember(14703, 32, 40, 3), clanId: 77 };
            const clanDds = Array.from({ length: 5 }, (_, i) => ({ ...syntheticMember(14750 + i, 56, 40, 168), clanId: 77 }));
            const clanlessDd = syntheticMember(14759, 56, 40, 168);
            const highNonBuff40 = Array.from({ length: 12 }, (_, i) => makeHealOnly(14760 + i, 44));
            const partyBuff40 = syntheticMember(14780, 42, 40, 178, true);
            assert.equal(Policy.composition([clanTank, overlordKept, highNonBuff40[0], ...clanDds, clanlessDd]).ready, false,
                'positive control: clan-aura-only Overlord cannot buff a clanless DD');
            assert.equal(Policy.composition([clanTank, overlordKept, partyBuff40, ...clanDds, clanlessDd]).ready, true,
                'positive control: party-buff healer covers the clanless DD');
            const selectedWithOverlord = Policy.selectReplacements(
                [clanTank, overlordKept, ...clanDds],
                { healer: [...highNonBuff40, partyBuff40], damage: [clanlessDd] }
            );
            assert(selectedWithOverlord && selectedWithOverlord.some(m => m.characterId === partyBuff40.characterId),
                'clan-aura-only Overlord in kept still allows party-buff healer retention for clanless replacements');

            // Verify hydratedBots cap (72) holds during repairRoster via hydratedOnly fallback.
            const capMap = new Map([
                [14801, syntheticMember(14801, 32, 26, 3)],
                [14802, syntheticMember(14802, 42, 26, 178, true)],
                [14803, syntheticMember(14803, 29, 26, 178, true)],
                ...Array.from({ length: 8 }, (_, i) => [14810 + i, syntheticMember(14810 + i, 56, 26, 168)])
            ]);
            let capCalls = 0, capFormed = null;
            const capRun = makeDirector(
                capMap,
                [spot, secondSpot],
                async () => {
                    capCalls++;
                    return capCalls === 1 ? { ready: false, reason: 'raid_healing_mana', workMs: 20 } : { ...fit, workMs: 20 };
                },
                async (members, objective) => {
                    capFormed = members;
                    return { partyId: 'cap-repaired', memberIds: members.map(s => s.characterId), startedAt: at + 10000, stats: { objective } };
                }
            );
            try {
                await capRun.service.start();
                await capRun.service.pulse(at);
                assert.equal(capCalls, 1);
                const queueIds = capRun.service.pendingSearch.queues[0].ids;
                const spares = [14810, 14811, 14812, 14813, 14814, 14815, 14816, 14817].filter(id => !queueIds.includes(id));
                assert.equal(spares.length, 2);
                // Mark one spare already hydrated and fill search.hydrated to exactly 72 so zero new hydrations are allowed.
                capRun.service.pendingSearch.hydrated.add(spares[1]);
                for (let pad = 90000; capRun.service.pendingSearch.hydrated.size < 72; pad++) {
                    capRun.service.pendingSearch.hydrated.add(pad);
                }
                const droppedDd = queueIds.find(id => Policy.role(capMap.get(id)) === 'damage');
                capMap.set(droppedDd, { ...capMap.get(droppedDd), stats: { ...capMap.get(droppedDd).stats, pveEncounter: pveMarker } });
                capRun.publish(droppedDd);

                await capRun.service.pulse(at + 10000);
                assert(capFormed && capFormed.some(m => m.characterId === spares[1]),
                    'repairRoster reuses already-hydrated replacement when hydratedBots is at LIMITS.hydratedBots (72)');
                assert(!capFormed.some(m => m.characterId === spares[0]),
                    'repairRoster does not hydrate beyond LIMITS.hydratedBots');
                assert.equal(capRun.service.snapshot().search.total.hydratedBots, 9,
                    'zero additional DB hydrations occurred while at the 72-bot cap');
            } finally { capRun.service.stop(); }
        }
    }
    console.log('Opportunistic raid recruitment, admission, native combat boundary and healer priority checks passed');
}
run().catch(e => { console.error(e); process.exitCode = 1; });
