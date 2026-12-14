const assert = require('assert');
const fs = require('fs'), os = require('os'), path = require('path');
const Policy = require('../src/GameServer/Clan/ClanSocialPolicy');
const View = require('../src/GameServer/Clan/ClanSocialView');
const Interaction = require('../src/GameServer/Social/InteractionMemory');
const Personal = require('../src/GameServer/Social/InteractionMemoryPolicy');
const Competition = require('../src/GameServer/Social/ResourceCompetitionPolicy');
const { attach } = require('../src/GameServer/Clan/ClanSocialEvidence');
const at = Date.now() - 5 * Policy.DAY;
const event = (n, source = 3, target = 2, type = 'attacked', time = at + n * Policy.HOUR * 2, responsibility = 'aggression') => Personal.event(attach({
    key: `clan-test:${n}:${source}:${target}:${type}`, sourceId: source, targetId: target, type, at: time
}, { clanId: source <= 2 ? 10 : 20 }, { clanId: target <= 2 ? 10 : 20 }, `episode:${n}`, responsibility, true));
let s = Policy.empty(20);
s = Policy.apply(s, event(0), at);
assert.strictEqual(s.relations.filter(r => r.kind === 'clan').length, 0, 'one offender does not condemn the clan');
const once = JSON.stringify(s);
assert.strictEqual(JSON.stringify(Policy.apply(s, event(0), at)), once, 'replay is idempotent');
assert.strictEqual(JSON.stringify(Policy.apply(s, event(1, 3, 2, 'attacked', at, 'defense'), at)), once, 'self defense does not create collective guilt');
assert.strictEqual(JSON.stringify(Policy.apply(s, event(1, 3, 2, 'attacked', at, 'unknown'), at)), once, 'unknown responsibility is not inferred');
for (let i = 1; i < 5; i++) s = Policy.apply(s, event(i), at + i * 2 * Policy.HOUR);
assert(!s.relations.some(r => r.kind === 'clan'), 'one repeated troublemaker remains personally responsible');
s = Policy.apply(s, event(5, 4, 1), at + 10 * Policy.HOUR);
assert(s.relations.some(r => r.kind === 'clan' && r.targetId === 10), 'independent offenders and encounters support collective responsibility');
const outside = Policy.relation(s.relations.find(r => r.kind === 'character' && r.targetId === 2), at + 10 * Policy.HOUR);
assert(Policy.relation(outside, at + 60 * Policy.DAY).hostility < outside.hostility, 'old grievances decay');
{
    // Clan feelings halve by each event's own half-life; discipline scores halve every seven days.
    const t = 2000000000000, DAY = Policy.DAY;
    const row = { at: t, halfLife: 3 * DAY, trust: 8, hostility: 6, fear: 4, familiarity: 2 };
    const feelings = (time) => { const r = Policy.relation(row, time); return [r.trust, r.hostility, r.fear, r.familiarity]; };
    assert.deepStrictEqual(feelings(t - DAY), [8, 6, 4, 2], 'a read before the relation time does not grow it');
    assert.deepStrictEqual(feelings(t + 3 * DAY), [4, 3, 2, 1]);
    assert.deepStrictEqual(feelings(t + 5 * DAY), [2.5198420997897464, 1.8898815748423097, 1.2599210498948732, 0.6299605249474366]);
    const concern = { stage: 'concern', score: 8, at: t, stageAt: t, lastOffenseAt: t };
    const later = Policy.discipline(concern, 0, t + 10 * DAY);
    assert.deepStrictEqual([later.score, later.stage], [2.971988578273897, 'clear']);
    assert.strictEqual(Policy.discipline(concern, 0, t - DAY).score, 8);
}
let group = Policy.empty(20);
for (let id = 3; id < 12; id++) group = Policy.apply(group, event(0, id), at);
assert.strictEqual(group.relations.find(r => r.kind === 'character').hostility, 6, 'nine witnesses are one episode');
const rescued = event(12, 3, 2, 'resurrected', at + Policy.DAY, 'cooperation');
let positive = Policy.apply(Policy.empty(20), rescued, rescued.at);
assert(positive.relations[0].trust > 0);
for (let i = 0; i < 100; i++) positive = Policy.apply(positive, { ...rescued, key: `gift:${i}`, clan: { ...rescued.clan, episode: `gift:${i}` } }, rescued.at);
assert(positive.relations[0].trust <= 6, 'repeated cheap positives cannot wash reputation');

const main = new Interaction(), worker = new Interaction();
for (const memory of [main, worker]) {
    memory.clanSocial = new View(); memory.accept(Personal.empty(3));
    memory.clanSocial.acceptMemberships([{ id: 3, clanId: 20 }, { id: 2, clanId: 10 }], 1);
    memory.clanSocial.accept(JSON.parse(JSON.stringify(s)));
}
const mainRelation = main.assess({ id: 3 }, { id: 2 }, {}, at + Policy.DAY);
assert.deepStrictEqual(mainRelation, worker.assess({ id: 3 }, { id: 2 }, {}, at + Policy.DAY), 'hot and cold read the same shared projection');
assert(mainRelation.effective.hostility > 0 && mainRelation.personal === null);
const persona = { traits: { assertiveness: 0.7, caution: 0.2, empathy: 0.2, resilience: 0.2 } };
assert(Competition.escalationChance(persona, mainRelation) > Competition.escalationChance(persona, { ready: true, personal: null }));
const probation = { ...mainRelation, clanSocial: { ...mainRelation.clanSocial, selfDiscipline: { stage: 'probation' } } };
assert(Competition.escalationChance(persona, probation) < Competition.escalationChance(persona, mainRelation), 'probation changes the member\'s actual escalation decision');
const cappedTrust = positive.relations[0].trust;
const later = rescued.at + Policy.HOUR;
for (let i = 0; i < 10; i++) positive = Policy.apply(positive, { ...rescued, at: later, key: `later-help:${i}`,
    clan: { ...rescued.clan, episode: `later-help:${i}` } }, later);
