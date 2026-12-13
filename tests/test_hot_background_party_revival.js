const assert = require('assert');
require('../src/Global');
const Hot = invoke('GameServer/Bot/AI/HotBackgroundParty');
const Revival = invoke('GameServer/Bot/AI/PartyRevivalService');
const Parties = invoke('GameServer/Bot/Population/BackgroundPartyState');
const World = invoke('GameServer/World/World');
const State = invoke('GameServer/Model/State');
const Effects = invoke('GameServer/Skills/C4SkillEffects');
const Threats = invoke('GameServer/Bot/AI/BotPvpThreats');
const saved = [];
function patch(o, k, v) { const old = o[k]; saved.push(() => o[k] = old); o[k] = v; }
const resurrection = { fetchPassive: () => false, fetchSkillType: () => 'resurrect',
    fetchTargetKind: () => 'corpse_player', fetchConsumedMp: () => 20, fetchPower: () => 20,
    fetchSelfId: () => 1016, fetchSemantic: () => ({ skillType: 'resurrect' }), fetchSpell: () => true };
function member(id, skills = []) {
    const state = new State();
    const actor = { state, x: 0, mp: 100, fetchId: () => id, fetchName: () => `test_${id}`,
        fetchLocX() { return this.x; }, fetchLocY: () => 0, fetchLocZ: () => 0, fetchHead: () => 0,
        fetchIsOnline: () => true, isDead: () => state.fetchDead(), fetchClassId: () => 0,
        hp: 100, fetchHp() { return this.hp; }, setHp(value) { this.hp = value; }, fetchMaxHp: () => 100, fetchMaxMp: () => 100, fetchMp() { return this.mp; },
        canUseSkill: () => true, skillset: { skills }, fetchDestId() { return this.dest; },
        select({id}) { this.dest = id; }, unselect() { this.dest = undefined; },
        automation: { abortAll() {}, replenishVitals() {} }, attack: { clearTimers() {}, resetQueuedEvent() {} } };
    const s = { actor, accountId: `bot_test_${id}`, arenaEphemeral: true, hotBackgroundPartyId: 'revival',
        fetchAccountId() { return this.accountId; },
        dataSendToOthers() {}, dataSendToMe() {}, packets: [], dataSendToMeAndOthers(p) { this.packets.push(p); } };
    actor.session = s;
    return s;
}
try {
    const leader = member(2000100, [resurrection]);
    const healer = member(2000101, [resurrection]);
    const fallen = member(2000102);
    const group = [leader, healer, fallen];
    const stats = {};
    patch(Parties, 'find', id => id === 'revival' ? { partyId: id, status: 'hot', leaderId: 2000100,
        memberIds: group.map(s => s.actor.fetchId()), stats } : null);
    patch(World, 'user', { sessions: [], revision: 0 });
    group.forEach(session => World.insertUser(session));
    patch(World, 'npc', { spawns: [] });
    patch(World, 'fetchNpcsInRadius', () => []);
    let danger = false;
    patch(Threats, 'context', () => ({ threats: danger ? [{}] : [] }));
    const requests = [];
    const Generics = { skillExec(s, a, data) { requests.push({s, a, data}); a.state.setCasts(true); } };
    const AI = { executeCombat() { throw Error('A rescue must not start another hunt'); } };
    const tick = s => Hot.tick(s, s.actor, Generics, AI);
    const now = Date.now();
    fallen.actor.state.setDead(true); fallen.deathTimerStart = now - 13000;
    assert.strictEqual(Revival.shouldTownRespawn(leader, fallen, now), false, 'background corpse must survive the solo 12-second deadline');
    tick(healer);
    assert.strictEqual(healer.lastDecision.action, 'party_wait_resurrection', 'other members hold the camp for the elected provider');
    tick(leader); tick(healer);
    assert.strictEqual(requests.length, 1, 'only one provider starts the native skill request');
    assert.strictEqual(requests[0].data.id, fallen.actor.fetchId());
    assert.strictEqual(requests[0].s, leader, 'an autonomous leader can resurrect too');
    assert.strictEqual(Revival.shouldTownRespawn(leader, fallen, now + 20000), false);
    fallen.deathTimerStart = now - 61000;
    assert.strictEqual(Revival.shouldTownRespawn(leader, fallen, now), false, 'in-flight rescue owns the target past the safe-wait deadline');
    assert.strictEqual(Revival.shouldTownRespawn(leader, fallen, now + 26000), true, 'a failed attempt cannot hold a corpse forever');

    // Run the actual resurrection effect and stand-up callback, rather than
    // treating a skill selection as evidence that the target revived.
    const nativeTimers = [];
    fallen.hotRaidCasualtyAt = now;
    fallen.hotRaidCasualtyRole = 'damage';
    patch(global, 'setTimeout', fn => { nativeTimers.push(fn); return 0; });
    const result = Effects.execute(leader, leader.actor, fallen.actor, resurrection);
    assert.strictEqual(result.resurrected, true);
    assert(fallen.packets.some(p => p[0] === 0x07));
    nativeTimers.forEach(fn => fn());
    assert.strictEqual(fallen.actor.isDead(), false);
    assert.strictEqual(fallen.actor.fetchHp(), 70, 'C4 doRevive: a resurrection gives 70% of max HP');
    assert.strictEqual(fallen.deathTimerStart, undefined);
    assert.strictEqual(fallen.hotRaidCasualtyAt, undefined, 'a real resurrection returns a tolerated casualty to the raid');
    assert.strictEqual(fallen.hotRaidCasualtyRole, undefined);
    assert.strictEqual(fallen.actor.x, 0, 'native resurrection keeps the corpse location');
    saved.pop()();
    leader.actor.state.setCasts(false);

    leader.actor.state.setDead(true); leader.deathTimerStart = now;
    tick(healer);
    assert.strictEqual(requests.at(-1).data.id, leader.actor.fetchId(), 'dead leader remains the rescue anchor and is revived first');
    healer.actor.state.setDead(true); healer.actor.state.setCasts(false);
    assert.strictEqual(Revival.shouldTownRespawn(leader, healer, now), true, 'no living provider means normal town recovery');
    assert.strictEqual(Revival.tick(fallen, leader, Generics).handled, false, 'an unskilled survivor cannot conjure a resurrection scroll');
    leader.actor.state.setDead(false); leader.partyRevivalAttempt = null;
    leader.actor.skillset.skills = []; healer.actor.state.setDead(false);
    fallen.actor.state.setDead(true); fallen.deathTimerStart = now;
    healer.actor.mp = 0;
    assert.strictEqual(Revival.shouldTownRespawn(leader, fallen, now + 13000), false, 'allow a nearby learned provider time to regenerate MP');
    const before = requests.length;
    tick(healer);
    assert.strictEqual(requests.length, before, 'no MP does not fall back to a free scroll');
    assert.strictEqual(Revival.shouldTownRespawn(leader, fallen, now + 61000), true, 'safe waiting has a finite budget');
    healer.actor.mp = 100; healer.actor.x = 2000;
    assert.strictEqual(Revival.shouldTownRespawn(leader, fallen, now), true, 'remote providers do not trap a corpse');
    healer.actor.x = 0;
    danger = true;
    assert.strictEqual(Revival.shouldTownRespawn(leader, fallen, now + 10000), false);
    assert.strictEqual(Revival.tick(healer, leader, Generics).handled, false, 'PvP prevents an unsafe resurrection');
    danger = false;
    assert.strictEqual(Revival.shouldTownRespawn(leader, fallen, now + 90000), false, 'combat time does not consume the safe resurrection budget');
    leader.actor.state.setDead(true); healer.actor.state.setDead(true);
    assert.strictEqual(Revival.shouldTownRespawn(leader, fallen, now), true, 'a wipe releases the group for town recovery');

    // An ongoing autonomous raid can rescue a DPS without stopping everyone.
    stats.objective = { sourceKind: 'raid' };
    leader.raidPreparationComplete = true;
    leader.actor.state.setDead(false); healer.actor.state.setDead(false);
    leader.actor.fetchClassId = () => 43;
    healer.actor.fetchClassId = () => 17;
    leader.actor.skillset.skills = [resurrection];
    healer.actor.skillset.skills = [resurrection];
    fallen.hotRaidCasualtyAt = now;
    fallen.deathTimerStart = now - 13000;
    fallen.partyReviveCombatPausedMs = undefined;
    leader.partyRevivalAttempt = null;
    patch(invoke('GameServer/Bot/AI/PartyCombatState'), 'isActive', () => true);
    let attacked = false;
    patch(invoke('GameServer/Bot/AI/PartyAwareness'), 'underDirectNpcAttack', () => attacked);
    assert.strictEqual(Revival.tick(leader, leader, Generics).handled, false, 'the healer yields resurrection to a non-healer');
    tick(healer);
    assert.strictEqual(healer.lastDecision.action, 'raid_resurrect', 'hot raid routing includes tolerated casualties');
    assert.strictEqual(requests.at(-1).s, healer, 'the non-healer owns the single rescue cast');
    leader.partyRevivalAttempt = null; healer.actor.state.setCasts(false);
    fallen.hotRaidCasualtyAt = undefined;
    assert.strictEqual(Revival.tick(healer, leader, Generics).handled, false, 'combat rescue cannot override critical-death classification');
    fallen.hotRaidCasualtyAt = now;
    attacked = true;
    assert.strictEqual(Revival.tick(healer, leader, Generics).handled, false, 'an attacked provider cannot start a long resurrection');
    attacked = false;
    healer.actor.mp = 0;
    leader.actor.fetchHp = () => 40;
    assert.strictEqual(Revival.tick(leader, leader, Generics).handled, false, 'low-HP healer keeps healing duty');
    leader.actor.fetchHp = () => 100;
    assert.strictEqual(Revival.tick(leader, leader, Generics).handled, true, 'a healthy healer is the fallback when no non-healer can cast');
    leader.partyRevivalAttempt = null; leader.actor.state.setCasts(false);
    assert.strictEqual(Revival.shouldTownRespawn(leader, fallen, now + 61000), true, 'combat resurrection waiting remains bounded');
    danger = true;
    assert.strictEqual(Revival.combatResurrectionAllowed(leader), false, 'raid objectives do not bypass PvP safety');
    danger = false;
    stats.raidEncounter = { status: 'failed' };
    assert.strictEqual(Revival.tick(leader, leader, Generics).handled, false, 'a failed raid cannot restart resurrection in combat');
    // A helper party keeps its own resurrection anchor, even while that
    // anchor is the corpse. Tank/loot ownership remains on the main leader.
    const coreFillers = Array.from({ length: 7 }, (_, i) => member(2000200 + i));
    const helperProvider = member(2000300, [resurrection]);
    group.push(...coreFillers, helperProvider);
    [...coreFillers, helperProvider].forEach(session => World.insertUser(session));
    const marker = { clanId: 77, ownerSection: 'goal', goalKey: 'helper-rescue', generation: 'native',
        sourceId: 'raid:1', npcId: 1, raidInstanceId: 'instance', memberIds: group.map(s => s.actor.fetchId()),
        coreMemberIds: [leader,healer,...coreFillers].map(s => s.actor.fetchId()), minPartySize: 11, maxPartySize: 11 };
    stats.objective.fullRoster = marker; stats.raidEncounter = { status: 'active' };
    stats.raidAdmission = { partyId: 'revival', marker, openedAt: now, startedAt: now,
        members: marker.memberIds.map(id => [id,0,50,'fixture']) };
    group.forEach(session => { session.actor.state.setCasts(false); session.raidPreparationComplete = true; });
    // The previous safety case deliberately exhausted the main healer. Keep
    // that group's idle-rest gate out of this subgroup-resurrection scenario.
    healer.actor.mp = 100;
    helperProvider.actor.hp = 100; helperProvider.actor.mp = 100;
    fallen.actor.state.setDead(true); fallen.hotRaidCasualtyAt = now; fallen.deathTimerStart = now;
    assert.strictEqual(Hot.partyLeader(helperProvider), fallen, 'the fallen helper leader remains the subgroup anchor');
    assert.strictEqual(Hot.leader(helperProvider), leader, 'the main leader keeps shared raid/loot ownership');
    assert.strictEqual(Revival.shouldTownRespawn(Hot.partyLeader(fallen), fallen, now), false,
        'an available helper provider keeps the corpse for resurrection');
    tick(helperProvider);
    assert.strictEqual(requests.at(-1).s, helperProvider, 'a helper resurrects its own subgroup without borrowing the core');
    assert.strictEqual(requests.at(-1).data.id, fallen.actor.fetchId());

    // Hot background party deaths must record party spot risk (without contaminating solo spotRisk),
    // stop town-return loops to lethal spots, and trigger unsafe-hunt release.
    const PartyRisk = invoke('GameServer/Bot/Population/PartySpotRiskPolicy');
    const Life = invoke('GameServer/Bot/Population/BotLifeState');
    const SpotService = invoke('GameServer/Bot/AI/SpotService');
    const SpotTravel = invoke('GameServer/Bot/AI/BotSpotTravel');
    const TownTransit = invoke('GameServer/Bot/AI/TownTransitPolicy');
    const Lifecycle = invoke('GameServer/Bot/Population/HotPartyLifecycle');

    const lethalSpot = { id: 'toi_floor6_spot', center: { locX: 114000, locY: 16000, locZ: 500 }, radius: 500 };
    let lethalParty = {
        partyId: 'hot_toi_party',
        status: 'hot',
        leaderId: 2000400,
        memberIds: [2000400, 2000401],
        spotId: lethalSpot.id,
        stats: {}
    };
    const toiLeader = member(2000400);
    const toiMember = member(2000401);
    toiLeader.hotBackgroundPartyId = lethalParty.partyId;
    toiMember.hotBackgroundPartyId = lethalParty.partyId;
    toiLeader.currentSpot = lethalSpot;
    toiMember.currentSpot = lethalSpot;
    toiLeader.actor.x = 147450; // in town after respawn
    toiMember.actor.x = 114000;
    toiLeader.actor.fetchLocY = () => 27000;
    toiMember.actor.fetchLocY = () => 16000;
    toiLeader.actor.fetchLocZ = () => -2200;
    toiMember.actor.fetchLocZ = () => 500;
    World.insertUser(toiLeader);
    World.insertUser(toiMember);

    let returnStarts = 0;
    let cancelledRelocations = 0;
    let releaseCalls = 0;
    patch(Parties, 'find', (id) => (id === lethalParty.partyId ? lethalParty : null));
    patch(Parties, 'recordHotFight', (id, sample) => {
        if (id !== lethalParty.partyId) return null;
        lethalParty = PartyRisk.recordHotFight(lethalParty, sample);
        return lethalParty;
    });
    patch(SpotService, 'findById', (id) => (id === lethalSpot.id ? lethalSpot : null));
    patch(SpotService, 'arrivedAt', () => false);
    patch(SpotService, 'containsLocation', (_spot, p) => p.locX === 114000);
    patch(TownTransit, 'townAt', (a) => (a.fetchLocX() === 147450 ? 'Aden' : null));
    patch(SpotTravel, 'start', () => { returnStarts += 1; return true; });
    patch(SpotTravel, 'cancel', (s) => { cancelledRelocations += 1; s.spotRelocation = undefined; return true; });
    patch(Lifecycle, 'releaseUnsafeHunt', async () => { releaseCalls += 1; return { ok: true }; });

    // Positive control: before lethal death pressure accumulates, a town-respawned member starts returning to the party spot.
    Hot.tick(toiLeader, toiLeader.actor, Generics, AI, now + 1000);
    assert.strictEqual(returnStarts, 1, 'positive control: healthy hot party member returns from town to party spot');

    // Positive control: a single stray party death followed by clean party kills recovers without triggering backoff.
    let healthyParty = PartyRisk.recordHotFight(
        { ...lethalParty, stats: {} },
        { spotId: lethalSpot.id, fights: 1, wins: 0, deaths: 1, timestamp: now + 1500 }
    );
    for (let i = 0; i < invoke('GameServer/Bot/Population/SpotRiskPolicy').RISK_WINDOW_FIGHTS; i += 1) {
        healthyParty = PartyRisk.recordHotFight(healthyParty, {
            spotId: lethalSpot.id, fights: 1, wins: 1, deaths: 0, timestamp: now + 1600 + i
        });
    }
    assert.strictEqual(PartyRisk.backoff(healthyParty, lethalSpot.id, now + 2000), null,
        'positive control: clean hot party kills clear a single stray death without false backoff');

    // Two hot party deaths (even while en route off-spot) must record into PartySpotRiskPolicy and keep solo spotRisk untouched.
    const soloPrior = { version: 2, spotId: 'solo_safe_spot', windowFights: 4, windowWins: 4, windowDeaths: 0 };
    const memberState = {
        characterId: 2000401,
        level: 60,
        exp: 100000,
        spotId: lethalSpot.id,
        party: { partyId: lethalParty.partyId },
        stats: { spotRisk: soloPrior }
    };
    const afterDeath1 = Life.recordNearFight(toiMember, memberState, { died: true, timestamp: now + 2000 });
    assert.deepStrictEqual(afterDeath1.stats.spotRisk, soloPrior,
        'hot party death must leave the member solo spotRisk untouched');
    assert.strictEqual(PartyRisk.spotRisk(lethalParty)?.spotId, lethalSpot.id,
        'first hot party death must be recorded in partySpotRisk');
    assert.strictEqual(PartyRisk.spotRisk(lethalParty)?.windowDeaths, 1,
        'first hot party death must increment party windowDeaths');

    Life.recordNearFight(toiMember, afterDeath1, { died: true, timestamp: now + 3000 });
    assert.strictEqual(PartyRisk.spotRisk(lethalParty)?.windowDeaths, 2,
        'second hot party death must increment party windowDeaths to 2');
    assert.ok(PartyRisk.backoff(lethalParty, lethalSpot.id, now + 3000),
        'repeated hot party deaths must create a party spot backoff');
    assert.ok(PartyRisk.excludedSpotIds(lethalParty, now + 3000).has(lethalSpot.id),
        'backed-off lethal spot must be excluded from party routing');

    // Once party death pressure is active, a town-respawned member must NOT march back to the lethal spot,
    // an active relocation to that spot must be cancelled, and unsafe-hunt release must be requested.
    returnStarts = 0;
    toiLeader.spotRelocation = { spotId: lethalSpot.id, method: 'town_gatekeeper' };
    toiLeader.backgroundPartyReturn = { partyId: lethalParty.partyId, spotId: lethalSpot.id };
    toiLeader.pendingSupportCast = { targetId: 2000401, expiresAt: now + 10000 };
    toiLeader.plan = 'fleeing';
    Hot.tick(toiLeader, toiLeader.actor, Generics, AI, now + 4000);
    assert.strictEqual(returnStarts, 0, 'town-respawned member must not march back to a spot under party death pressure');
    assert.strictEqual(cancelledRelocations, 1, 'active relocation to lethal spot must be cancelled under party death pressure');
    assert.strictEqual(toiLeader.pendingSupportCast, undefined, 'pending support cast must be cancelled under party death pressure');
    assert.strictEqual(toiLeader.plan, 'hunting', 'fleeing plan must be normalized to hunting when holding under death pressure');
    assert.strictEqual(toiLeader.lastDecision?.action, 'party_unsafe_ground');
    assert.strictEqual(toiLeader.lastDecision?.reason, 'death_pressure');

    Hot.tick(toiMember, toiMember.actor, Generics, AI, now + 4000);
    assert.strictEqual(toiMember.lastDecision?.action, 'party_unsafe_ground');
    assert.strictEqual(releaseCalls, 1, 'owner must request unsafe-hunt release once party death pressure hits');

    console.log('Hot background party resurrection checks passed');
} finally { saved.reverse().forEach(fn => fn()); }
