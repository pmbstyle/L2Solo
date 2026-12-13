const assert = require('node:assert/strict');

require('../src/Global');

const Hot = invoke('GameServer/Bot/AI/HotBackgroundParty');
const Parties = invoke('GameServer/Bot/Population/BackgroundPartyState');
const World = invoke('GameServer/World/World');
const Awareness = invoke('GameServer/Bot/AI/PartyAwareness');
const Restrictions = invoke('GameServer/Effects/EffectRestrictions');
const RaidSafety = invoke('GameServer/Bot/AI/BotRaidSafety');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const PvpTactics = invoke('GameServer/Bot/AI/BotPvpTactics');
const ClassTactics = invoke('GameServer/Bot/AI/PartyClassTactics');
const SkillCapabilities = invoke('GameServer/Bot/AI/BotSkillCapabilities');
const Support = invoke('GameServer/Bot/AI/BotSupportPlanner');
const Effects = invoke('GameServer/Effects/EffectStore');
const Skill = invoke('GameServer/Model/Skill');
const realSupport = PvpTactics.support;
const realInferRole = Roles.inferRole;
const realIsPartyMusicFighter = Roles.isPartyMusicFighter;

const restores = [];
function patch(object, key, value) {
    const previous = object[key];
    restores.push(() => { object[key] = previous; });
    object[key] = value;
}

function skill(id, effect = '') {
    return {
        fetchSelfId: () => id,
        fetchDistance: () => 600,
        fetchSemantic: () => ({ effect })
    };
}

function actor(id, role, kind = null) {
    const value = {
        role,
        casting: false,
        selected: null,
        fetchId: () => id,
        fetchSelfId: () => id,
        fetchKind: () => kind,
        fetchLocX: () => 0,
        fetchLocY: () => 0,
        fetchLocZ: () => 0,
        fetchHp: () => 100,
        fetchMaxHp: () => 100,
        fetchMp: () => 100,
        fetchMaxMp: () => 100,
        fetchIsOnline: () => true,
        fetchDestId() { return this.destId; },
        isDead: () => false,
        select({ id: selectedId }) { this.selected = selectedId; },
        unselect() { this.selected = null; },
        state: {
            fetchCasts: () => value.casting,
            setCasts: (casting) => { value.casting = casting; },
            fetchHits: () => !!value.hitting,
            fetchTowards: () => false,
            fetchSeated: () => !!value.seated,
            setSeated(next) { value.seated = next; },
            fetchAnimated: () => !!value.animated,
            setAnimated(next) { value.animated = next; },
            fetchDead: () => false
        },
        automation: { abortAll() {}, replenishVitals() {} },
        attack: {
            abortCast(_session, member) {
                member.casting = false;
                member.castAborted = true;
                return true;
            },
            clearTimers() {},
            resetQueuedEvent() {}
        },
        skillset: { skills: [], fetchSkill: () => null }
    };
    return value;
}