assert(Math.abs(positive.relations[0].trust - cappedTrust * 0.5 ** (Policy.HOUR / (7 * Policy.DAY))) < 1e-9,
    'rate-limited events cannot apply decay repeatedly to an old timestamp');
assert.strictEqual(main.clanSocial.accept({ ...s, revision: s.revision - 1 }), false);
main.clanSocial.acceptMemberships([{ id: 3, clanId: 20 }, { id: 2, clanId: 30 }], 2);
assert.strictEqual(main.assess({ id: 3 }, { id: 2 }, {}, at + Policy.DAY).clanSocial.collective, null, 'old clan guilt does not transfer to a new clan');
assert(main.assess({ id: 3 }, { id: 2 }, {}, at + Policy.DAY).clanSocial.individual, 'personal reputation follows the offender');

{
    const WarPolicy = require('../src/GameServer/Clan/ClanWarPolicy');
    const base = at + 2 * Policy.DAY;
    const clanEvent = ({ key, source, sourceClan, target, targetClan, type, time, episode, responsibility = 'aggression', significant = true }) =>
        Personal.event(attach({ key, sourceId: source, targetId: target, type, at: time },
            { clanId: sourceClan }, { clanId: targetClan }, episode, responsibility, significant));

    // Separate harm/help evidence windows: peaceful party hunts cannot evict 3-day harm episodes.
    let mixed = Policy.empty(20);
    mixed = Policy.apply(mixed, clanEvent({
        key: 'ev-harm-1', source: 3, sourceClan: 20, target: 101, targetClan: 10,
        type: 'attacked', time: base, episode: 'harm-ep-1'
    }), base);
    for (let i = 0; i < 12; i++) {
        const t = base + (i + 1) * 60000;
        mixed = Policy.apply(mixed, clanEvent({
            key: `ev-help-char-${i}`, source: 3, sourceClan: 20, target: 101, targetClan: 10,
            type: 'hunted_together', time: t, episode: `help-char-ep-${i}`, responsibility: 'cooperation', significant: false
        }), t);
    }
    const offender1 = mixed.relations.find(r => r.kind === 'character' && r.targetId === 101);
    assert.strictEqual(offender1.evidence.filter(e => e.category === 'harm').length, 1, 'harm evidence survives peaceful party hunt churn');
    assert.strictEqual(offender1.evidence.filter(e => e.category === 'help').length, 8, 'help evidence bucket is bounded at 8 independently of harm');
    // Positive control: collective attribution still triggers once a second offender from clan 10 attacks.
    const t2 = base + 20 * 60000;
    mixed = Policy.apply(mixed, clanEvent({
        key: 'ev-harm-2', source: 3, sourceClan: 20, target: 102, targetClan: 10,
        type: 'killed', time: t2, episode: 'harm-ep-2'
    }), t2);
    assert(mixed.relations.some(r => r.kind === 'clan' && r.targetId === 10),
        'preserved character harm evidence still triggers collective clan attribution');

    // Clan-level war grievance survives 12 peaceful mixed-clan hunts across multiple days.
    let warSnap = Policy.empty(20);
    for (let ep = 0; ep < 8; ep++) {
        const day = Math.floor(ep / 3);
        const t = base + day * Policy.DAY + (ep % 3) * 2 * Policy.HOUR;
        const offender = 201 + (ep % 3);
        warSnap = Policy.apply(warSnap, clanEvent({
            key: `war-harm-${ep}`, source: 3, sourceClan: 20, target: offender, targetClan: 10,
            type: 'killed', time: t, episode: `war-harm-ep-${ep}`
        }), t, { targetLeaderId: 201 });
    }
    const beforeChurnTime = base + 2 * Policy.DAY + 5 * Policy.HOUR;
    const clanBeforeChurn = warSnap.relations.find(r => r.kind === 'clan' && r.targetId === 10);
    assert(WarPolicy.grievance(clanBeforeChurn, {}, beforeChurnTime, { hostilityThreshold: 20, minHarmEpisodes: 3 }).ready,
        'positive control: clan grievance is war-ready before peaceful party churn');
    for (let i = 0; i < 12; i++) {
        const t = beforeChurnTime + (i + 1) * 60000;
        const helper = 201 + (i % 3);
        warSnap = Policy.apply(warSnap, clanEvent({
            key: `war-help-${i}`, source: 3, sourceClan: 20, target: helper, targetClan: 10,
            type: 'hunted_together', time: t, episode: `war-help-ep-${i}`, responsibility: 'cooperation', significant: false
        }), t, { targetLeaderId: 201 });
    }
    const afterChurnTime = beforeChurnTime + 20 * 60000;
    const clanAfterChurn = warSnap.relations.find(r => r.kind === 'clan' && r.targetId === 10);
    const clanHarms = clanAfterChurn.evidence.filter(e => e.category === 'harm');
    const clanHelps = clanAfterChurn.evidence.filter(e => e.category === 'help');
    assert(clanHarms.length >= 3 && clanHarms.length <= 8, `clan harm evidence stays intact and bounded (${clanHarms.length})`);
    assert.strictEqual(clanHelps.length, 8, 'clan help evidence stays independently bounded at 8');
    assert(WarPolicy.grievance(clanAfterChurn, {}, afterChurnTime, { hostilityThreshold: 20, minHarmEpisodes: 3 }).ready,
        'peaceful party hunts do not erase war-declaration harm episodes');

    // Positive control on caps: daily-budget-exhausted harm cannot evict credited harm, and >8 credited harms stay capped at 8.
    let capped = Policy.empty(20);
    for (let i = 0; i < 2; i++) {
        const t = base + i * 2 * Policy.HOUR;
        capped = Policy.apply(capped, clanEvent({
            key: `cap-day0-${i}`, source: 3, sourceClan: 20, target: 301, targetClan: 10,
            type: 'killed', time: t, episode: `cap-ep-0-${i}`
        }), t);
    }
    for (let i = 0; i < 10; i++) {
        const t = base + 5 * Policy.HOUR + i * 60000;
        capped = Policy.apply(capped, clanEvent({
            key: `cap-zero-${i}`, source: 3, sourceClan: 20, target: 301, targetClan: 10,
            type: 'attacked', time: t, episode: `cap-zero-ep-${i}`
        }), t);
    }
    const afterZero = capped.relations.find(r => r.kind === 'character' && r.targetId === 301);
    assert.strictEqual(afterZero.evidence.filter(e => e.category === 'harm' && e.weight > 0).length, 2,
        'budget-exhausted zero-credit harm events do not evict credited harm episodes');
    for (let d = 1; d <= 2; d++) {
        for (let i = 0; i < 5; i++) {
            const t = base + d * Policy.DAY + i * 2 * Policy.HOUR;
            capped = Policy.apply(capped, clanEvent({
                key: `cap-day${d}-${i}`, source: 3, sourceClan: 20, target: 301, targetClan: 10,
                type: 'mob_contested', time: t, episode: `cap-ep-${d}-${i}`
            }), t);
        }
    }
    const overEight = capped.relations.find(r => r.kind === 'character' && r.targetId === 301);
    assert.strictEqual(overEight.evidence.filter(e => e.category === 'harm').length, 8, 'harm evidence bucket remains bounded at 8');

    // castleAssault preserves a full 8-entry help window while adding siege harm (total 9 > 8),
    // and subsequent peaceful hunts cannot evict the siege harm entry either.
    let siegeSnap = Policy.empty(20);
    for (let i = 0; i < 8; i++) {
        const t = base + i * 2 * Policy.HOUR;
        siegeSnap = Policy.apply(siegeSnap, clanEvent({
            key: `siege-help-${i}`, source: 3, sourceClan: 20, target: 401, targetClan: 10,
            type: 'hunted_together', time: t, episode: `siege-help-ep-${i}`, responsibility: 'cooperation', significant: false
        }), t, { targetLeaderId: 401 });
    }
    const siegeAt = base + 18 * Policy.HOUR;
    siegeSnap = Policy.castleAssault(siegeSnap, { attacker: 10, owner: 20, castleId: 1, startsAt: base, at: siegeAt });
    const siegeClan = siegeSnap.relations.find(r => r.kind === 'clan' && r.targetId === 10);
    assert.strictEqual(siegeClan.evidence.filter(e => e.category === 'harm').length, 1, 'siege harm recorded alongside full help window');
    assert.strictEqual(siegeClan.evidence.filter(e => e.category === 'help').length, 8, 'castleAssault does not evict existing 8 help entries');
    for (let i = 0; i < 9; i++) {
        const t = siegeAt + (i + 1) * 60000;
        siegeSnap = Policy.apply(siegeSnap, clanEvent({
            key: `post-siege-help-${i}`, source: 3, sourceClan: 20, target: 401, targetClan: 10,
            type: 'hunted_together', time: t, episode: `post-siege-help-ep-${i}`, responsibility: 'cooperation', significant: false
        }), t, { targetLeaderId: 401 });
    }
    const afterPostSiege = siegeSnap.relations.find(r => r.kind === 'clan' && r.targetId === 10);
    assert.strictEqual(afterPostSiege.evidence.filter(e => e.category === 'harm').length, 1, 'post-siege peaceful hunts cannot evict siege harm');
    assert.strictEqual(afterPostSiege.evidence.filter(e => e.category === 'help').length, 8, 'post-siege help window stays capped at 8');

    // limitRelations() protects active 3-day harm rows from eviction under LIMITS.character = 128.
    let crowded = Policy.empty(20);
    // Add one disciplined member (must always retain top priority).
    for (let step = 0; step < 3; step++) {
        const t = base + step * Policy.HOUR;
        crowded = Policy.apply(crowded, clanEvent({
            key: `disc-member-${step}`, source: 5001, sourceClan: 30, target: 4, targetClan: 20,
            type: 'killed', time: t, episode: `disc-ep-${step}`
        }), t);
    }
    const fillAt = base + 4 * Policy.HOUR;
    for (let i = 0; i < Policy.LIMITS.character; i++) {
        const outsider = 6000 + i;
        crowded = Policy.apply(crowded, clanEvent({
            key: `peaceful-${i}`, source: 3, sourceClan: 20, target: outsider, targetClan: 0,
            type: 'resurrected', time: fillAt, episode: `peaceful-ep-${i}`, responsibility: 'cooperation', significant: true
        }), fillAt);
    }
    assert.strictEqual(crowded.relations.filter(r => r.kind === 'character').length, Policy.LIMITS.character,
        'positive control: character relations are pinned at LIMITS.character');
    // Low-score outsider harm (mob_contested = 2.0, provoked attacked = 2.4) below peaceful trust (5.0).
    const harmAt = fillAt + 60000;
    crowded = Policy.apply(crowded, clanEvent({
        key: 'low-harm-a', source: 3, sourceClan: 20, target: 7001, targetClan: 10,
        type: 'mob_contested', time: harmAt, episode: 'low-harm-ep-a', responsibility: 'aggression'
    }), harmAt);
    for (let i = 0; i < 5; i++) {
        const t = harmAt + (i + 1) * 1000;
        crowded = Policy.apply(crowded, clanEvent({
            key: `churn-after-${i}`, source: 3, sourceClan: 20, target: 6500 + i, targetClan: 0,
            type: 'resurrected', time: t, episode: `churn-after-ep-${i}`, responsibility: 'cooperation', significant: true
        }), t);
    }
    assert.strictEqual(crowded.relations.filter(r => r.kind === 'character').length, Policy.LIMITS.character);
    assert(crowded.relations.some(r => r.kind === 'character' && r.targetId === 4 && r.discipline?.stage !== 'clear'),
        'positive control: disciplined member keeps retention priority');
    assert(crowded.relations.some(r => r.kind === 'character' && r.targetId === 7001),
        'low-score active harm relation survives peaceful party churn at LIMITS.character');
    const harmAtB = harmAt + 10 * 60000;
    crowded = Policy.apply(crowded, clanEvent({
        key: 'low-harm-b', source: 3, sourceClan: 20, target: 7002, targetClan: 10,
        type: 'attacked', time: harmAtB, episode: 'low-harm-ep-b', responsibility: 'provoked'
    }), harmAtB);
    assert(crowded.relations.some(r => r.kind === 'clan' && r.targetId === 10),
        'surviving low-score character harm rows accumulate into collective clan hostility');

    // Positive control: once harm evidence expires (> 3 days) and hostility decays, peaceful relations can evict it.
    const expiredAt = harmAtB + 4 * Policy.DAY;
    for (let i = 0; i < Policy.LIMITS.character; i++) {
        crowded = Policy.apply(crowded, clanEvent({
            key: `fresh-peace-${i}`, source: 3, sourceClan: 20, target: 8000 + i, targetClan: 0,
            type: 'resurrected', time: expiredAt, episode: `fresh-peace-ep-${i}`, responsibility: 'cooperation', significant: true
        }), expiredAt);
    }
    assert(!crowded.relations.some(r => r.kind === 'character' && r.targetId === 7001),
        'expired low-hostility harm row is evicted once outside the 3-day active window');

    // Positive control: extreme harm flood cannot wipe out all peaceful relations either (balanced half-reserve).
    let balanced = Policy.empty(20);
    for (let i = 0; i < 80; i++) {
        balanced = Policy.apply(balanced, clanEvent({
            key: `bal-peace-${i}`, source: 3, sourceClan: 20, target: 9000 + i, targetClan: 0,
            type: 'resurrected', time: base, episode: `bal-peace-ep-${i}`, responsibility: 'cooperation', significant: true
        }), base);
    }
    for (let i = 0; i < 80; i++) {
        balanced = Policy.apply(balanced, clanEvent({
            key: `bal-harm-${i}`, source: 3, sourceClan: 20, target: 9500 + i, targetClan: 0,
            type: 'attacked', time: base + 1000, episode: `bal-harm-ep-${i}`, responsibility: 'aggression'
        }), base + 1000);
    }
    const chars = balanced.relations.filter(r => r.kind === 'character');
    assert.strictEqual(chars.length, Policy.LIMITS.character);
    assert.strictEqual(chars.filter(r => r.hostility > 0).length, Policy.LIMITS.character / 2, 'harm flood keeps half-cap active harm rows');
    assert.strictEqual(chars.filter(r => r.trust > 0).length, Policy.LIMITS.character / 2, 'harm flood preserves half-cap peaceful rows');

    // LIMITS.clan = 32 protects active clan-level harm from peaceful clan churn as well.
    let crowdedClans = Policy.empty(20);
    for (let i = 0; i < Policy.LIMITS.clan; i++) {
        const clanId = 500 + i;
        const leaderId = 10000 + i;
        crowdedClans = Policy.apply(crowdedClans, clanEvent({
            key: `peace-clan-${i}`, source: 3, sourceClan: 20, target: leaderId, targetClan: clanId,
            type: 'resurrected', time: base, episode: `peace-clan-ep-${i}`, responsibility: 'cooperation', significant: true
        }), base, { targetLeaderId: leaderId });
    }
    assert.strictEqual(crowdedClans.relations.filter(r => r.kind === 'clan').length, Policy.LIMITS.clan);
    crowdedClans = Policy.apply(crowdedClans, clanEvent({
        key: 'harm-clan-low', source: 3, sourceClan: 20, target: 11001, targetClan: 999,
        type: 'mob_contested', time: base + 1000, episode: 'harm-clan-low-ep', responsibility: 'aggression'
    }), base + 1000, { targetLeaderId: 11001 });
    assert.strictEqual(crowdedClans.relations.filter(r => r.kind === 'clan').length, Policy.LIMITS.clan);
    assert(crowdedClans.relations.some(r => r.kind === 'clan' && r.targetId === 999),
        'low-score active clan harm survives peaceful clan churn at LIMITS.clan');
}

require('../src/Global');
const DB = invoke('Database'), Life = invoke('GameServer/Bot/Population/BotLifeState');
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'l2-clan-social-'));
options.default.Database.path = path.join(dir, 'test.sqlite');
async function run() {
    DB.init();
    await DB.execute(["INSERT INTO accounts(username,password) VALUES ('bot_pop_social','test')", []]);
    for (let id = 1; id <= 4; id++) {
        await DB.execute([`INSERT INTO characters(id,username,name,classId,race,level,maxHp,maxMp,sex,face,hair,hairColor,locX,locY,locZ)
            VALUES (?,'bot_pop_social',?,1,0,20,500,200,0,0,0,0,1,1,1)`, [id, `Social${id}`]]);
        await DB.execute([`INSERT INTO bot_life_state(characterId,accountName,characterName,phase,activity,statsJson,updatedAt)
            VALUES (?,'bot_pop_social',?,'cold','hunting',?,?)`, [id, `Social${id}`, JSON.stringify({ generatedCold: true, clanId: id <= 2 ? 10 : 20 }), at]]);
    }
    await DB.execute(["INSERT INTO clans(id,name,leaderId) VALUES (10,'SocialA',1),(20,'SocialB',3)", []]);
    await DB.execute(['UPDATE characters SET clanId = CASE WHEN id <= 2 THEN 10 ELSE 20 END', []]);
    await DB.execute([`INSERT INTO clan_simulation_clans(clanId,version,mode,createdAt,updatedAt,stateJson)
        VALUES (10,1,'autonomous',?,?,?)`, [at, at, JSON.stringify({ clanId: 10, leaderId: 1, memberIds: [1,2] })]]);
    const load = async id => JSON.parse((await DB.execute(['SELECT snapshotJson FROM clan_social_memory WHERE clanId = ?', [id]]))[0].snapshotJson);
    const first = event(0);
    assert((await DB.commitInteractionMemory([first])).ok);
    const saved = await load(10);
    await DB.commitInteractionMemory([first]);
    assert.deepStrictEqual(await load(10), saved, 'SQL replay does not increment clan memory');
    const beforeBad = JSON.stringify(await load(20));
    const bad = await DB.commitInteractionMemory([event(1), event(2, 3, 2, 'attacked', Date.now() + 60000)]);
    assert(!bad.ok);
    assert.strictEqual(JSON.stringify(await load(20)), beforeBad, 'rejected batch has no clan consequences');
    let snapshot = saved;
    const stages = new Set();
    for (let n = 1; n < 48; n++) {
        const result = await DB.commitInteractionMemory([event(n)]);
        assert(result.ok, JSON.stringify(result));
        snapshot = await load(10);
        const d = snapshot.relations.find(r => r.targetId === 2 && r.kind === 'character').discipline;
        stages.add(d.stage);
        if (d.stage === 'expulsion_pending') break;
    }
    assert(stages.has('warned') && stages.has('probation') && stages.has('expulsion_pending'), [...stages].join(','));
    await DB.close(); DB.init();
    assert.deepStrictEqual(await load(10), snapshot, 'warning/probation survive a real SQLite reopen');
    assert(!(await DB.expelDisciplinedClanMember(10, 2, snapshot.revision - 1)).ok, 'stale discipline cannot expel');
    await DB.execute([`UPDATE bot_life_state SET statsJson=json_set(COALESCE(statsJson,'{}'),'$.pvpEncounter',json('{"key":"busy"}')) WHERE characterId=2`, []]);
    assert.strictEqual((await DB.expelDisciplinedClanMember(10, 2, snapshot.revision)).reason, 'member_busy');
    await DB.execute([`UPDATE bot_life_state SET statsJson=json_remove(statsJson,'$.pvpEncounter') WHERE characterId=2`, []]);
    const expelled = await DB.expelDisciplinedClanMember(10, 2, snapshot.revision);
    assert(expelled.ok, JSON.stringify(expelled));
    assert.strictEqual(expelled.banUntil - JSON.parse(expelled.row.statsJson).clanDiscipline.expelledAt, 86400000,
        'disciplinary expulsion uses one real day, independent of game rates');
    assert.strictEqual((await DB.execute(['SELECT clanId FROM characters WHERE id=2', []]))[0].clanId, 0);
    assert.strictEqual(JSON.parse(expelled.row.statsJson).clanId, 0);
    assert(expelled.memorySnapshots[0].relations.some(r => r.kind === 'clan' && r.targetId === 10), 'expelled bot remembers the clan');
    assert(!(await DB.expelDisciplinedClanMember(10, 2, expelled.snapshot.revision)).ok, 'expulsion is idempotent');
    assert.strictEqual((await DB.joinAutonomousClan({ clanId: 10, characterId: 2 })).code, 'clan_discipline_cooldown');
    await DB.close(); DB.init();
    assert.strictEqual((await DB.joinAutonomousClan({ clanId: 10, characterId: 2 })).code, 'clan_discipline_cooldown', 'restart cannot bypass rejoin cooldown');
    await DB.execute(['UPDATE characters SET clanJoinExpiryTime=0 WHERE id=2', []]);
    assert.strictEqual((await DB.joinAutonomousClan({ clanId: 10, characterId: 2 })).code, 'clan_distrust', 'expiry alone does not repair trust');
    await DB.execute([`INSERT INTO clan_simulation_clans(clanId,version,mode,createdAt,updatedAt,stateJson)
        VALUES (20,1,'autonomous',?,?,?)`, [at, at, JSON.stringify({ clanId: 20, leaderId: 3, memberIds: [3,4] })]]);
    for (let n = 0; n < 48; n++) {
        assert((await DB.commitInteractionMemory([event(n, 1, 4)])).ok);
        const d = (await load(20)).relations.find(r => r.kind === 'character' && r.targetId === 4)?.discipline;
        if (d?.stage === 'expulsion_pending') break;
    }
    await Life.init();
    const Service = invoke('GameServer/Clan/ClanService'), Runtime = invoke('GameServer/Clan/ClanSocialRuntime');
    await Service.reload();
    const { CastleSiege } = require('../src/GameServer/Siege/CastleSiege');
    const siegeState = { registrations: { 10: 'attacker', 20: 'attacker' }, owner: 0, battle: { formerOwners: [] } };
    const siege = new CastleSiege({ id: 1 }, null, { loadCastleSiege: () => siegeState },
        null, null, { castleFor: () => 0 });
    const fetchClans = DB.fetchClans;
    const oldRows = (await fetchClans.call(DB)).filter(clan => clan.id !== 20);
    let releaseOldSnapshot, reload;
    try {
        DB.fetchClans = () => new Promise(resolve => { releaseOldSnapshot = resolve; });
        reload = Service.reload();
        assert(siege.hasAttackers(siege.state), 'the siege still sees its attackers while a clan reload waits for SQLite');
        assert.strictEqual(Service.clanOfMember(3)?.id, 20, 'the previous member index remains available');
        DB.fetchClans = fetchClans;
        await Service.reload();
        releaseOldSnapshot(oldRows);
        await reload;
        assert.strictEqual(Service.findById(20)?.id, 20, 'a slower older read cannot replace the published clan snapshot');
    } finally {
        DB.fetchClans = fetchClans;
        releaseOldSnapshot?.(oldRows);
        await reload;
    }
    const { character } = require('./helpers/nativeMarketFixture');
    async function newClanActor(id, name, account) {
        await character(DB, id, name, account);
        return {
            clanId: 0, fetchClanId() { return this.clanId; }, setClanId(id) { this.clanId = id; },
            fetchId: () => id, fetchName: () => name, fetchLevel: () => 40,
            fetchClassId: () => 0, fetchClanPrivileges: () => 0
        };
    }
    const founder = await newClanActor(2000150, 'ReloadFounder', 'player_reload_founder');
    const fetchClanCharacters = DB.fetchClanCharacters;
    const initialClans = await fetchClans.call(DB);
    const initialMembers = await fetchClanCharacters.call(DB);
    let releaseCreationSnapshot, reloadDuringCreation;
    try {
        DB.fetchClans = async () => initialClans;
        DB.fetchClanCharacters = () => new Promise(resolve => { releaseCreationSnapshot = resolve; });
        reloadDuringCreation = Service.reload();
        const result = await Service.create(founder, 'ReloadWatch');
        assert(result.ok);
        assert.strictEqual(Service.clanOfMember(founder.fetchId())?.id, founder.clanId);
        DB.fetchClans = fetchClans;
        DB.fetchClanCharacters = fetchClanCharacters;
        releaseCreationSnapshot(initialMembers);
        await reloadDuringCreation;
        assert.strictEqual(Service.findById(founder.clanId)?.name, 'ReloadWatch', 'reload retries after a new clan is published');
        assert.strictEqual(Service.clanOfMember(founder.fetchId())?.id, founder.clanId, 'reload keeps the founder’s membership');
    } finally {
        DB.fetchClans = fetchClans;
        DB.fetchClanCharacters = fetchClanCharacters;
        releaseCreationSnapshot?.(initialMembers);
        await reloadDuringCreation;
    }
    const recruit = await newClanActor(2000151, 'ReloadRecruit', 'player_reload_recruit');
    const updateCharacterClan = DB.updateCharacterClan;
    let releaseJoin, joining;
    try {
        DB.updateCharacterClan = async (...args) => {
            await new Promise(resolve => { releaseJoin = resolve; });
            return updateCharacterClan.apply(DB, args);
        };
        joining = Service.addMember(Service.findById(founder.clanId), recruit);
        await Service.reload();
        assert.strictEqual(Service.clanOfMember(recruit.fetchId()), null);
        releaseJoin();
        assert((await joining).ok);
        const clan = Service.findById(founder.clanId);
        assert(clan.members.some(member => member.id === recruit.fetchId()), 'a join finishing after reload updates the current roster');
        assert.strictEqual(Service.clanOfMember(recruit.fetchId()), clan, 'the member index and roster point at the same clan');
    } finally {
        DB.updateCharacterClan = updateCharacterClan;
        releaseJoin?.();
        await joining;
    }
    await Runtime.refresh(true);
    const notified = [], fenced = [];
    const coordinator = { competitionActions: { canRun: () => true }, stopping: false,
        fenceBot: async id => { fenced.push(id); return { ok: true }; }, notifyState: state => notified.push(state.characterId) };
    await Runtime.enforceOne(coordinator);
    assert.deepStrictEqual(fenced, [4], 'runtime fences the actual pending member');
    assert(notified.includes(4));
    assert.strictEqual(Life.cachedState(4).stats.clanId, 0);
    assert(!Service.findById(20).members.some(m => m.id === 4));
    assert.strictEqual(Runtime.view.identity({ id: 4, clanId: 20 }).clanId, 0, 'authoritative absence overrides stale membership');
    const sent = [];
    Runtime.send({ workerEpoch: 'social-test', post: (type, payload) => { sent.push({ type, payload: JSON.parse(JSON.stringify(payload)) }); return true; } });
    assert(sent.length >= 2);
    const remote = new View();
    const Protocol = require('../src/GameServer/Bot/Population/ColdSimulationProtocol');
    for (const { type, payload } of sent) {
        assert(Protocol.validateEnvelope(Protocol.envelope(type, 'social-test', payload), 'main').ok);
        payload.rows.forEach(s => remote.accept(s));
        if (payload.memberships) remote.acceptMemberships(payload.memberships, payload.membershipVersion, payload.activeClanIds);
    }
    const assessedAt = Date.now();
    assert.deepStrictEqual(remote.assess({ id: 3 }, { id: 4 }, null, assessedAt), Runtime.view.assess({ id: 3 }, { id: 4 }, null, assessedAt));
    let repeatPages = 0;
    Runtime.send({ workerEpoch: 'social-test', post: () => { repeatPages++; return true; } });
    assert.strictEqual(repeatPages, 0, 'unchanged shared memory is not sent once per bot');
    const Help = invoke('GameServer/Social/CombatHelpMemory'), Memory = invoke('GameServer/Social/InteractionMemoryRuntime');
    const oldEnqueue = Memory.events.enqueue, helps = [];
    Memory.events.enqueue = e => { helps.push(e); return true; };
    try {
        const helper = { fetchId: () => 1, fetchClanId: () => 10 };
        const victim = { fetchId: () => 3, fetchHp: () => 30, fetchClanId: () => 20, state: { fetchDead: () => false }, session: { accountId: 'bot_pop_test' } };
        assert(!Help.record(helper, victim, { heal: 20 }, { hp: 90, maxHp: 100, combat: true }, Date.now()));
        assert(Help.record(helper, victim, { heal: 20 }, { hp: 10, maxHp: 100, combat: true }, Date.now()));
        assert(!Help.record(helper, victim, { heal: 20 }, { hp: 10, maxHp: 100, combat: true }, Date.now()));
        assert.strictEqual(helps.length, 1);
        assert.strictEqual(helps[0].clan.responsibility, 'cooperation');
    } finally { Memory.events.enqueue = oldEnqueue; }
    const { Worker } = require('node:worker_threads');
    const workerRes = await new Promise((resolve, reject) => {
        const w = new Worker(`
            const assert = require('node:assert/strict');
            const path = require('node:path');
            const { parentPort, workerData } = require('node:worker_threads');
            const root = workerData.root;
            const NativeAddon = require(path.join(root, 'src', 'NativeAddon'));
            const addon = NativeAddon.requireAddon(['clanSocialApply', 'clanWarGrievance', 'clanSimSuitability', 'clanGoalBuildShape', 'clanEquipSelectTargetMember', 'clanRaidFailureDecision', 'clanContribMemberRate']);
            const ClanRules = require(path.join(root, 'src', 'GameServer', 'Clan', 'ClanRules'));
            const ClanSocial = require(path.join(root, 'src', 'GameServer', 'Clan', 'ClanSocialPolicy'));
            const ClanWar = require(path.join(root, 'src', 'GameServer', 'Clan', 'ClanWarPolicy'));
            const ClanRaidFailure = require(path.join(root, 'src', 'GameServer', 'Clan', 'ClanRaidFailurePolicy'));

            // Rules positive & negative controls (strict numeric memberLimit + BOM trim).
            assert.equal(ClanRules.memberLimit(0), 10);
            assert.equal(ClanRules.memberLimit(1), 15);
            assert.equal(ClanRules.memberLimit('1'), 40);
            assert.equal(ClanRules.memberLimit(3), 30);
            assert.equal(ClanRules.memberLimit(Number.NaN), 40);
            assert.deepEqual(ClanRules.validateClanName('  Alpha01  '), { ok: true, name: 'Alpha01' });
            assert.deepEqual(ClanRules.validateClanName('\\uFEFFAlpha01\\uFEFF'), { ok: true, name: 'Alpha01' });
            assert.deepEqual(ClanRules.validateClanName('x'), { ok: false, code: 'name_too_short' });
            assert.deepEqual(ClanRules.validateClanName('Bad_Name'), { ok: false, code: 'name_invalid' });

            // Social evidence validation + mutable vs immutable apply + extra property preservation.
            assert.throws(() => ClanSocial.evidence({ episode: '', sourceClanId: 1, targetClanId: 2, responsibility: 'aggression' }), /clan social: invalid evidence/);
            assert.throws(() => ClanSocial.evidence({ episode: 'ep:1', sourceClanId: '1', targetClanId: 2, responsibility: 'aggression' }), /clan social: invalid evidence/);
            const ev = ClanSocial.evidence({ episode: 'ep:1', sourceClanId: 10, targetClanId: 20, responsibility: 'aggression', significant: true });
            assert.deepEqual(ev, { episode: 'ep:1', sourceClanId: 10, targetClanId: 20, responsibility: 'aggression', significant: true });
            const snap = { ...ClanSocial.empty(10), customMeta: 'keep' };
            const now = 1_750_000_000_000;
            const immut = ClanSocial.apply(snap, { key: 'k1', kind: 'character', type: 'attacked', sourceId: 1, targetId: 2, at: now, clan: ev }, now);
            assert.notEqual(immut, snap);
            assert.equal(immut.customMeta, 'keep');
            assert.equal(snap.revision, 0);
            assert.equal(immut.revision, 1);
            const mutSnap = ClanSocial.empty(10);
            assert.equal(ClanSocial.apply(mutSnap, { key: 'k1', kind: 'character', type: 'attacked', sourceId: 1, targetId: 2, at: now, clan: ev }, now, { mutable: true }), mutSnap);
            assert.equal(mutSnap.revision, 1);
            assert.equal(ClanSocial.apply(mutSnap, { key: 'k1', kind: 'character', type: 'attacked', sourceId: 1, targetId: 2, at: now, clan: ev }, now), mutSnap);

            // Ex-member discipline check: null currentTargetClanId must not apply discipline.
            const internalEv = { key: 'int1', kind: 'character', type: 'attacked', sourceId: 1, targetId: 2, at: now,
                clan: ClanSocial.evidence({ episode: 'ep:int1', sourceClanId: 10, targetClanId: 10, responsibility: 'aggression', significant: true }) };
            assert.equal(ClanSocial.apply(ClanSocial.empty(10), internalEv, now, { currentTargetClanId: null }).relations[0].discipline, undefined);
            assert.equal(ClanSocial.apply(ClanSocial.empty(10), internalEv, now, { currentTargetClanId: 10 }).relations[0].discipline.stage, 'concern');

            // NaN values in recent/relations sorting must never abort Rust sort_by.
            const nanSnap = ClanSocial.empty(10);
            nanSnap.recent = [{ key: 'old:10', at: Number.NaN }, { key: 'old2:10', at: now - 1000 }];
            for (let i = 0; i < 130; i++) {
                nanSnap.relations.push({ kind: 'character', targetId: i + 100, at: i === 5 ? Number.NaN : now - i * 1000,
                    trust: 0, hostility: 5, fear: 0, familiarity: 1, halfLife: 7 * ClanSocial.DAY });
            }
            const afterNanApply = ClanSocial.apply(nanSnap, { key: 'k-nan', kind: 'character', type: 'attacked', sourceId: 1, targetId: 2, at: now, clan: ev }, now);
            assert.equal(afterNanApply.revision, 1);
            assert.equal(afterNanApply.relations.length, 128);

            // Signed-zero SameValueZero parity: -0 and +0 count as 1 subject, not 2.
            let zSnap = ClanSocial.empty(10);
            zSnap = ClanSocial.apply(zSnap, { key: 'z1', kind: 'character', type: 'attacked', sourceId: 1, targetId: 0, at: now,
                clan: ClanSocial.evidence({ episode: 'ep:z1', sourceClanId: 10, targetClanId: 20, responsibility: 'aggression', significant: true }) }, now);
            zSnap = ClanSocial.apply(zSnap, { key: 'z2', kind: 'character', type: 'attacked', sourceId: 1, targetId: -0, at: now + 10,
                clan: ClanSocial.evidence({ episode: 'ep:z2', sourceClanId: 10, targetClanId: 20, responsibility: 'aggression', significant: true }) }, now + 10);
            assert.equal(zSnap.relations.some((r) => r.kind === 'clan'), false);

            // Hot-path relation/stance ignore non-array evidence & bad discipline; assess sanitizes NaN; castleAssault keeps partial snapshot + extra fields.
            const messyRow = { at: now, halfLife: 7 * ClanSocial.DAY, trust: 15, hostility: 0, fear: 0, familiarity: 1, evidence: 'not-an-array', discipline: 'bad' };
            assert.equal(ClanSocial.relation(messyRow, now).trust, 15);
            assert.equal(ClanSocial.stance(messyRow, now), 'friendly');
            const assessed = ClanSocial.assess(null, { id: 1, clanId: 0 }, { affinity: 0, trust: 0, hostility: 0, fear: 0 }, now, { trust: Number.NaN, hostility: 10, fear: 0 });
            assert.equal(assessed.effective.trust, 0);
            assert.equal(assessed.effective.hostility, 5);
            const partialAssault = ClanSocial.castleAssault({ clanId: 20, revision: 0, tag: 'siege', relations: [{ kind: 'clan', targetId: 10, at: now, trust: 0, hostility: 0, fear: 0, familiarity: 0, halfLife: 7 * ClanSocial.DAY, note: 'keep' }] },
                { attacker: 10, owner: 20, castleId: 1, startsAt: now, at: now });
            assert.equal(partialAssault.revision, 1);
            assert.equal(partialAssault.tag, 'siege');
            assert.equal(partialAssault.relations[0].note, 'keep');

            // War policy minimal evidence, NaN roster, !war.mutual short-circuit, null withdrawnAt, and array mismatch errors.
            const griev = ClanWar.grievance({ at: now, halfLife: 7 * ClanSocial.DAY, trust: 0, hostility: 40, fear: 0, familiarity: 1,
                evidence: [{ category: 'harm', episode: 'e1', weight: 6, at: now }] }, { caution: '0.2', assertiveness: '0.8' }, now,
                { hostilityThreshold: '25', minHarmEpisodes: '1' });
            assert.equal(griev.ready, true);
            assert.equal(griev.episodes, 1);
            const sparseGriev = ClanWar.grievance({ evidence: [{ category: 'harm', episode: 'e1', weight: 6, at: now }] }, {}, now,
                { hostilityThreshold: 25, minHarmEpisodes: 1 });
            assert.equal(sparseGriev.hostility, 0);
            assert.equal(sparseGriev.trust, 0);
            assert.equal(sparseGriev.ready, false);
            assert.equal(ClanWar.threshold({ caution: Infinity, assertiveness: 0.5 }, 25), 27.5);
            assert.equal(ClanWar.operationOutcome({ clanId: 1 }, null, { mutual: false }, now), 'war_ended');
            assert.equal(ClanWar.canDeclare({ ceasefires: { 20: { until: now + 5000, withdrawnAt: null } } }, 20, now, { declaredAt: 2000 }), true);
            const nanRoster = ClanWar.roster([
                { id: 1, role: 'healer' },
                { id: 2, role: 'healer', level: 40 },
                { id: 3, role: 'dps', level: 41 },
                { id: 4, role: 'dps', level: 42 }
            ], (c) => c.role, 3, 9);
            assert.deepEqual(nanRoster.map((c) => c.id), [2, 4, 3]);
            assert.throws(() => addon.clanWarOperationOutcome(true, 1, [true, true], new Float64Array([1]), new Float64Array([100, 100]), now, now), /length mismatch/);
            assert.throws(() => addon.clanWarSelectRoster(new Uint8Array([0, 3]), new Float64Array([40]), 2, 9), /length mismatch/);
            assert.throws(() => addon.clanSimSocialAffinity(undefined, new Float64Array([1, 2])), /divisible by 3/);
            assert.throws(() => addon.clanSimFounderThresholds(['a'], new Float64Array([0.5, 0.6]), new Float64Array([0.5]), 0.1), /length mismatch/);
            assert.throws(() => addon.clanRaidFailureLatestIndices(new Float64Array([1]), new Float64Array([1, 2])), /length mismatch/);
            assert.throws(() => addon.clanRaidFailureBlockedSpots(new Float64Array([1]), new Float64Array([1]), []), /length mismatch/);

            // Raid failure positive & negative controls (explicit null remainingHpRatio coerces to 0).
            assert.equal(ClanRaidFailure.remainingHpRatio({ remainingHpRatio: null, hp: 800, maxHp: 1000 }), 0);
            assert.equal(ClanRaidFailure.remainingHpRatio({ hp: 800, maxHp: 1000 }), 0.8);
            const rf1 = ClanRaidFailure.decision(null, { bossTemplateId: 10050, hp: 200, maxHp: 1000 });
            assert.equal(rf1.retryAllowed, true);
            const rf2 = ClanRaidFailure.decision(rf1, { bossTemplateId: 10050, hp: 200, maxHp: 1000 });
            assert.equal(rf2.retryAllowed, false);
            assert.deepEqual([...ClanRaidFailure.blockedSpotIds({ raidFailure: rf2 })], ['raid:10050']);

            // Worker purity check: zero forbidden server modules loaded.
            const forbidden = Object.keys(require.cache).filter((f) => /[\\\\/]src[\\\\/](Database\\.js$|Global\\.js$|GameServer[\\\\/](World[\\\\/]World\\.js$|Bot[\\\\/]BotManager\\.js$|Network[\\\\/]))/.test(f));
            assert.deepEqual(forbidden, [], 'worker-safe clan policies must load zero forbidden modules');
            parentPort.postMessage({ ok: true });
        `, { eval: true, workerData: { root: path.resolve(__dirname, '..') } });
        w.on('message', resolve);
        w.on('error', reject);
        w.on('exit', (code) => { if (code !== 0) reject(new Error(`ClanCore worker exited ${code}`)); });
    });
    assert.strictEqual(workerRes.ok, true);
    console.log('Clan social: attribution, bounded episodes, independence, decay, cooperation, hot/cold parity, SQLite atomicity, staged discipline, expulsion and rejoin protection passed');
}
run().catch(e => { console.error(e); process.exitCode = 1; }).finally(async () => {
    await DB.close(); fs.rmSync(dir, { recursive: true, force: true });
});