try {
    const tank = actor(1, 'tank');
    const offTank = actor(5, 'tank');
    const damage = actor(2, 'dps');
    const controller = actor(3, 'mage');
    const debuffer = actor(4, 'dps');
    const sessions = [tank, offTank, damage, controller, debuffer].map((member) => ({
        actor: member,
        accountId: `bot_hot_raid_${member.fetchId()}`,
        fetchAccountId() { return this.accountId; },
        hotBackgroundPartyId: 'raid-party',
        dataSendToOthers() {},
        dataSendToMeAndOthers() {}
    }));
    const owner = sessions[0];
    const party = {
        partyId: 'raid-party',
        leaderId: tank.fetchId(),
        memberIds: sessions.map((session) => session.actor.fetchId()),
        status: 'hot',
        stats: { objective: { sourceKind: 'raid', raidBossTemplateId: 9000, npcId: 9000 } }
    };
    // Real raid bosses use kind `Boss`, not `Monster`.  Keeping the production
    // kind here prevents the hot party from silently falling back to field
    // farming when it reaches its objective.
    const boss = actor(900, null, 'Boss');
    boss.destId = damage.fetchId();
    const fieldMob = actor(899, null, 'Monster');
    const focusMinion = actor(901, null, 'Monster');
    const controlledMinion = actor(902, null, 'Monster');
    const aggression = skill(28, 'hate');
    const sleep = skill(1069, 'sleep');
    const weakness = skill(1160, 'weakness');
    const plan = {
        boss,
        minions: [focusMinion, controlledMinion],
        focusMinion,
        controlTargets: [controlledMinion]
    };

    patch(Parties, 'find', () => party);
    patch(World, 'user', { sessions: [], revision: 0 });
    sessions.forEach(session => World.insertUser(session));
    patch(World, 'fetchNpcsInRadius', () => [boss]);
    let incoming = boss;
    patch(Awareness, 'npcThreateningActor', () => incoming);
    patch(Restrictions, 'canUseBasicAction', () => true);
    let canCast = true;
    patch(Restrictions, 'canCast', () => canCast);
    patch(RaidSafety, 'isProtectedRaidEntity', (target) => target !== fieldMob);
    patch(RaidSafety, 'canEngageBotClanRaid', (_session, target) => (
        [boss, focusMinion, controlledMinion].includes(target)
    ));
    patch(RaidSafety, 'botClanRaidCombatPlan', () => plan);
    patch(Roles, 'inferRole', (member) => member.role);
    patch(PvpTactics, 'stop', () => {});
    patch(PvpTactics, 'support', () => false);
    patch(ClassTactics, 'usable', member => canCast && !member.unusable);
    patch(Support, 'nextPartyAction', () => null);
    patch(Support, 'hasPendingAction', () => false);
    const tauntUsers = new Set([tank, offTank]);
    patch(SkillCapabilities, 'aggressionSkill', member => tauntUsers.has(member) ? aggression : null);
    patch(Roles, 'isPartyMusicFighter', member => !!member.music);
    patch(Effects, 'impairments', member => member.impairments || {});
    patch(ClassTactics, 'supportCrowdControl', (member, _targets, options) => (
        member === controller && options.canAttempt(controlledMinion, sleep)
            ? { skill: sleep, target: controlledMinion, reason: 'control_party_add' }
            : null
    ));
    patch(ClassTactics, 'raidDebuffAction', (member, _targets, options) => (
        member === debuffer && options.canAttempt(boss, weakness)
            ? { skill: weakness, target: boss, reason: 'weaken_raid_target' }
            : null
    ));

    const casts = [];
    const attacks = [];
    const Generics = { skillExec(session, _member, data) { casts.push([session.actor.fetchId(), data.id, data.selfId]); } };
    const AI = { executeCombat(session, _member, target) { attacks.push([session.actor.fetchId(), target.fetchId()]); } };
    const tick = (session, now) => Hot.tick(session, session.actor, Generics, AI, now);

    incoming = fieldMob;
    tick(sessions[2], 9998);
    assert.deepEqual(attacks.pop(), [damage.fetchId(), fieldMob.fetchId()],
        'an attacking field mob must be cleared locally without falling through to ordinary farming');
    owner.backgroundHuntTarget = null;
    incoming = boss;

    tick(sessions[2], 9999);
    assert.equal(attacks.length, 0, 'damage dealers must not open the raid before a tank owns the boss');
    assert.equal(sessions[2].lastDecision.action, 'raid_wait_tank');

    tick(sessions[1], 9999);
    assert.equal(casts.length, 0, 'an off-tank must not compete with the designated main tank for boss aggro');
    assert.equal(sessions[1].lastDecision.action, 'raid_wait_tank');

    tick(sessions[0], 10000);
    assert.deepEqual(casts.pop(), [tank.fetchId(), boss.fetchId(), aggression.fetchSelfId()],
        'the raid tank must taunt the boss when it is targeting another party member');
    assert.equal(sessions[0].lastDecision.action, 'raid_taunt_boss');

    tick(sessions[0], 10001);
    assert.deepEqual(attacks.pop(), [tank.fetchId(), boss.fetchId()],
        'during the taunt retry window the tank must keep attacking the boss instead of switching to adds');

    boss.destId = tank.fetchId();
    tick(sessions[2], 10002);
    assert.deepEqual(attacks.pop(), [damage.fetchId(), focusMinion.fetchId()],
        'damage dealers must share one raid-minion focus target');
    boss.destId = damage.fetchId();
    tick(sessions[1], 10002.1);
    assert.deepEqual(attacks.pop(), [offTank.fetchId(), focusMinion.fetchId()], 'a later aggro slip does not freeze uninvolved DDs');
    tick(sessions[2], 10002.2);
    assert.equal(sessions[2].lastDecision.action, 'raid_wait_tank', 'the player who overaggroed stops adding pressure');
    boss.destId = tank.fetchId();

    tick(sessions[1], 10002);
    assert.deepEqual(attacks.pop(), [offTank.fetchId(), focusMinion.fetchId()],
        'an off-tank must help on the shared add instead of taunting the boss away from the main tank');

    offTank.hitting = true;
    tick(sessions[1], 10002.5);
    assert.equal(attacks.length, 0,
        'an in-flight native weapon cycle must not be dispatched again by each party AI tick');
    offTank.hitting = false;

    tick(sessions[3], 10003);
    assert.deepEqual(casts.pop(), [controller.fetchId(), controlledMinion.fetchId(), sleep.fetchSelfId()],
        'a controller must disable an off-focus minion without sleeping the focused add');

    tick(sessions[4], 10004);
    assert.deepEqual(casts.pop(), [debuffer.fetchId(), boss.fetchId(), weakness.fetchSelfId()],
        'an available raid debuff should be applied to the boss');
    tick(sessions[4], 10005);
    assert.deepEqual(attacks.pop(), [debuffer.fetchId(), focusMinion.fetchId()],
        'a resisted or pending debuff must not be retried on every AI tick');

    owner.backgroundRaidActionClaims.clear();
    canCast = false;
    debuffer.casting = true;
    tick(sessions[4], 10005.5);
    assert.deepEqual(attacks.pop(), [debuffer.fetchId(), focusMinion.fetchId()],
        'a melee support silenced mid-cast must fall through to its weapon instead of staying cast-locked');
    assert.equal(debuffer.castAborted, true, 'the raid loop must clear a stale cast when silence blocks its completion');
    assert.equal(casts.length, 0);
    canCast = true;

    // Recover adds from vulnerable party members without involving the main
    // tank, restarting the weapon loop, or creating an aggro ping-pong.
    damage.role = 'archer';
    focusMinion.destId = damage.fetchId();
    owner.backgroundRaidActionClaims.clear();
    offTank.hitting = true;
    tick(sessions[1], 20000);
    assert.deepEqual(casts.pop(), [offTank.fetchId(), focusMinion.fetchId(), aggression.fetchSelfId()],
        'a secondary taunter must interrupt its attack to peel an add from the archer');
    assert.equal(sessions[1].lastDecision.action, 'raid_taunt_add');
    tick(sessions[1], 20001);
    assert.equal(casts.length, 0, 'the shared retry window must prevent taunt spam');
    offTank.hitting = false;
    tick(sessions[0], 20002);
    assert.deepEqual(attacks.pop(), [tank.fetchId(), boss.fetchId()],
        'the main tank must keep the boss even while an archer has add aggro');

    // Music fighters qualify by their learned skill, not their buffer role.
    debuffer.role = 'buffer';
    debuffer.music = true;
    tauntUsers.add(debuffer);
    owner.backgroundRaidActionClaims.clear();
    tick(sessions[1], 21000);
    assert.equal(casts.length, 0, 'only the elected rescuer may taunt a given add');
    attacks.length = 0;
    tick(sessions[4], 21001);
    assert.deepEqual(casts.pop(), [debuffer.fetchId(), focusMinion.fetchId(), aggression.fetchSelfId()],
        'a music fighter with Aggression must be eligible to recover an add');
    focusMinion.destId = debuffer.fetchId();
    debuffer.unusable = true;
    tick(sessions[1], 27000);
    assert.equal(casts.length, 0, 'do not steal an add from a secondary holder whose taunt is on reuse');
    attacks.length = 0;

    focusMinion.destId = damage.fetchId();
    controlledMinion.destId = controller.fetchId();
    controller.role = 'healer';
    owner.backgroundRaidActionClaims.clear();
    tick(sessions[1], 28000);
    assert.deepEqual(casts.pop(), [offTank.fetchId(), controlledMinion.fetchId(), aggression.fetchSelfId()],
        'an endangered healer takes priority over the focused add chasing an archer');
    controlledMinion.impairments = { disabled: true };
    owner.backgroundRaidActionClaims.clear();
    tick(sessions[1], 29000);
    assert.deepEqual(casts.pop(), [offTank.fetchId(), focusMinion.fetchId(), aggression.fetchSelfId()],
        'leave sleeping or stunned adds under control');
    focusMinion.impairments = { rooted: true };
    tick(sessions[1], 35000);
    assert.equal(casts.length, 0, 'rooted adds do not need a chasing rescuer');
    attacks.length = 0;

    focusMinion.impairments = {};
    focusMinion.destId = 999;
    tick(sessions[1], 36000);
    assert.equal(casts.length, 0, 'do not taunt an add targeting somebody outside this party');
    attacks.length = 0;
    focusMinion.destId = damage.fetchId();
    offTank.unusable = true;
    tick(sessions[1], 37000);
    assert.equal(casts.length, 0, 'unavailable taunts must not block normal combat');
    assert.deepEqual(attacks.pop(), [offTank.fetchId(), focusMinion.fetchId()]);
    offTank.unusable = false;
    canCast = false;
    tick(sessions[1], 38000);
    assert.equal(casts.length, 0, 'silenced providers must fall back to weapon attacks');
    assert.deepEqual(attacks.pop(), [offTank.fetchId(), focusMinion.fetchId()]);
    canCast = true;
    boss.destId = damage.fetchId();
    tick(sessions[1], 39000);
    assert.deepEqual(casts.pop(), [offTank.fetchId(), focusMinion.fetchId(), aggression.fetchSelfId()],
        'an add rescue must not wait for the main tank to reacquire boss aggro');

    boss.destId = tank.fetchId();
    debuffer.unusable = false;
    debuffer.casting = true;
    owner.backgroundRaidActionClaims.clear();
    tick(sessions[1], 40000);
    assert.deepEqual(casts.pop(), [offTank.fetchId(), focusMinion.fetchId(), aggression.fetchSelfId()],
        'a provider already casting must not reserve the rescue ahead of an available ally');
    debuffer.casting = false;
    debuffer.unusable = true;
    offTank.impairments = { rooted: true };
    const originX = focusMinion.fetchLocX;
    focusMinion.fetchLocX = () => 700;
    owner.backgroundRaidActionClaims.clear();
    tick(sessions[1], 41000);
    assert.equal(casts.length, 0, 'an immobilized provider must not reserve an unreachable add');
    attacks.length = 0;
    focusMinion.fetchLocX = () => 500;
    tick(sessions[1], 42000);
    assert.deepEqual(casts.pop(), [offTank.fetchId(), focusMinion.fetchId(), aggression.fetchSelfId()],
        'an immobilized provider can still taunt an add within skill range');
    focusMinion.fetchLocX = originX;
    offTank.impairments = {};

    // Restore the ordinary roster for lifecycle/preparation cases below.
    boss.destId = tank.fetchId();
    delete focusMinion.destId;
    delete controlledMinion.destId;
    controlledMinion.impairments = {};
    damage.role = 'dps';
    controller.role = 'mage';
    debuffer.role = 'dps';
    debuffer.music = false;
    debuffer.unusable = false;
    tauntUsers.delete(debuffer);
    owner.backgroundRaidActionClaims.clear();

    damage.role = 'healer';
    damage.fetchMp = () => 50;
    tick(sessions[2], 43000);
    assert.equal(damage.seated, true, 'an idle raid healer regenerates seated while the tank keeps fighting');
    assert.equal(sessions[2].lastDecision.action, 'raid_healer_recovery');
    assert.equal(attacks.length, 0, 'the healer does not start a weapon cycle between heals');
    tick(sessions[2], 44000);
    assert.equal(damage.seated, true, 'the next tick does not stand and sit again');
    focusMinion.destId = damage.fetchId();
    tick(sessions[2], 45000);
    assert.equal(damage.seated, false, 'a healer immediately stands when an add attacks');
    assert.equal(attacks.length, 0, 'an attacked healer must not switch to the damage algorithm');
    damage.fetchMp = () => 100;
    tick(sessions[2], 46000);
    assert.equal(sessions[2].lastDecision.action, 'raid_healer_ready');
    assert.equal(attacks.length, 0, 'an autonomous raid healer also waits with full mana');
    attacks.length = 0;
    delete focusMinion.destId;
    damage.role = 'archer';
    damage.fetchMp = () => 30;
    controller.role = 'healer';
    controller.skillset.skills = [new Skill({ selfId: 1013, level: 1, passive: false, mp: 20, distance: 400, power: 49 })];
    tick(sessions[3], 46100);
    assert.deepEqual(casts.pop(), [controller.fetchId(), damage.fetchId(), 1013],
        'autonomous rechargers support a low-MP archer during boss combat');
    assert.equal(sessions[3].lastDecision.action, 'raid_recharge');
    let tankX = 650;
    patch(tank, 'fetchLocX', () => tankX);
    patch(tank, 'fetchHp', () => 84);
    controller.skillset.skills.push(new Skill({ selfId: 1011, level: 1, passive: false, mp: 20, distance: 600, power: 100 }));
    const healMoves = [];
    patch(controller, 'moveTo', move => healMoves.push(move));
    patch(ClassTactics, 'supportCrowdControl', () => null);
    patch(PvpTactics, 'support', realSupport);
    try {
        tick(sessions[3], 47500);
        assert.equal(casts.length, 0, 'an autonomous healer must recover contact with its wounded tank before Recharge');
        assert.equal(sessions[3].lastDecision.action, 'raid_heal_approach');
        assert.equal(healMoves[0].to.locX, tank.fetchLocX());
        tankX = 550;
        tick(sessions[3], 47800);
        assert.deepEqual(casts.pop(), [controller.fetchId(), tank.fetchId(), 1011],
            'an autonomous raid healer treats its tank below 85% as soon as the tank is in casting range');
    } finally { for (let i = 0; i < 5; i++) restores.pop()(); }
    controller.skillset.skills = [];
    controller.role = 'mage';
    damage.role = 'dps';
    damage.fetchMp = () => 100;

    // Defense must run before the active native attack-cycle guard.
    const ud = skill(110, 'ultimate_defense');
    patch(ClassTactics, 'selfAction', (member, options) => member === tank && options.raidBoss
        ? { skill: ud, target: tank } : null);
    tank.hitting = true;
    tick(owner, 46000);
    assert.deepEqual(casts.pop(), [tank.fetchId(), tank.fetchId(), ud.fetchSelfId()]);
    assert.equal(owner.lastDecision.action, 'raid_defense');
    restores.pop()();
    tank.hitting = false;

    sessions[2].hotRaidResurrectionRecovery = true;
    damage.fetchHp = () => 1;
    tick(sessions[2], 47000);
    assert.equal(sessions[2].lastDecision.action, 'raid_resurrection_recovery');
    assert.equal(attacks.length, 0, 'a newly resurrected DD must not run back into damage at 1 HP');
    damage.fetchHp = () => 700;
    let minimalPending = true;
    patch(Support, 'hasPendingAction', (_members, providers, options) => {
        if (!options?.raidRecovery) return false;
        assert(!providers.some(actor => actor.role === 'healer' || actor.role === 'tank'),
            'combat rebuff must not borrow the healer or main tank');
        return minimalPending;
    });
    patch(Support, 'nextPartyAction', (_members, _providers, options) => options.raidRecovery
        ? { provider: debuffer, target: damage, skill: skill(1068, 'might') } : null);
    patch(Support, 'queueSupportCast', () => {});
    tick(sessions[2], 48000);
    assert.equal(sessions[2].hotRaidResurrectionRecovery, false);
    assert.equal(sessions[2].lastDecision.action, 'raid_wait_minimal_rebuff');
    assert.equal(attacks.length, 0, 'the revived DD waits while its minimal buff is still pending');
    tick(sessions[1], 48001);
    assert.deepEqual(attacks.pop(), [offTank.fetchId(), focusMinion.fetchId()], 'healthy DDs keep fighting');
    tick(sessions[4], 48002);
    assert.deepEqual(casts.pop(), [debuffer.fetchId(), damage.fetchId(), 1068]);
    tick(sessions[2], 48003);
    assert.equal(attacks.length, 0, 'dispatching a buff is not proof it landed');
    minimalPending = false;
    tick(sessions[2], 48004);
    assert.deepEqual(attacks.pop(), [damage.fetchId(), focusMinion.fetchId()], 'minimal buffs are enough to rejoin');
    sessions[2].hotRaidNeedsRebuff = true;
    sessions[2].hotRaidRebuffUntil = 48008;
    minimalPending = true;
    tick(sessions[2], 48008);
    assert.equal(sessions[2].hotRaidNeedsRebuff, false);
    assert.deepEqual(attacks.pop(), [damage.fetchId(), focusMinion.fetchId()], 'a busy buffer cannot stall the DD indefinitely');
    restores.pop()(); restores.pop()(); restores.pop()();
    attacks.length = 0;
    damage.fetchHp = () => 100;

    const song = skill(264, 'song_of_earth');
    patch(Support, 'nextPartyAction', (_members, _providers, options) => options.musicOnly
        ? { provider: offTank, target: offTank, skill: song, effect: 'song_of_earth' } : null);
    patch(Support, 'queueSupportCast', () => {});
    offTank.role = 'buffer'; offTank.music = true;
    tick(sessions[1], 49000);
    assert.deepEqual(casts.pop(), [offTank.fetchId(), offTank.fetchId(), song.fetchSelfId()]);
    assert.equal(sessions[1].lastDecision.action, 'raid_rebuff');
    tick(sessions[2], 49001);
    assert.deepEqual(attacks.pop(), [damage.fetchId(), focusMinion.fetchId()], 'music renewal must not pause another DD');
    offTank.role = 'tank'; offTank.music = false;
    restores.pop()(); restores.pop()();

    sessions[2].hotRaidCasualtyAt = 10006;
    tick(sessions[2], 10006);
    assert.equal(sessions[2].lastDecision.action, 'raid_casualty_out',
        'a tolerated damage casualty must stay out after its town respawn instead of dragging the raid formation');
    assert.equal(attacks.length, 0);

    incoming = null;
    owner.backgroundHuntTarget = boss;
    owner.raidPreparationComplete = false;
    owner.raidPreparationReadyAt = 0;
    tick(sessions[0], 11000);
    assert.equal(sessions[0].lastDecision.action, 'raid_wait_preparation',
        'a raid pull must wait through a stable party-wide preparation window');
    assert.equal(owner.backgroundHuntTarget, null,
        'the preparation barrier must clear a prematurely selected raid target');
    assert.equal(attacks.length, 0);
    owner.backgroundHuntTarget = boss;
    tick(sessions[0], 12501);
    assert.equal(owner.raidPreparationComplete, true,
        'the raid may open only after the support plan stays empty for the settle window');

    // A raid admitted with tank/healer/shot forecasts must not be refused by
    // the ordinary no-healing pull estimate when selecting its native target.
    const Matchup = invoke('GameServer/Bot/AI/BotTargetMatchup');
    const Spots = invoke('GameServer/Bot/AI/SpotService');
    const Visibility = invoke('GameServer/Bot/AI/BotHuntingVisibility');
    patch(Matchup, 'actorProfiles', () => []);
    patch(Matchup, 'targetView', () => ({}));
    let ordinaryChecks = 0;
    patch(Matchup, 'pullVerdict', () => { ordinaryChecks++; return { eligible: false }; });
    patch(Spots, 'livePull', () => 1);
    patch(Visibility, 'select', (_owner, _key, _actor, candidates) => ({ candidate: candidates[0], pending: false }));
    patch(Visibility, 'canSee', () => true);
    owner.backgroundHuntTarget = null;
    owner.nextBackgroundTargetScanAt = 0;
    attacks.length = 0;
    tick(owner, 13000);
    assert.deepEqual(attacks.pop(), [tank.fetchId(), boss.fetchId()],
        'an admitted raid must select its boss even when a no-healing hunt estimate refuses it');
    assert.equal(ordinaryChecks, 0);

    const raidObjective = party.stats.objective;
    party.stats.objective = null;
    owner.backgroundHuntTarget = null;
    owner.nextBackgroundTargetScanAt = 0;
    patch(World, 'fetchNpcsInRadius', () => [fieldMob]);
    tick(owner, 15000);
    assert.equal(attacks.length, 0, 'ordinary hunting must retain its survival gate');
    assert(ordinaryChecks > 0);

    party.stats.objective = raidObjective;
    owner.nextBackgroundTargetScanAt = 0;
    const foreignBoss = actor(999, null, 'Boss');
    patch(World, 'fetchNpcsInRadius', () => [foreignBoss]);
    tick(owner, 17000);
    assert.equal(attacks.length, 0, 'the raid estimate cannot authorize another boss');
    for (let count = 0; count < 8; count++) restores.pop()();
    owner.backgroundHuntTarget = boss;

    // Orfen can start at any field point and return there after a lair heal.
    // A raid gathered at the catalogue's first point must find the live boss.
    const beforePursuit = restores.length;
    const Index = invoke('GameServer/World/RaidEntityIndex');
    const moves = [];
    let bossX = 5000;
    patch(Index, 'bossByTemplateId', (_world, id) => id === 12169 ? boss : null);
    patch(boss, 'fetchLocX', () => bossX);
    patch(tank, 'moveTo', data => moves.push(data.to));
    patch(Restrictions, 'canMove', () => true);
    party.stats.objective = { sourceKind: 'raid', raidBossTemplateId: 12169 };
    owner.raidPreparationComplete = true;
    try {
        for (const [lair, x] of [[false, 5000], [true, 11000], [false, 7000]]) {
            boss.grandBossLair = lair;
            bossX = x;
            owner.backgroundHuntTarget = null;
            tick(owner, 20000);
            assert.equal(moves.pop()?.locX, x, 'pursue the authoritative Orfen position at initial spawn, retreat and return');
            assert.equal(owner.lastDecision.action, 'raid_follow_orfen');
        }
    } finally {
        while (restores.length > beforePursuit) restores.pop()();
        party.stats.objective = raidObjective;
        delete boss.grandBossLair;
    }

    // The servitor has its own native attack loop, even while its owner casts.
    const SummonControl = invoke('GameServer/Npc/SummonControl');
    const servitor = {
        controlMode: 'attack', attackTargetId: controlledMinion.fetchId(),
        fetchOwnerId: () => damage.fetchId(), isDead: () => false,
        automation: { scheduleAction() {} }
    };
    patch(SummonControl, 'stop', (_session, pet) => { pet.attackTargetId = null; });
    patch(SummonControl, 'startFollowOwner', (_session, _owner, pet) => { pet.controlMode = 'follow'; });
    damage.summon = servitor;
    damage.casting = true;
    delete sessions[2].hotRaidCasualtyAt;
    controlledMinion.impairments = { disabled: true };
    tick(sessions[2], 12502);
    assert.equal(servitor.controlMode, 'follow',
        'a casting owner must still stop its servitor from breaking control on a non-final add');
    assert.equal(servitor.attackTargetId, null);
    assert.equal(damage.casting, true, 'servitor cleanup must preserve the owner native cast');

    // Raid Recharge: allow recharging OOM mages when a wounded tank (>50% HP) is already
    // covered by another healer in RaidHealQueue, and align Recharge MP reserve (35%) with
    // optional boss debuffs so EE/SE never skips Recharge only to cast boss debuffs.
    const beforeRecharge = restores.length;
    try {
        const PartyRaidCombat = invoke('GameServer/Bot/AI/PartyRaidCombat');
        const SkillRules = invoke('GameServer/Skills/C4SkillRules');
        const Automation = invoke('GameServer/Automation');
        const Geodata = invoke('GameServer/Geodata/GeodataEngine');
        const Feedback = invoke('GameServer/Bot/AI/BotActionFeedback');
        const RaidHealQueue = invoke('GameServer/Bot/AI/RaidHealQueue');

        const makeRaidActor = (id, classId, { hp = 3000, maxHp = 3000, mp = 1000, maxMp = 1000 } = {}) => {
            let curHp = hp;
            let curMp = mp;
            let seated = false;
            let animated = false;
            const moves = [];
            return {
                fetchId: () => id,
                fetchName: () => `headless-char-${id}`,
                fetchClassId: () => classId,
                fetchLevel: () => 58,
                fetchHp: () => curHp,
                fetchMaxHp: () => maxHp,
                setHp: (v) => { curHp = v; },
                fetchMp: () => curMp,
                fetchMaxMp: () => maxMp,
                setMp: (v) => { curMp = v; },
                fetchLocX: () => 1000,
                fetchLocY: () => 1000,
                fetchLocZ: () => 0,
                fetchDestId: () => null,
                isDead: () => false,
                canUseSkill: () => true,
                select: () => {},
                unselect: () => {},
                moves,
                moveTo: (move) => { moves.push(move); },
                effects: {},
                state: {
                    fetchDead: () => false,
                    fetchCasts: () => false,
                    fetchHits: () => false,
                    fetchTowards: () => false,
                    fetchSeated: () => seated,
                    setSeated: (v) => { seated = v; },
                    fetchSit: () => seated,
                    fetchAnimated: () => animated,
                    setAnimated: (v) => { animated = v; }
                },
                automation: {
                    abortAll: () => {},
                    replenishVitals: () => {}
                },
                attack: { activeCast: null }
            };
        };
        const makeRaidSession = (memberActor) => ({
            actor: memberActor,
            botSession: true,
            dataSendToMe: () => {},
            dataSendToOthers: () => {},
            dataSendToMeAndOthers: () => {}
        });

        const rechargeSkill = {
            fetchSelfId: () => 1013,
            fetchName: () => 'Recharge',
            fetchTargetKind: () => 'friendly',
            fetchSkillType: () => SkillRules.MANA_RECHARGE,
            fetchDistance: () => 400,
            fetchConsumedMp: () => 60,
            fetchConsumedHp: () => 0,
            fetchPower: () => 100,
            fetchPassive: () => false,
            fetchSemantic: () => ({ skillType: SkillRules.MANA_RECHARGE, target: 'friendly', manaPower: 100 })
        };
        const healSkill = {
            fetchSelfId: () => 1217,
            fetchName: () => 'Greater Heal',
            fetchTargetKind: () => 'friendly',
            fetchSkillType: () => SkillRules.HEAL,
            fetchDistance: () => 600,
            fetchConsumedMp: () => 50,
            fetchPower: () => 500,
            fetchSemantic: () => ({ skillType: SkillRules.HEAL, target: 'friendly' })
        };
        const windShackle = {
            fetchSelfId: () => 1206,
            fetchName: () => 'Wind Shackle',
            fetchTargetKind: () => 'enemy',
            fetchDistance: () => 600,
            fetchConsumedMp: () => 40,
            fetchSemantic: () => ({ skillType: SkillRules.EFFECT, effectType: 'debuff', effect: 'wind_shackle', target: 'enemy' })
        };

        patch(Roles, 'inferRole', realInferRole);
        patch(Roles, 'isPartyMusicFighter', realIsPartyMusicFighter);
        patch(SkillCapabilities, 'manaRechargeSkill', (a) => (a.fetchClassId() === 30 ? rechargeSkill : null));
        patch(SkillCapabilities, 'healSkills', (a) => ([16, 30].includes(a.fetchClassId()) ? [healSkill] : []));
        patch(SkillCapabilities, 'healSkill', (a) => ([16, 30].includes(a.fetchClassId()) ? healSkill : null));
        patch(ClassTactics, 'supportCrowdControl', () => null);
        patch(ClassTactics, 'raidDebuffAction', (a, targets) => (
            a.fetchClassId() === 30 && (a.fetchMp() - 40) / a.fetchMaxMp() >= 0.35
                ? { skill: windShackle, target: targets[0], reason: 'weaken_raid_target' }
                : null
        ));
        patch(Restrictions, 'canMove', () => true);
        patch(PvpTactics, 'followSummon', () => {});
        patch(Automation, 'needsGeodataApproach', () => false);
        patch(Geodata, 'canWalkStraight', () => true);
        patch(Feedback, 'blocked', () => false);
        patch(Awareness, 'underDirectNpcAttack', () => false);

        const raidTank = makeRaidSession(makeRaidActor(101, 5, { hp: 3000, maxHp: 3000 }));
        const raidBishop = makeRaidSession(makeRaidActor(102, 16, { hp: 2000, maxHp: 2000 }));
        const raidEe = makeRaidSession(makeRaidActor(103, 30, { mp: 1000, maxMp: 1000 }));
        const raidMage = makeRaidSession(makeRaidActor(104, 27, { mp: 100, maxMp: 1000 }));
        const raidBoss = {
            fetchId: () => 9999,
            fetchSelfId: () => 25001,
            fetchHp: () => 50000,
            fetchMaxHp: () => 100000,
            fetchLocX: () => 1050,
            fetchLocY: () => 1000,
            fetchLocZ: () => 0,
            fetchDestId: () => raidTank.actor.fetchId(),
            isDead: () => false,
            state: { fetchDead: () => false }
        };
        const raidMembers = [raidTank, raidBishop, raidEe, raidMage];
        const rechargeCasts = [];
        const raidGenerics = {
            skillExec: (s, _actor, data) => rechargeCasts.push({ casterId: s.actor.fetchId(), targetId: data.id, skillId: data.selfId })
        };
        const raidAi = { executeCombat: () => {} };
        const runEeTick = (at) => PartyRaidCombat.tick(raidEe, raidEe.actor, raidGenerics, raidAi, {
            owner: raidTank,
            supportOwner: raidTank,
            members: raidMembers,
            near: raidMembers,
            supportMembers: raidMembers,
            raidPlan: { boss: raidBoss, minions: [], focusMinion: null },
            raidTank,
            supportAnchor: raidTank
        }, at);

        // Positive control: tank at 100% HP, EE at 100% MP -> EE recharges the OOM mage.
        runEeTick(10000);
        assert.equal(raidEe.lastDecision?.action, 'raid_recharge',
            'Positive control: EE recharges OOM mage when tank is at 100% HP and EE at 100% MP');
        assert.equal(rechargeCasts[0]?.skillId, 1013);
        assert.equal(rechargeCasts[0]?.targetId, raidMage.actor.fetchId());

        // Regression 1: Tank at 80% HP (< 85%) WITH Bishop actively casting Greater Heal on tank
        // -> EE must recharge the OOM mage instead of casting Wind Shackle on the boss.
        rechargeCasts.length = 0;
        raidTank.backgroundRaidActionClaims?.clear();
        raidTank.actor.setHp(2400); // 80% HP
        raidBishop.actor.state.fetchCasts = () => true;
        raidBishop.actor.attack.activeCast = { target: raidTank.actor, skill: healSkill, landsAt: 21500 };
        assert.equal(RaidHealQueue.incoming(raidMembers, raidTank.actor, 20000).length, 1,
            'Fixture check: Bishop heal is actively incoming on tank');
        runEeTick(20000);
        assert.equal(raidEe.lastDecision?.action, 'raid_recharge',
            `EE must recharge OOM mage when tank (80% HP) is already covered by another healer, instead of '${raidEe.lastDecision?.action}'`);
        assert.equal(rechargeCasts[0]?.skillId, 1013);
        assert.equal(rechargeCasts[0]?.targetId, raidMage.actor.fetchId());

        // Safety negative control 1: Tank at rescue HP (50% <= RAID_TANK_RESCUE_AT) blocks Recharge
        // even when Bishop has an incoming heal.
        rechargeCasts.length = 0;
        raidTank.backgroundRaidActionClaims?.clear();
        raidTank.actor.setHp(1500); // 50% HP (rescue threshold)
        assert.equal(PartyRaidCombat.rechargeParty(raidEe, raidEe.actor, raidGenerics, {
            owner: raidTank, members: raidMembers, anchor: raidTank.actor,
            anchorHealBelow: invoke('GameServer/Bot/AI/PartyHealPolicy').RAID_TANK_HEAL_BELOW,
            underAttack: false
        }, 20500), false, 'EE must NOT recharge during tank rescue emergency (<= 50% HP)');
        assert.equal(rechargeCasts.length, 0);

        // Safety negative control 2: Tank at 80% HP with NO incoming heal still blocks Recharge.
        rechargeCasts.length = 0;
        raidTank.backgroundRaidActionClaims?.clear();
        raidTank.actor.setHp(2400); // 80% HP
        raidBishop.actor.state.fetchCasts = () => false;
        raidBishop.actor.attack.activeCast = null;
        assert.equal(PartyRaidCombat.rechargeParty(raidEe, raidEe.actor, raidGenerics, {
            owner: raidTank, members: raidMembers, anchor: raidTank.actor,
            anchorHealBelow: invoke('GameServer/Bot/AI/PartyHealPolicy').RAID_TANK_HEAL_BELOW,
            underAttack: false
        }, 21000), false, 'EE must NOT recharge when tank is below 85% HP with no incoming heal');
        assert.equal(rechargeCasts.length, 0);

        // Safety negative control 2b: Tank at 80% HP WITH Bishop heal incoming still blocks
        // walking out of position (raid_recharge_approach) for an out-of-range mage;
        // paired positive control proves the same fixture approaches at 100% tank HP.
        raidBishop.actor.state.fetchCasts = () => true;
        raidBishop.actor.attack.activeCast = { target: raidTank.actor, skill: healSkill, landsAt: 23500 };
        const origMageX = raidMage.actor.fetchLocX;
        raidMage.actor.fetchLocX = () => 1600;
        raidEe.actor.moves.length = 0;
        assert.equal(PartyRaidCombat.rechargeParty(raidEe, raidEe.actor, raidGenerics, {
            owner: raidTank, members: raidMembers, anchor: raidTank.actor,
            anchorHealBelow: invoke('GameServer/Bot/AI/PartyHealPolicy').RAID_TANK_HEAL_BELOW,
            underAttack: false
        }, 22000), false, 'EE must NOT start raid_recharge_approach while tank is below 85% HP');
        assert.equal(raidEe.actor.moves.length, 0);
        raidTank.actor.setHp(3000); // 100% HP positive control on exact same fixture
        assert.equal(PartyRaidCombat.rechargeParty(raidEe, raidEe.actor, raidGenerics, {
            owner: raidTank, members: raidMembers, anchor: raidTank.actor,
            anchorHealBelow: invoke('GameServer/Bot/AI/PartyHealPolicy').RAID_TANK_HEAL_BELOW,
            underAttack: false
        }, 22500), true, 'Positive control: EE starts raid_recharge_approach on the same fixture when tank is at 100% HP');
        assert.equal(raidEe.lastDecision?.action, 'raid_recharge_approach');
        assert.equal(raidEe.actor.moves.length, 1);
        raidMage.actor.fetchLocX = origMageX;
        raidBishop.actor.state.fetchCasts = () => false;
        raidBishop.actor.attack.activeCast = null;

        // Regression 2: Tank at 100% HP, EE at 55% MP (above 35% reserve, below old 60% reserve)
        // -> EE must recharge the OOM mage rather than skipping Recharge to debuff the boss.
        rechargeCasts.length = 0;
        raidTank.backgroundRaidActionClaims?.clear();
        raidTank.actor.setHp(3000);
        raidEe.actor.setMp(550); // 55% MP
        runEeTick(30000);
        assert.equal(raidEe.lastDecision?.action, 'raid_recharge',
            `EE at 55% MP must recharge OOM mage rather than falling through to '${raidEe.lastDecision?.action}'`);
        assert.equal(rechargeCasts[0]?.skillId, 1013);

        // Regression 3 (seated/animated stand-up race for Recharge):
        // A seated EE stands up first without dispatching Recharge, setting a claim, debuffing, or re-sitting,
        // waits through the stand-up animation, and dispatches Recharge cleanly once standing.
        rechargeCasts.length = 0;
        raidTank.backgroundRaidActionClaims?.clear();
        raidEe.lastDecision = null;
        raidEe.actor.state.setSeated(true);
        raidEe.actor.state.setAnimated(false);
        try {
            runEeTick(35000);
            assert.equal(raidEe.actor.state.fetchSeated(), false, 'seated EE stands up before casting Recharge');
            assert.equal(raidEe.actor.state.fetchAnimated(), true, 'stand-up animation starts cleanly');
            assert.equal(rechargeCasts.length, 0, 'seated EE must not cast Recharge or debuff while standing up');
            assert.equal(raidTank.backgroundRaidActionClaims?.size || 0, 0, 'seated EE must not claim Recharge target before standing');
            assert.notEqual(raidEe.lastDecision?.action, 'raid_debuff');
            assert.notEqual(raidEe.lastDecision?.action, 'raid_healer_recovery');

            runEeTick(36000);
            assert.equal(raidEe.actor.state.fetchSeated(), false, 'standing EE must not re-sit while animating');
            assert.equal(rechargeCasts.length, 0, 'EE must wait for stand-up animation before casting Recharge');
            assert.equal(raidTank.backgroundRaidActionClaims?.size || 0, 0);

            clearTimeout(raidEe.actor.postureTimer);
            raidEe.actor.state.setAnimated(false);
            runEeTick(37500);
            assert.equal(raidEe.lastDecision?.action, 'raid_recharge', 'once standing, EE dispatches Recharge cleanly');
            assert.equal(rechargeCasts[0]?.skillId, 1013);
            assert.equal(rechargeCasts[0]?.targetId, raidMage.actor.fetchId());
        } finally {
            clearTimeout(raidEe.actor.postureTimer);
            raidEe.actor.state.setSeated(false);
            raidEe.actor.state.setAnimated(false);
        }

        // Safety negative control 3: EE below post-cost 35% MP reserve skips Recharge to preserve emergency heal MP.
        rechargeCasts.length = 0;
        raidTank.backgroundRaidActionClaims?.clear();
        raidEe.actor.setMp(380); // 38% MP -> post-cost 32% < 35%
        runEeTick(40000);
        assert.equal(raidEe.lastDecision?.action, 'raid_healer_recovery',
            'EE below post-cost 35% MP reserve must preserve emergency heal MP and recover instead of recharging');
        assert.equal(rechargeCasts.length, 0);
        clearTimeout(raidEe.actor.postureTimer);
    } finally {
        while (restores.length > beforeRecharge) restores.pop()();
    }

    console.log('Hot bot-clan raid tank, focus, control and debuff tactics passed');
} finally {
    restores.reverse().forEach((restore) => restore());
}
