const assert = require('node:assert/strict');
require('../src/Global');

const World = invoke('GameServer/World/World');
const { insertSession, registerSessions } = require('./helpers/worldSessions');
const Manager = invoke('GameServer/Bot/BotManager');
const Raid = invoke('GameServer/Bot/AI/PlayerPartyRaid');
const Safety = invoke('GameServer/Bot/AI/BotRaidSafety');
const Revival = invoke('GameServer/Bot/AI/PartyRevivalService');
const Tactics = invoke('GameServer/Bot/AI/BotPvpTactics');
const Threats = invoke('GameServer/Bot/AI/BotPvpThreats');
const Effects = invoke('GameServer/Effects/EffectStore');
const Visibility = invoke('GameServer/Bot/AI/BotHuntingVisibility');
const Geodata = invoke('GameServer/Geodata/GeodataEngine');
const ClassTactics = invoke('GameServer/Bot/AI/PartyClassTactics');
const Skill = invoke('GameServer/Model/Skill');
const Revive = invoke('GameServer/Actor/Generics/Revive');
const Support = invoke('GameServer/Bot/AI/BotSupportPlanner');
const Pulling = invoke('GameServer/Bot/AI/PartyPulling');

const restores = [];
function patch(object, key, value) {
    const old = object[key];
    restores.push(() => { object[key] = old; });
    object[key] = value;
}
function actor(id, classId = 1) {
    const a = { hp: 1000, mp: 1000, x: 0, y: 0, z: 0, dead: false, level: 40, destId: null, skills: [],
        fetchId: () => id, fetchSelfId: () => id, fetchName: () => `member_${id}`,
        fetchClassId: () => classId, fetchLevel: () => a.level, fetchIsOnline: () => a.online !== false,
        fetchLocX: () => a.x, fetchLocY: () => a.y, fetchLocZ: () => a.z,
        fetchHp: () => a.hp, fetchMaxHp: () => 1000, fetchMp: () => a.mp, fetchMaxMp: () => 1000,
        fetchPDef: () => 100, fetchClanId: () => 0, fetchHead: () => 0,
        fetchDestId: () => a.destId, fetchAttackable: () => !!a.npc,
        fetchIsRaidBoss: () => !!a.boss, isDead: () => a.dead, canUseSkill: () => true,
        select({ id: target }) { a.destId = target; }, unselect() { a.destId = null; },
        clearDestId() { a.destId = null; },
        setHp(hp) { a.hp = hp; }, refreshVitalsRegeneration() {},
        moveTo(data) { a.moves.push(data); }, moves: [],
        backpack: { fetchTotalWeaponKind: () => 'Weapon.Sword', fetchEquippedArmors: () => [], fetchItems: () => [] },
        skillset: { fetchSkill: id => a.skills.find(s => s.fetchSelfId() === id), fetchSkills: () => a.skills,
            get skills() { return a.skills; } },
        automation: { fetchDestId: () => a.actionTarget, replenishVitals() {}, stopReplenish() {},
            abortAll() { a.moving = false; a.hitting = false; }, scheduleAction(_s, _a, target, _range, callback) {
                a.actionTarget = target.fetchId(); a.scheduled = callback;
            } },
        attack: { abortCast() { a.casting = false; }, clearTimers() {}, resetQueuedEvent() {},
            remoteHit() { a.casting = true; } },
        state: { fetchDead: () => a.dead, setDead(v) { a.dead = v; },
            fetchHits: () => !!a.hitting, setHits(v) { a.hitting = v; },
            fetchCasts: () => !!a.casting, setCasts(v) { a.casting = v; },
            fetchTowards: () => !!a.moving, fetchSeated: () => !!a.seated, setSeated(v) { a.seated = v; },
            fetchCombats: () => !!a.combats, fetchAnimated: () => false, setAnimated() {} }
    };
    return a;
}
function session(a, owner = null) {
    const s = { actor: a, accountId: owner ? `bot_${a.fetchId()}` : 'player_raid',
        plan: 'following', dataSendToOthers() {}, dataSendToMeAndOthers() {}, dataSendToMe() {} };
    a.session = s;
    if (owner) Object.assign(s, { partyCompanion: true, followPlayerSession: owner });
    return s;
}
const realSupport = Tactics.support;
const realRevival = Revival.tick;
function fixture(playerClass = 12) {
    const owner = session(actor(1, playerClass));
    const tank = session(actor(2, 5), owner);
    const damage = session(actor(3, 1), owner);
    const healer = session(actor(4, 15), owner);
    const boss = actor(900); boss.boss = true; boss.npc = true; boss.x = 100;
    const add = actor(901); add.npc = true; add.minionBossObjectId = 900; add.x = 120;
    const second = actor(902); second.npc = true; second.minionBossObjectId = 900; second.x = 140;
    const field = actor(899); field.npc = true; field.x = 80;
    owner.actor.destId = boss.fetchId();
    const sessions = [owner, tank, damage, healer];
    registerSessions(sessions); Manager.sessions = sessions.slice(1);
    World.npc = { spawns: [boss, add, second, field] };
    World.fetchNpcsInRadius = () => World.npc.spawns;
    const attacks = [], casts = [];
    const generics = { skillExec(s, _a, data) { casts.push({ s, ...data }); } };
    const ai = { executeCombat(s, a, target, _g, options) {
        attacks.push({ s, target, options }); a.hitting = true;
    } };
    Tactics.support = () => false;
    Revival.tick = () => ({ handled: false });
    const tick = (s, now = Date.now()) => Raid.tick(s, s.actor, generics, ai, now);
    return { owner, tank, damage, healer, boss, add, second, field, sessions, attacks, casts, generics, ai, tick };
}
function commandParty(f) {
    f.owner.actor.fetchClanId = () => 77;
    patch(invoke('GameServer/Clan/ClanService'), 'findById', id => id === 77 ? { leaderId: f.owner.actor.fetchId() } : null);
    const extra = session(actor(21, 5));
    const mage = session(actor(22, 12), extra);
    const healer = session(actor(23, 15), extra);
    Object.assign(extra, { partyCompanion: true, followPlayerSession: extra });
    const group = { active: true, number: 1, commander: f.owner, commanderActor: f.owner.actor,
        owner: extra, leaderAssigned: true, movement: 'follow', members: new Set([extra, mage, healer]) };
    f.owner.commandParties = new Map([[1, group]]);
    for (const member of group.members) { member.clanCommandParty = group; f.sessions.push(insertSession(member)); Manager.sessions.push(member); }
    return { group, extra, mage, healer };
}
try {
    patch(World, 'user', {}); patch(World, 'npc', {}); patch(World, 'fetchNpcsInRadius', () => []);
    patch(Manager, 'sessions', []);
    patch(Tactics, 'support', () => false); patch(Revival, 'tick', () => ({ handled: false }));
    patch(Visibility, 'canSee', () => true);
    patch(Threats, 'context', () => ({ threats: [] }));

    for (const [classId, skillId] of [[21, 264], [34, 271]]) {
        const f = fixture(24);
        const musician = session(actor(5, classId), f.owner);
        const music = new Skill({ selfId: skillId, level: 1, passive: false, mp: 60, distance: 1000 });
        musician.actor.skills = [music];
        musician.actor.hitting = true;
        f.sessions.push(insertSession(musician));
        Manager.sessions.push(musician);
        f.boss.destId = f.tank.actor.fetchId();
        let missing = true;
        const queued = [];
        patch(Support, 'nextPartyAction', (recipients, providers, options) => {
            assert.equal(options.musicOnly, true);
            assert.equal(options.allowAttackInterrupt, true);
            assert(recipients.some(member => member.actor === f.owner.actor), 'Party music must include the player');
            assert(!providers.includes(f.tank.actor) && !providers.includes(f.healer.actor),
                'Music renewal must not interrupt the main tank or healer');
            return missing && providers.includes(musician.actor)
                ? { provider: musician.actor, target: musician.actor, skill: music } : null;
        });
        patch(Support, 'queueSupportCast', (provider, action) => queued.push({ provider, action }));
        try {
            f.tick(f.damage);
            assert.equal(f.attacks.at(-1).s, f.damage, 'A pending song or dance must not pause other DDs');
            f.tick(musician);
            assert.equal(f.casts.at(-1).selfId, skillId, 'An attacking singer or dancer must renew expired music');
            assert.equal(musician.actor.hitting, false, 'Stop the native weapon cycle before casting music');
            assert.equal(queued.at(-1).provider, musician, 'Music must use the native support reservation');
            assert.equal(musician.lastDecision.action, 'raid_rebuff');
            musician.actor.casting = true;
            const casts = f.casts.length;
            f.tick(musician);
            assert.equal(f.casts.length, casts, 'An active music cast must not restart each AI tick');
            musician.actor.casting = false;
            missing = false;
            f.tick(musician);
            assert.equal(f.attacks.at(-1).s, musician, 'After renewing music the fighter must resume combat');
        } finally { restores.pop()(); restores.pop()(); }
    }

    for (const playerClass of [0, 1, 9, 12, 15, 21, 52]) {
        const f = fixture(playerClass);
        f.tank.actor.skills = [new Skill({ selfId: 28, level: 1, passive: false, mp: 10, distance: 600 })];
        f.tick(f.damage);
        assert.equal(f.attacks.length, 0, 'a damage bot must wait for actual tank aggro for every player class');
        assert.equal(f.owner.partyRaidEngagement.mainTankId, f.tank.actor.fetchId());
        assert.equal(f.owner.partyPullState.type, 'raid');
        assert.deepEqual(f.owner.partyPullState.origin, { locX: 0, locY: 0, locZ: 0 });
        f.tick(f.tank);
        assert.equal(f.casts[0].selfId, 28, 'only the main tank opens with aggression');
        f.tick(f.damage);
        assert.equal(f.attacks.length, 0, 'issuing the taunt does not prove it landed');
        f.boss.destId = f.tank.actor.fetchId();
        f.tick(f.damage);
        assert.equal(f.attacks.at(-1).target, f.add);
        f.tick(f.damage);
        assert.equal(f.attacks.length, 1, 'a native attack cycle must not restart on every tick');
        f.boss.destId = f.damage.actor.fetchId();
        f.tick(f.damage);
        assert.equal(f.damage.actor.hitting, false, 'the bot that overaggroed must stop adding damage');
        f.owner.backgroundRaidActionClaims.clear();
        f.tick(f.tank);
        assert.equal(f.casts.at(-1).id, f.boss.fetchId(), 'main tank retakes boss rather than chasing the add');
    }

    {
        const f = fixture();
        f.boss.destId = f.tank.actor.fetchId();
        f.healer.actor.skills = [new Skill({ selfId: 1177, level: 1, passive: false, mp: 10, distance: 600 })];
        f.tick(f.healer);
        assert.equal(f.healer.lastDecision.action, 'raid_healer_ready');
        assert.equal(f.attacks.length + f.casts.length, 0, 'full mana must not cause a healer to attack with Wind Strike');
        f.healer.actor.skills.push(new Skill({ selfId: 1069, level: 1, passive: false, mp: 10, distance: 600 }));
        f.add.x = 1000; f.second.x = 1100;
        f.tick(f.healer);
        assert.equal(f.casts.length, 0, 'a healer must not chase distant adds to cast Sleep');
        assert.equal(f.healer.lastDecision.action, 'raid_healer_ready');
        f.healer.actor.skills.pop(); f.add.x = 120; f.second.x = 140;
        f.healer.actor.hitting = true;
        f.healer.currentTargetId = f.add.fetchId(); f.healer.actor.destId = f.add.fetchId();
        f.healer.actor.seated = true; f.healer.actor.x = 1100;
        f.tick(f.healer);
        assert.equal(f.healer.actor.hitting, false, 'a stale healer weapon cycle must be canceled');
        assert.equal(f.healer.actor.seated, false, 'a healer stands before returning to the tank');
        assert.equal(f.healer.lastDecision.action, 'raid_heal_approach');
        assert.equal(f.healer.actor.moves.at(-1).to.locX, f.tank.actor.x);
        f.healer.actor.moving = true;
        const routes = f.healer.actor.moves.length;
        f.tick(f.healer);
        assert.equal(f.healer.actor.moving, true, 'support movement must not be canceled by the shared combat tick');
        assert.equal(f.healer.actor.moves.length, routes);
        f.healer.actor.x = 0; f.healer.actor.moving = false; f.healer.actor.mp = 500;
        f.add.destId = f.healer.actor.fetchId();
        f.tick(f.healer);
        assert.equal(f.healer.actor.seated, false, 'an attacked healer must not sit');
        assert.equal(f.attacks.length, 0, 'an unsafe recovery position must not fall through to damage');
        f.add.destId = null;
        f.tick(f.healer);
        assert.equal(f.healer.actor.seated, true);
        f.healer.actor.mp = 1000;
        f.tick(f.healer);
        assert.equal(f.healer.actor.seated, false);
        assert.equal(f.healer.lastDecision.action, 'raid_healer_ready');
        assert.equal(f.attacks.length, 0);
    }
    {
        const f = fixture(12);
        const archer = session(actor(5, 9), f.owner);
        const secondHealer = session(actor(6, 30), f.owner);
        [archer, secondHealer].forEach(member => { f.sessions.push(insertSession(member)); Manager.sessions.push(member); });
        const recharge = new Skill({ selfId: 1013, level: 1, passive: false, mp: 100, distance: 400, power: 49 });
        f.healer.actor.skills = [recharge, new Skill({ selfId: 1011, level: 1, passive: false, mp: 30, distance: 600 })];
        secondHealer.actor.skills = [recharge];
        secondHealer.actor.mp = 150;
        archer.actor.mp = 280;
        f.owner.actor.mp = 380;
        f.boss.destId = f.tank.actor.fetchId();
        f.tank.actor.hp = 400;
        Tactics.support = realSupport;
        const now = Date.now();
        f.tick(f.healer, now);
        assert.equal(f.casts.at(-1).selfId, 1011, 'HP healing comes before raid Recharge');
        f.tank.actor.hp = 1000;
        f.tick(f.healer, now + 251);
        assert.equal(f.casts.at(-1).id, secondHealer.actor.fetchId(), 'a drained healer gets mana first');
        secondHealer.actor.mp = 1000;
        archer.actor.hitting = true;
        f.tick(f.healer, now + 252);
        assert.equal(f.casts.at(-1).id, archer.actor.fetchId(), 'the lowest-MP ranged DD gets Recharge');
        assert.equal(f.healer.lastDecision.action, 'raid_recharge');
        assert.equal(archer.actor.hitting, true, 'support leaves the recipient’s attack cycle running');
        f.healer.actor.attack.activeCast = { skill: recharge, target: archer.actor };
        f.healer.actor.casting = true;
        f.tick(secondHealer, now + 1500);
        assert.equal(f.casts.at(-1).id, f.owner.actor.fetchId(), 'another recharger skips the in-flight target');
        f.healer.actor.casting = false;
        secondHealer.actor.mp = 400;
        const count = f.casts.length;
        f.tick(secondHealer, now + 3000);
        assert.equal(f.casts.length, count, 'Recharge keeps the casting healer’s MP reserve after the cost');
        secondHealer.actor.mp = 1000;
        f.tick(secondHealer, now + 3100);
        assert.equal(secondHealer.actor.seated, false, 'a seated recharger stands up before casting Recharge');
        assert.equal(f.casts.length, count, 'standing up does not dispatch Recharge on the same tick');
        f.tick(secondHealer, now + 3101);
        assert.equal(f.casts.at(-1).id, archer.actor.fetchId(), 'an interrupted cast releases its recipient');
        clearTimeout(secondHealer.actor.postureTimer);
        archer.actor.level = f.boss.level = 60;
        f.tick(secondHealer, now + 5500);
        assert.equal(f.casts.at(-1).id, f.owner.actor.fetchId(), 'skip Recharge targets that would gain zero MP at their level');
    }
    {
        const f = fixture(9);
        f.healer.actor.skills = [new Skill({ selfId: 1013, level: 1, passive: false, mp: 100, distance: 400, power: 49 })];
        f.owner.actor.mp = 300;
        f.owner.actor.x = 650;
        f.boss.destId = f.tank.actor.fetchId();
        const now = Date.now();
        f.tick(f.healer, now);
        assert.equal(f.healer.lastDecision.action, 'raid_recharge_approach');
        assert.equal(f.casts.length, 0, 'a healer must move into native Recharge range first');
        const goal = f.healer.actor.moves.at(-1).to;
        assert(goal.locX > 250 && goal.locX < f.owner.actor.x, 'approach only as far as cast range requires');
        f.healer.actor.moving = true;
        f.tick(f.healer);
        assert.equal(f.healer.actor.moves.length, 1, 'keep the pending approach between ticks');
        f.healer.actor.moving = false;
        f.healer.actor.x = goal.locX;
        f.tick(f.healer);
        assert.equal(f.casts.at(-1).id, f.owner.actor.fetchId());
        assert.equal(f.casts.at(-1).selfId, 1013);
        f.owner.actor.x = 1400;
        f.tick(f.healer, now + 4000);
        assert.equal(f.casts.length, 1, 'the distant target is outside Recharge range');
        assert.equal(f.healer.actor.moves.length, 1, 'the healer stays within support range of the tank');
    }
    {
        const f = fixture(9);
        f.healer.actor.skills = [new Skill({ selfId: 1013, level: 1, passive: false, mp: 100, distance: 400, power: 49 })];
        f.owner.actor.mp = 300;
        f.owner.actor.x = 300;
        f.boss.destId = f.tank.actor.fetchId();
        patch(Geodata, 'canWalkStraight', (fromX, _fromY, _fromZ, toX) => fromX === toX);
        try {
            f.tick(f.healer);
            assert.equal(f.healer.lastDecision.action, 'raid_recharge_approach',
                'a wall can require an approach even within nominal cast range');
            assert.equal(f.casts.length, 0);
            const move = f.healer.actor.moves.at(-1);
            assert.equal(move.routeGuard([{ ...move.to, locX: 1000 }, move.to], { complete: true }), false,
                'a detour must stay within support range');
            assert.equal(move.routeGuard([move.to], { complete: true }), true);
            f.healer.actor.x = move.to.locX;
            f.tick(f.healer);
            assert.equal(f.casts.at(-1).id, f.owner.actor.fetchId());
        } finally { restores.pop()(); }
    }
    {
        const f = fixture(5);
        f.tick(f.tank);
        assert.equal(f.attacks.length + f.casts.length, 0, 'bots do not open for a human tank');
        f.boss.destId = f.owner.actor.fetchId();
        f.tick(f.tank);
        assert.equal(f.owner.partyRaidEngagement.mainTankId, f.owner.actor.fetchId());
        assert.equal(f.attacks[0].target, f.add, 'the bot tank handles adds when the player holds the boss');
    }
    {
        const f = fixture();
        f.owner.partyCompanionSettings = { pullMode: 'leader' };
        f.boss.destId = f.tank.actor.fetchId();
        f.tick(f.damage);
        const raidPull = f.owner.partyPullState;
        const ordinaryPull = Pulling.current(f.owner, f.owner.partyCompanionSettings);
        assert.equal(f.owner.partyPullState, raidPull,
            'ordinary pull inspection must preserve the active raid state');
        assert.equal(ordinaryPull.target, null, 'a raid boss must never enter the ordinary pull path');
        assert.equal(ordinaryPull.enabled, false, 'raid combat owns the pull while the encounter is active');
        f.tick(f.healer);
        assert.equal(f.owner.partyPullState, raidPull, 'companion ticks must reuse the same raid pull');
    }
    {
        const f = fixture(21);
        const aggression = new Skill({ selfId: 28, level: 1, passive: false, mp: 10, distance: 600 });
        f.owner.actor.skills = [aggression];
        const spare = session(actor(5, 5), f.owner);
        spare.actor.skills = [aggression]; spare.actor.x = 200;
        f.sessions.push(insertSession(spare)); Manager.sessions.push(spare);
        f.boss.destId = f.tank.actor.fetchId();
        f.add.destId = f.healer.actor.fetchId();
        f.tick(spare);
        assert.equal(f.casts[0].id, f.add.fetchId(), 'a human with Aggression cannot reserve a rescue action away from bots');
        assert.equal(f.casts[0].s, spare);
    }
    {
        const f = fixture();
        f.owner.actor.destId = f.field.fetchId();
        assert.equal(f.tick(f.tank), false, 'ordinary hunting beside a boss cannot become a raid');
        f.owner.actor.destId = f.boss.fetchId();
        f.owner.partyCompanionSettings = { pullMode: 'off' };
        assert.equal(f.tick(f.tank), false, 'pull off prevents an automatic raid opener');
        f.owner.partyCompanionSettings.pullMode = 'bot';
        f.owner.partyPullState = { targetId: f.field.fetchId(), phase: 'approach' };
        assert.equal(f.tick(f.tank), false, 'an ongoing ordinary pull must keep its target');
        f.owner.partyPullState = {};
        f.boss.x = 1500;
        assert.equal(f.tick(f.tank), false, 'selected distant bosses cannot be pulled from the hunting scan radius');
        f.boss.x = 100; f.boss.z = 800;
        assert.equal(f.tick(f.tank), false, 'a boss on a different floor cannot start a pull');
        f.boss.z = 0; Visibility.canSee = () => false;
        assert.equal(f.tick(f.tank), false, 'a blocked line of sight cannot start a raid');
        Visibility.canSee = () => true;
        f.tick(f.damage);
        const origin = f.owner.partyRaidEngagement.pullOrigin;
        f.owner.actor.x = 500;
        assert.equal(f.owner.partyRaidEngagement.pullOrigin, origin, 'the raid origin stays fixed when the player moves');
    }
    {
        const f = fixture();
        f.boss.destId = f.tank.actor.fetchId();
        f.owner.actor.destId = f.field.fetchId();
        // Establish the explicit engagement before the human selects a heal/field target.
        f.owner.actor.destId = f.boss.fetchId(); f.tick(f.damage);
        f.owner.actor.destId = null; f.damage.actor.hitting = false;
        f.tick(f.tank);
        assert.equal(f.attacks.at(-1).target, f.boss, 'the tank assignment survives player retargeting');
        f.tank.actor.hitting = false; f.tank.actor.hp = 400; f.boss.x = 30;
        f.tank.actor.skills = [new Skill({ selfId: 110, level: 1, passive: false, mp: 10 })];
        f.tick(f.tank);
        assert.equal(f.casts.at(-1).selfId, 110, 'a companion main tank uses native UD under boss pressure');
    }
    {
        const f = fixture();
        f.damage.actor.x = 1100;
        f.tick(f.tank);
        assert.equal(f.attacks.length + f.casts.length, 0, 'the raid opener waits for distant companions');
        f.tick(f.damage);
        assert.equal(f.damage.actor.moves.at(-1).to.locX, 0, 'the distant companion moves to the frozen pull origin');
        f.damage.actor.x = 0;
        f.tank.actor.hp = 400;
        f.healer.actor.x = 650;
        f.healer.actor.skills = [new Skill({ selfId: 1011, level: 1, passive: false, distance: 600, mp: 10, power: 100 })];
        Tactics.support = realSupport;
        f.tick(f.healer);
        assert.equal(f.healer.actor.moves.at(-1).to.locX, f.tank.actor.x,
            'a healer approaches the low-HP opener when its learned heal is out of range');
    }
    {
        const f = fixture();
        f.tank.actor.moveTo = () => { f.tank.lastPathfinding = { routeUsable: false }; };
        f.tick(f.tank);
        assert.equal(f.attacks.length + f.casts.length, 0, 'an unreachable boss must never get an opening attack');
        assert.equal(f.tank.lastDecision.action, 'raid_unreachable');
        assert.equal(f.owner.partyRaidEngagement, undefined);
        assert.equal(f.tick(f.tank), false, 'an unreachable selected boss must not be retried every tick');
    }
    {
        const f = fixture();
        f.tick(f.tank);
        f.tank.actor.hitting = false; f.tank.actor.moving = true;
        f.tank.actor.actionTarget = f.boss.fetchId();
        assert.equal(Safety.syncPlayerPartyRaid(f.owner).phase, 'opening', 'a bot approach alone does not establish raid combat');
        f.owner.partyCompanionSettings = { pullMode: 'off' };
        assert.equal(Safety.syncPlayerPartyRaid(f.owner), null);
        assert.equal(f.tank.actor.moving, false, 'Pull Off cancels a pending boss approach before the hit lands');
    }
    {
        const f = fixture();
        f.tick(f.damage);
        f.boss.destId = f.tank.actor.fetchId();
        f.owner.actor.destId = f.healer.actor.fetchId();
        assert.equal(Safety.syncPlayerPartyRaid(f.owner).phase, 'combat',
            'the first confirmed aggro survives a simultaneous player retarget to a party member');
    }
    {
        const f = fixture(5);
        const now = Date.now();
        f.owner.actor.destId = f.healer.actor.fetchId();
        f.owner.actor.actionTarget = f.boss.fetchId();
        f.boss.destId = f.owner.actor.fetchId();
        f.tick(f.damage, now);
        assert.equal(f.owner.partyRaidEngagement.phase, 'combat', 'the active player attack survives retargeting before the first bot tick');
        assert.equal(f.damage.plan, 'following');
        assert.equal(f.attacks.at(-1).s, f.damage);

        f.owner.actor.actionTarget = null;
        f.boss.destId = null;
        f.damage.actor.hitting = false;
        assert.equal(Safety.syncPlayerPartyRaid(f.owner, now + 15001), null, 'a quiet fight must still release party orders');
        f.boss.destId = f.owner.actor.fetchId();
        assert.equal(Safety.syncPlayerPartyRaid(f.owner, now + 16000)?.phase, 'combat',
            'renewed pressure from the same boss restores the encounter without requiring target selection');
        f.tick(f.damage, now + 16000);
        assert.equal(f.damage.plan, 'following');
    }
    for (const pullOff of [false, true]) {
        const f = fixture(5);
        const now = Date.now();
        f.boss.destId = f.owner.actor.fetchId();
        f.tick(f.damage, now);
        f.owner.actor.destId = f.healer.actor.fetchId();
        f.damage.actor.hitting = false;
        f.boss.destId = null;
        assert.equal(Safety.syncPlayerPartyRaid(f.owner, now + 15001), null);
        if (pullOff) f.owner.partyCompanionSettings = { pullMode: 'off' };
        f.boss.destId = f.damage.actor.fetchId();
        assert.equal(Safety.syncPlayerPartyRaid(f.owner, now + (pullOff ? 16000 : 31000)), null,
            'a later accidental pull needs fresh player intent if Pull Off is set or the rejoin window expired');
    }
    {
        const f = fixture(5);
        const now = Date.now();
        f.owner.actor.destId = f.healer.actor.fetchId();
        Safety.recordPlayerRaidHit(f.owner, f.add, now);
        f.tick(f.damage, now + 1000);
        assert.equal(f.owner.partyRaidEngagement.phase, 'combat');
        assert.equal(f.owner.partyRaidEngagement.targetId, f.add.fetchId(), 'a landed hit records the linked raid even after a retarget');
        assert.equal(Safety.syncPlayerPartyRaid(f.owner, now + 16001), null, 'an earlier hit cannot extend its own activity window');
        Safety.endPlayerPartyRaid(f.owner);
        f.boss.destId = f.owner.actor.fetchId();
        assert.equal(Safety.syncPlayerPartyRaid(f.owner, now + 16002), null, 'travel clears the old raid without admitting an accidental new pull');
    }
    {
        const f = fixture(5);
        f.owner.actor.destId = f.healer.actor.fetchId();
        Safety.recordPlayerRaidHit(f.owner, f.add);
        f.add.dead = true;
        f.tick(f.damage);
        assert.equal(f.owner.partyRaidEngagement.phase, 'combat', 'a lethal minion hit still confirms the live boss encounter');
        assert.equal(f.owner.partyRaidEngagement.targetId, f.boss.fetchId());
    }
    {
        const f = fixture(5);
        const Following = invoke('GameServer/Bot/AI/States/FollowingState');
        const Fleeing = invoke('GameServer/Bot/AI/States/FleeingState');
        f.owner.actor.destId = f.healer.actor.fetchId();
        f.boss.destId = f.damage.actor.fetchId();
        assert.equal(Following.tickPartyContext({ session: f.damage, bot: f.damage.actor, playerSession: f.owner }), true);
        assert.equal(f.damage.plan, 'fleeing', 'an accidental pull still triggers safety retreat');
        f.owner.actor.destId = f.boss.fetchId();
        Fleeing.tick(f.damage, f.damage.actor, f.generics, f.ai);
        assert.equal(f.owner.partyRaidEngagement.phase, 'combat');
        assert.equal(f.damage.plan, 'following', 'the generic flee state yields once this same fight is authorized');
        assert.equal(f.damage.lastDecision.action, 'raid_wait_tank', 'the pursued damage dealer does not add more pressure');
    }
    {
        const f = fixture(5);
        const Following = invoke('GameServer/Bot/AI/States/FollowingState');
        const Fleeing = invoke('GameServer/Bot/AI/States/FleeingState');
        f.damage.actor.level = 49;
        f.owner.actor.destId = f.healer.actor.fetchId();
        f.boss.destId = f.damage.actor.fetchId();
        Following.tickPartyContext({ session: f.damage, bot: f.damage.actor, playerSession: f.owner });
        assert.equal(f.damage.plan, 'fleeing');
        f.owner.actor.destId = f.boss.fetchId();
        Fleeing.tick(f.damage, f.damage.actor, f.generics, f.ai);
        assert.equal(f.owner.partyRaidEngagement.phase, 'combat');
        assert.equal(f.damage.plan, 'fleeing', 'an ineligible companion keeps escaping even after the raid is authorized');
        assert.equal(f.attacks.length, 0);
    }
    for (const multiParty of [false, true]) {
        const f = fixture();
        const damage = multiParty ? commandParty(f).mage : f.damage;
        const now = Date.now();
        f.boss.destId = f.owner.actor.fetchId();
        f.add.dead = true;
        f.second.dead = true;
        f.tick(damage, now);
        assert.equal(damage.lastDecision.action, 'raid_wait_tank', 'the tank gets the first chance to take aggro');
        f.tick(damage, now + 7000);
        assert.equal(damage.lastDecision.action, 'raid_damage_boss', 'an active fight cannot wait indefinitely for the first taunt');
        damage.actor.hitting = false;
        f.boss.destId = damage.actor.fetchId();
        f.tick(damage, now + 8000);
        assert.equal(damage.lastDecision.action, 'raid_wait_tank', 'only the attacked damage dealer stops applying pressure');
    }
    {
        const f = fixture(5);
        const now = Date.now();
        f.owner.actor.summon = actor(70);
        f.boss.destId = f.owner.actor.summon.fetchId();
        f.second.dead = true;
        Safety.recordPlayerRaidHit(f.owner, f.boss, now);
        f.tick(f.damage, now);
        assert.equal(f.damage.lastDecision.action, 'raid_wait_tank');
        Safety.recordPlayerRaidHit(f.owner, f.add, now + 7000);
        f.tick(f.damage, now + 7000);
        assert.equal(f.damage.lastDecision.action, 'raid_focus_add', 'later minion hits cannot suppress an already-started tank deadline');
    }
    {
        const f = fixture();
        f.tank.actor.online = false;
        f.boss.destId = f.owner.actor.fetchId();
        f.tick(f.damage);
        assert.equal(f.owner.partyRaidEngagement.mainTankId, f.damage.actor.fetchId());
        f.tank.actor.online = true;
        f.boss.destId = f.tank.actor.fetchId();
        f.tick(f.tank);
        assert.equal(f.owner.partyRaidEngagement.mainTankId, f.tank.actor.fetchId(),
            'a real tank already holding the boss replaces the living fallback');
        assert.equal(f.attacks.at(-1).s, f.tank);
    }
    {
        const f = fixture();
        f.boss.destId = f.tank.actor.fetchId();
        f.tick(f.damage);
        assert.equal(f.owner.partyRaidEngagement.phase, 'combat');
        f.tank.clanAllianceQuest = {};
        f.tank.actor.x = 5000;
        f.boss.destId = f.owner.actor.fetchId();
        f.tick(f.damage);
        assert.equal(f.damage.lastDecision.action, 'raid_retreat_tank_lost', 'a distant quest courier cannot keep the party waiting as its tank');
    }
    {
        const f = fixture();
        f.boss.destId = f.tank.actor.fetchId();
        Effects.apply(f.add, { key: 'sleep', id: 1069, category: 'sleep', type: 'debuff', durationMs: 30000 });
        f.tick(f.damage);
        assert.equal(f.attacks.at(-1).target, f.second, 'damage skips the sleeping add');
        f.damage.actor.hitting = false;
        Effects.apply(f.second, { key: 'sleep', id: 1069, category: 'sleep', type: 'debuff', durationMs: 30000 });
        f.tick(f.damage);
        assert.equal(f.attacks.at(-1).target, f.boss, 'multiple sleeping minions stay asleep');
        f.second.dead = true; f.damage.actor.hitting = false;
        f.tick(f.damage);
        assert.equal(f.attacks.at(-1).target, f.add, 'the last living sleeping minion is deliberately finished');
        assert.equal(Safety.hasControlledRaidMinion(f.boss), false, 'the final sleeping minion no longer prohibits finishing area damage');
        f.healer.actor.skills = [new Skill({ selfId: 1069, level: 1, passive: false, mp: 10, distance: 600 })];
        Effects.remove(f.add, 'sleep');
        assert.equal(ClassTactics.supportCrowdControl(f.healer.actor, [f.add], {
            raid: true, primaryTargetId: f.add.fetchId()
        }), null, 'the final damage target must not be put back to sleep');
    }
    {
        const f = fixture();
        f.boss.destId = f.tank.actor.fetchId(); f.tick(f.damage);
        f.damage.actor.level = 49; f.damage.actor.hitting = false;
        f.tick(f.damage);
        assert.equal(f.damage.lastDecision.action, 'raid_level_ineligible', 'overlevel bots must not attack or support this raid');
        f.damage.actor.level = 40;
        f.tank.actor.dead = true; f.tank.actor.hp = 0;
        const escaped = [];
        const original = Safety.retreat;
        Safety.retreat = (s, a) => { escaped.push(a.fetchId()); s.plan = 'fleeing'; a.hitting = false; };
        try {
            f.tick(f.damage); f.tick(f.healer);
            assert.equal(f.owner.partyRaidEngagement.phase, 'retreat');
            assert.deepEqual(escaped, [f.damage.actor.fetchId(), f.healer.actor.fetchId()], 'all surviving bots leave when the main tank dies');
            for (const s of [f.owner, f.damage, f.healer]) s.actor.x = 4000;
            f.boss.destId = null;
            f.tick(f.damage);
            assert.equal(f.owner.partyRaidEngagement, undefined);
            assert.equal(f.tick(f.damage), false, 'the same selected boss cannot restart the failed pull');
            assert.equal(f.boss.hp, 1000, 'player-led retreat does not reset shared boss HP');
        } finally { Safety.retreat = original; }
    }
    {
        const f = fixture();
        f.boss.destId = f.tank.actor.fetchId(); f.tick(f.damage);
        f.tank.actor.dead = true;
        const spare = session(actor(5, 5), f.owner);
        f.sessions.push(insertSession(spare)); Manager.sessions.push(spare);
        f.boss.destId = spare.actor.fetchId();
        f.tick(f.healer);
        assert.equal(f.owner.partyRaidEngagement.phase, 'combat', 'a secondary tank already holding the boss can preserve the encounter');
        assert.equal(f.owner.partyRaidEngagement.mainTankId, spare.actor.fetchId());
    }
    {
        const f = fixture();
        f.boss.destId = f.tank.actor.fetchId(); f.tick(f.damage);
        Tactics.support = realSupport; Revival.tick = realRevival;
        f.damage.actor.dead = true; f.damage.actor.hp = 0;
        f.owner.actor.dead = true; f.owner.actor.hp = 0;
        const resurrect = new Skill({ selfId: 1016, level: 1, passive: false, mp: 10, distance: 600 });
        f.healer.actor.skills = [resurrect];
        assert.equal(Revival.combatResurrectionAllowed(f.owner), true, 'human death does not abort a raid held by a living bot tank');
        const result = Revival.tick(f.healer, f.owner, f.generics);
        assert.equal(result.target, f.owner.actor, 'restore the human first while the tank keeps the encounter');
        Revive(f.owner, f.owner.actor, { delayMs: 0, helper: f.healer.actor });
        f.owner.actor.hp = 1000; // Healing the revived human takes priority over another resurrection.
        const next = Revival.tick(f.healer, f.owner, f.generics);
        assert.equal(next.target, f.damage.actor, 'multiple dead members can be rescued in the same raid');
        f.healer.actor.casting = true; f.boss.destId = f.healer.actor.fetchId();
        Revival.tick(f.healer, f.owner, f.generics);
        assert.equal(f.owner.partyRevivalAttempt, null, 'direct attacks interrupt an unsafe resurrection attempt');
        f.boss.destId = f.tank.actor.fetchId(); f.healer.actor.casting = false;
        f.tank.actor.hp = 300;
        assert.equal(Revival.tick(f.healer, f.owner, f.generics).handled, false, 'a healer cannot sacrifice critical tank care for resurrection');
    }
    {
        const f = fixture();
        Revival.tick = realRevival;
        f.damage.actor.dead = true; f.damage.actor.hp = 0;
        f.healer.actor.skills = [new Skill({ selfId: 1016, level: 1, passive: false, mp: 10, distance: 600 })];
        f.tick(f.healer);
        assert.equal(f.owner.partyRaidEngagement.phase, 'opening');
        assert.equal(f.owner.partyRevivalAttempt?.targetId, f.damage.actor.fetchId(),
            'a selected boss must not prevent preparation resurrection before anyone has pulled');
    }
    {
        const f = fixture();
        Tactics.support = realSupport;
        f.boss.destId = f.tank.actor.fetchId();
        f.tank.actor.hp = 400; f.healer.actor.x = 650; f.healer.actor.hitting = true;
        f.healer.actor.skills = [new Skill({ selfId: 1011, level: 1, passive: false, mp: 10, distance: 600 })];
        f.healer.currentTargetId = f.add.fetchId(); f.healer.actor.destId = f.add.fetchId();
        f.tick(f.healer);
        assert.equal(f.healer.lastDecision.action, 'raid_heal_approach',
            'an out-of-range tank heal preempts the healer weapon cycle');
        assert.equal(f.healer.actor.hitting, false);
        assert.equal(f.healer.actor.moves.at(-1).to.locX, f.tank.actor.x);
        f.healer.actor.moving = true;
        const routes = f.healer.actor.moves.length;
        f.tick(f.healer);
        assert.equal(f.healer.actor.moves.length, routes, 'an active heal approach must not restart every AI tick');
    }
    {
        const f = fixture();
        Revival.tick = realRevival;
        f.boss.destId = f.tank.actor.fetchId(); f.tick(f.damage);
        f.damage.actor.dead = true;
        f.healer.actor.skills = [new Skill({ selfId: 1016, level: 1, passive: false, mp: 10, distance: 600 })];
        Revival.tick(f.healer, f.owner, f.generics);
        f.healer.actor.casting = true;
        const original = Threats.context;
        Threats.context = s => ({ threats: s === f.healer ? [{}] : [] });
        try {
            Revival.tick(f.healer, f.owner, f.generics);
            assert.equal(f.owner.partyRevivalAttempt, null, 'a new PvP threat cancels the pending resurrection');
            assert.equal(f.healer.actor.casting, false);
        } finally { Threats.context = original; }
    }
    {
        const f = fixture();
        f.boss.destId = f.tank.actor.fetchId(); f.tick(f.damage);
        f.damage.actor.combats = true;
        f.tank.actor.dead = true;
        const planner = invoke('GameServer/Bot/AI/BotRetreatPlanner');
        const original = planner.retreat;
        planner.retreat = () => true;
        try {
            f.tick(f.damage);
            assert.equal(f.damage.actor.fetchDestId(), null, 'retreat clears a selected minion, not just the boss');
            for (const s of [f.owner, f.damage, f.healer]) s.actor.x = 4000;
            f.boss.destId = null;
            f.tick(f.damage);
            assert.equal(f.owner.partyRaidEngagement, undefined, 'a stale combat flag cannot trap an escaped party');
        } finally { planner.retreat = original; }
    }
    {
        const f = fixture();
        const control = invoke('GameServer/Npc/SummonControl');
        const originalStop = control.stop, originalFollow = control.startFollowOwner;
        const stopped = [];
        control.stop = (_s, pet) => { stopped.push(pet.fetchId()); pet.controlMode = 'idle'; delete pet.attackTargetId; };
        control.startFollowOwner = (_s, _a, pet) => { pet.controlMode = 'follow'; };
        const pet = (owner, id) => ({ fetchId: () => id, fetchOwnerId: () => owner.actor.fetchId(),
            controlMode: 'attack', attackTargetId: f.add.fetchId(), isDead: () => false,
            automation: { scheduleAction() {} } });
        try {
            f.damage.actor.summon = pet(f.damage, 903);
            f.owner.actor.summon = pet(f.owner, 904);
            f.tick(f.damage);
            assert.equal(f.damage.actor.summon.controlMode, 'follow', 'a waiting DD stops its independent servitor attack');
            assert.equal(f.owner.actor.summon.controlMode, 'attack', 'the human keeps control of his own servitor');
            f.boss.destId = f.tank.actor.fetchId();
            f.damage.actor.summon.controlMode = 'attack'; f.damage.actor.summon.attackTargetId = f.add.fetchId();
            f.damage.actor.casting = true;
            Effects.apply(f.add, { key: 'sleep', id: 1069, category: 'sleep', type: 'debuff', durationMs: 30000 });
            f.tick(f.damage);
            assert.equal(f.damage.actor.summon.controlMode, 'follow', 'sleep protection applies even while the owner is casting');
            f.second.dead = true;
            f.damage.actor.summon.controlMode = 'attack'; f.damage.actor.summon.attackTargetId = f.add.fetchId();
            f.tick(f.damage);
            assert.equal(f.damage.actor.summon.controlMode, 'attack', 'a servitor may finish the last sleeping minion');
            f.tank.actor.dead = true;
            const planner = invoke('GameServer/Bot/AI/BotRetreatPlanner');
            const original = planner.retreat; planner.retreat = () => true;
            try { f.tick(f.damage); } finally { planner.retreat = original; }
            assert.equal(f.damage.actor.summon.controlMode, 'follow', 'the servitor retreats with its owner');
            assert.equal(f.damage.actor.casting, false);
            assert.equal(stopped.length, 3);
            f.damage.actor.summon.controlMode = 'attack';
            f.damage.actor.summon.attackTargetId = f.add.fetchId();
            assert.equal(Safety.endPlayerPartyRaid(f.owner), true);
            assert.equal(f.damage.actor.summon.controlMode, 'follow', 'ending a raid cancels independent summon attacks');
            assert.equal(f.owner.actor.summon.controlMode, 'attack', 'the leader retains his summon order until native travel handles it');
            assert.equal(stopped.length, 4);
        } finally { control.stop = originalStop; control.startFollowOwner = originalFollow; }
    }
    {
        const f = fixture();
        f.owner.actor.destId = f.field.fetchId();
        f.owner.partyPullState = { targetId: f.field.fetchId(), phase: 'approach' };
        f.damage.actor.hitting = true;
        assert.equal(Safety.endPlayerPartyRaid(f.owner), false, 'ordinary hunting does not receive raid cleanup');
        assert.equal(f.owner.partyPullState.targetId, f.field.fetchId());
        assert.equal(f.damage.actor.hitting, true);
    }
    {
        const f = fixture();
        const Teleport = invoke('GameServer/Actor/Generics/TeleportTo');
        const Generics = invoke('GameServer/Actor/Generics');
        const AI = invoke('GameServer/Bot/BotAI');
        const pending = [], wakeups = [];
        const originalTimeout = global.setTimeout;
        patch(Generics, 'teleportTo', Teleport);
        patch(Generics, 'updatePosition', (_s, a, point) => { a.x = point.locX; a.y = point.locY; a.z = point.locZ; });
        patch(Generics, 'revive', (_s, a) => { a.dead = false; a.hp = 1000; a.mp = 1000; });
        patch(AI, 'wakeup', s => wakeups.push(s));
        f.boss.destId = f.tank.actor.fetchId(); f.tick(f.damage);
        f.healer.actor.casting = true;
        f.healer.currentTargetId = f.damage.actor.fetchId();
        f.owner.partyRevivalAttempt = { providerId: f.healer.actor.fetchId(), targetId: f.damage.actor.fetchId() };
        f.tank.plan = 'fleeing'; f.tank.raidSafetyResumePlan = 'following';
        f.owner.playerRaidChatter = { bossId: f.boss.fetchId() };
        f.damage.actor.dead = true; f.damage.actor.hp = 0;
        for (const s of f.sessions.slice(1)) s.aiActive = true;
        global.setTimeout = fn => { pending.push(fn); return pending.length; };
        try {
            assert.equal(Teleport(f.owner, f.owner.actor, { locX: 20000, locY: 20000, locZ: 0 }), true);
            assert.equal(f.owner.partyRaidEngagement, undefined, 'raid ends before the teleport arrival callback');
            assert.equal(f.owner.partyRevivalAttempt, undefined, 'old resurrection intent must be discarded');
            assert.equal(f.owner.playerRaidChatter, undefined);
            assert.deepEqual(f.owner.partyPullState, {});
            assert.equal(f.healer.actor.casting, false, 'friendly resurrection casts stop too');
            assert.equal(f.damage.actor.hitting, false, 'a fallen member loses its stale attack loop');
            assert.equal(f.tank.plan, 'following');
            assert.equal(f.tank.raidSafetyResumePlan, undefined);
            assert.equal(f.tank.aiScheduleGeneration, 1, 'queued raid AI ticks are invalidated immediately');
            // NPC aggro can still point at the old party until native NPC AI
            // disengages. It must not recreate a raid while teleporting.
            assert.equal(f.boss.destId, f.tank.actor.fetchId(), 'ending our raid does not reset shared boss state');
            f.owner.actor.destId = f.boss.fetchId();
            assert.equal(Safety.syncPlayerPartyRaid(f.owner), null);
            AI.tick(f.healer); // Native entry point must ignore even an urgent wakeup.
            f.owner.actor.destId = null;
            assert.equal(f.owner.actor.x, 0, 'native location changes only on arrival');
            pending.shift()();
            assert.equal(f.owner.pendingActorTeleport, undefined);
            assert.equal(f.owner.actor.x, 20000);
            assert.equal(pending.length, 3, 'every companion uses the native delayed teleport');
            assert.equal(f.damage.actor.dead, false, 'native leader travel still recovers dead companions');
            assert(f.healer.pendingActorTeleport);
            AI.tick(f.healer); // Leader arrived, companion has not: still no old-zone action.
            while (pending.length) pending.shift()();
            assert.equal(wakeups.length, 3);
            assert.equal(f.healer.pendingActorTeleport, undefined);
            assert.equal(f.healer.actor.x, 20000);
            assert.equal(f.tick(f.healer), false, 'city arrival cannot retain the old raid');
            f.boss.destId = null;
            f.owner.actor.x = 0; f.owner.actor.y = 0; f.owner.actor.destId = f.boss.fetchId();
            assert(Safety.syncPlayerPartyRaid(f.owner), 'a new deliberate pull remains possible after travel');
            const raid = f.owner.partyRaidEngagement;
            assert(Teleport(f.tank, f.tank.actor, { locX: 100, locY: 0, locZ: 0 }));
            assert.equal(f.owner.partyRaidEngagement, raid, 'a bot catch-up teleport must not end the human raid');
            pending.shift()();
            assert.equal(f.tank.pendingActorTeleport, undefined);
            assert.equal(pending.length, 0, 'bot travel must not recursively teleport the party');
            // Repeated native requests: the first arrival cannot unlock AI
            // before the latest request finishes.
            Teleport(f.tank, f.tank.actor, { locX: 200, locY: 0, locZ: 0 });
            Teleport(f.tank, f.tank.actor, { locX: 300, locY: 0, locZ: 0 });
            const latest = f.tank.pendingActorTeleport;
            pending.shift()();
            assert.equal(f.tank.pendingActorTeleport, latest);
            pending.shift()();
            assert.equal(f.tank.pendingActorTeleport, undefined);
            assert.equal(f.tank.actor.x, 300);
        } finally { global.setTimeout = originalTimeout; }
    }
    {
        const f = fixture();
        f.boss.destId = f.tank.actor.fetchId();
        const slowHeal = new Skill({ selfId: 1217, level: 1, spell: true, distance: 600, mp: 58, power: 371, hitTime: 5000 });
        const fastHeal = new Skill({ selfId: 1218, level: 1, spell: true, distance: 600, mp: 87, power: 371, hitTime: 2000 });
        const backup = session(actor(5, 15), f.owner);
        const third = session(actor(6, 15), f.owner);
        for (const healer of [backup, third]) {
            f.sessions.push(insertSession(healer));
            Manager.sessions.push(healer);
        }
        for (const healer of [f.healer, backup, third]) {
            healer.actor.skills = [slowHeal, fastHeal];
            healer.actor.fetchCollectiveCastSpd = () => 500;
        }
        Tactics.support = realSupport;
        const now = Date.now();
        f.tank.actor.hp = 850;
        f.tick(f.healer, now);
        assert.equal(f.casts.length, 0, 'the main tank starts to receive preventive healing below 85%');

        f.tank.actor.hp = 840;
        f.damage.actor.hp = 600;
        f.tick(f.healer, now + 1);
        assert.equal(f.casts.at(-1)?.id, f.tank.actor.fetchId(), 'the tank takes priority over ordinary party healing');
        assert.equal(f.casts.at(-1)?.selfId, slowHeal.fetchSelfId(), 'preventive healing may use the economical long cast');
        f.damage.actor.hp = 1000;
        f.tick(backup, now + 2);
        assert.equal(f.casts.length, 1, 'the pending native request prevents a duplicate preventive cast');

        f.healer.actor.casting = true;
        f.healer.actor.attack.activeCast = { target: f.tank.actor, skill: slowHeal, landsAt: now + 3331 };
        f.tank.actor.hp = 500;
        f.tick(backup, now + 1100);
        assert.equal(f.casts.at(-1)?.s, backup);
        assert.equal(f.casts.at(-1)?.selfId, fastHeal.fetchSelfId(), 'a fast rescue can land ahead of the pending long heal');
        assert.equal(f.healer.actor.casting, true, 'the rescue leaves the original cast running');
        f.tick(third, now + 1101);
        assert.equal(f.casts.length, 2, 'a third healer does not pile onto an already queued rescue');

        f.tick(third, now + 2500);
        assert.equal(f.casts.length, 2, 'use the remaining cast time instead of starting a rescue that would land later');
        f.healer.actor.casting = false;
        f.healer.actor.attack.activeCast = null;
        f.tick(third, now + 2501);
        assert.equal(f.casts.at(-1)?.s, third, 'an interrupted native heal releases the tank immediately');
        assert.equal(f.casts.at(-1)?.selfId, fastHeal.fetchSelfId());
    }
    {
        const f = fixture();
        f.boss.destId = f.tank.actor.fetchId();
        f.tank.actor.hp = 840;
        f.damage.actor.skills = [new Skill({ selfId: 1011, level: 1, spell: true, distance: 600, mp: 30, power: 100 })];
        const groupHeal = new Skill({ selfId: 1219, level: 1, spell: true, hitTime: 7000, mp: 50, power: 100 });
        const nativeAttack = new (invoke('GameServer/Actor/Attack'))();
        nativeAttack.activeCast = { target: f.healer.actor, skill: groupHeal, landsAt: Date.now() + 2000 };
        f.healer.actor.attack = nativeAttack;
        f.healer.actor.casting = true;
        Tactics.support = realSupport;
        const now = Date.now();
        f.tick(f.damage, now);
        assert.equal(f.casts.length, 0, 'a native party heal covers the tank even though the caster is the primary target');
        nativeAttack.activeCast = null;
        f.healer.actor.casting = false;
        f.tick(f.damage, now + 2001);
        assert.equal(f.casts.at(-1)?.id, f.tank.actor.fetchId(),
            'additional damage after an impact can trigger the next heal immediately');
    }
    {
        const f = fixture();
        f.boss.destId = f.tank.actor.fetchId();
        f.tank.actor.hp = 840;
        f.tank.actor.x = 500;
        f.healer.actor.skills = [new Skill({ selfId: 1217, level: 1, spell: true, distance: 600, mp: 58, power: 371 })];
        Tactics.support = realSupport;
        patch(Geodata, 'canWalkStraight', fromX => fromX > 0);
        try {
            f.tick(f.healer);
            assert.equal(f.healer.lastDecision.action, 'raid_heal_approach', 'a blocked heal starts a route instead of reserving a cast');
            assert.equal(f.casts.length, 0);
            f.healer.actor.moving = true;
            f.tick(f.healer);
            assert.equal(f.healer.actor.moves.length, 1, 'retries keep the active heal route');
            f.healer.actor.moving = false;
            f.healer.actor.x = 100;
            f.tick(f.healer);
            assert.equal(f.casts.at(-1)?.id, f.tank.actor.fetchId());
        } finally { restores.pop()(); }
    }
    {
        const f = fixture();
        f.boss.destId = f.tank.actor.fetchId();
        f.tank.actor.hp = 490;
        f.healer.actor.seated = true;
        f.healer.actor.state.setAnimated = value => { f.healer.actor.animated = value; };
        f.healer.actor.state.fetchAnimated = () => !!f.healer.actor.animated;
        const heal = new Skill({ selfId: 1218, level: 1, spell: true, distance: 600, mp: 87, power: 371, hitTime: 2000 });
        f.healer.actor.skills = [heal];
        f.damage.actor.skills = [heal];
        Tactics.support = realSupport;
        const now = Date.now();
        f.tick(f.healer, now);
        assert.equal(f.healer.actor.seated, false, 'a seated raid healer stands immediately on a heal decision');
        f.tick(f.healer, now + 10);
        assert.equal(f.casts.length, 0, 'the stand-up animation does not queue a stale heal or claim the tank');
        f.tick(f.damage, now + 11);
        assert.equal(f.casts.at(-1)?.s, f.damage, 'the standing backup can heal while the first healer is standing up');
        clearTimeout(f.healer.actor.postureTimer);
    }
    {
        const f = fixture();
        f.boss.destId = f.tank.actor.fetchId();
        f.tank.actor.hp = 840;
        f.healer.actor.skills = [new Skill({ selfId: 1219, level: 1, spell: true, hitTime: 7000, mp: 50, power: 100 })];
        Tactics.support = realSupport;
        const started = [];
        f.healer.actor.attack.remoteHit = (_session, target) => started.push(target);
        const skillExec = invoke('GameServer/Actor/Generics/SkillExec');
        f.tick(f.healer, Date.now() - 300);
        const expired = f.casts.pop();
        skillExec(f.healer, f.healer.actor, expired);
        assert.equal(started.length, 0, 'native execution drops a raid heal request after the selection window');
        f.tick(f.healer);
        const healedAlready = f.casts.pop();
        f.tank.actor.hp = 1000;
        skillExec(f.healer, f.healer.actor, healedAlready);
        assert.equal(started.length, 0, 'native execution rechecks HP before starting a selected heal');
        f.tank.actor.hp = 840;
        f.tick(f.healer);
        skillExec(f.healer, f.healer.actor, f.casts.pop());
        assert.deepEqual(started, [f.healer.actor], 'a current raid group heal still starts through native execution');
    }
    {
        const f = fixture();
        f.boss.destId = f.tank.actor.fetchId();
        f.boss.fetchKind = () => 'Boss';
        f.healer.aiActive = true;
        f.healer.actor.skills = [new Skill({ selfId: 1011, level: 1, spell: true, distance: 600, mp: 30 })];
        f.tick(f.healer);
        const RaidHeal = invoke('GameServer/Bot/AI/RaidHealQueue');
        const woken = [];
        patch(invoke('GameServer/Bot/BotAI'), 'wakeup', (healer, { urgent }) => woken.push({ healer, urgent }));
        try {
            f.tank.actor.hp = 840;
            RaidHeal.wakeOnDamage(f.tank, f.boss, 890);
            f.tank.actor.hp = 650;
            RaidHeal.wakeOnDamage(f.tank, f.boss, 840);
            f.tank.actor.hp = 500;
            RaidHeal.wakeOnDamage(f.tank, f.boss, 650);
            assert.deepEqual(woken, [{ healer: f.healer, urgent: true }, { healer: f.healer, urgent: true }],
                'damage crossing the early or rescue threshold wakes an idle healer without waiting for its normal tick');
        } finally { restores.pop()(); }
    }
    {
        const f = fixture();
        f.boss.destId = f.tank.actor.fetchId();
        f.tank.actor.hp = 200;
        f.healer.actor.mp = 80;
        f.healer.actor.skills = [new Skill({ selfId: 1011, level: 1, passive: false, distance: 600, mp: 50, power: 100 })];
        Tactics.support = realSupport;
        f.tick(f.healer);
        assert.equal(f.casts.at(-1)?.id, f.tank.actor.fetchId(),
            'a healer must use its last affordable heal to rescue the main tank');
    }
    {
        const f = fixture();
        f.boss.destId = f.tank.actor.fetchId();
        f.tank.actor.hp = 200;
        f.tank.actor.x = 950;
        f.healer.actor.skills = [new Skill({ selfId: 1219, level: 1, passive: false, distance: 600, mp: 50, power: 100 })];
        Tactics.support = realSupport;
        f.tick(f.healer);
        assert.equal(f.casts.at(-1)?.selfId, 1219,
            'native 1000-range group healing must reach a main tank beyond the old hardcoded 900 range');
    }
    {
        const f = fixture();
        f.boss.destId = f.tank.actor.fetchId();
        f.tank.actor.hp = 200;
        f.tank.actor.x = 1100;
        f.healer.actor.skills = [new Skill({ selfId: 1219, level: 1, passive: false, distance: 600, mp: 50, power: 100 })];
        Tactics.support = realSupport;
        f.tick(f.healer);
        assert.equal(f.healer.lastDecision.action, 'raid_heal_approach',
            'a party-only healer must approach a wounded main tank outside the native heal radius');
    }
    {
        const f = fixture();
        const p = commandParty(f);
        p.extra.actor.fetchClassId = () => 30;
        p.extra.actor.skills = [new Skill({ selfId: 1013, level: 1, passive: false, mp: 100, distance: 400, power: 49 })];
        p.extra.actor.x = 500;
        p.mage.actor.x = 1380;
        p.mage.actor.mp = 300;
        f.boss.destId = f.tank.actor.fetchId();
        f.tick(p.extra);
        assert.equal(p.extra.actor.moves.length, 0, 'a recharging party leader must stay in range of its nearby party members');
        p.mage.actor.x = 750;
        f.tick(p.extra);
        assert.equal(f.casts.at(-1).id, p.mage.actor.fetchId(), 'the party leader can still Recharge without moving');
    }
    {
        const f = fixture();
        const p = commandParty(f);
        const recharge = new Skill({ selfId: 1013, level: 1, passive: false, mp: 100, distance: 400, power: 49 });
        p.extra.actor.skills = [recharge];
        p.healer.actor.mp = 100;
        p.mage.actor.mp = 50;
        f.tick(p.extra);
        assert.equal(f.casts.at(-1).id, p.healer.actor.fetchId(), 'before a pull, a depleted local healer can receive Recharge');
        p.healer.actor.mp = 1000;
        f.tick(p.extra);
        assert.equal(f.casts.length, 1, 'damage dealers start receiving raid Recharge after the pull');
    }
    {
        const f = fixture();
        const p = commandParty(f);
        p.healer.actor.mp = 340;
        f.tick(p.extra);
        assert.equal(p.extra.lastDecision.action, 'raid_party_preparing', 'pre-pull preparation still waits for support recovery');
        assert.equal(f.attacks.length, 0);
        f.boss.destId = f.tank.actor.fetchId();
        f.tick(p.extra);
        assert.equal(f.attacks.at(-1)?.s, p.extra,
            'the main party combat trigger releases ready DDs even when their own healer has 34% MP');
        assert.equal(p.group.raidReadyFor, f.boss.fetchId());
        f.tick(p.healer);
        assert.equal(p.healer.lastDecision.action, 'raid_healer_recovery', 'the local healer recovers without holding its DDs');
    }
    {
        const f = fixture();
        const p = commandParty(f);
        const buff = new Skill({ selfId: 1086, level: 1, passive: false, distance: 400, mp: 30 });
        let missing = true;
        const queued = [];
        patch(Support, 'nextPartyAction', (recipients, _providers, options) => {
            if (!options.partyMusicLast) return null;
            assert(recipients.every(member => p.group.members.has(member.actor.session)), 'preparation stays inside the additional party');
            return missing ? { provider: p.healer.actor, target: p.extra.actor, skill: buff } : null;
        });
        patch(Support, 'queueSupportCast', (provider, action) => queued.push({ provider, action }));
        try {
            f.tick(p.extra);
            assert.equal(f.attacks.length, 0, 'missing local buffs still hold the additional party before the main pull');
            f.boss.destId = f.tank.actor.fetchId();
            f.tick(p.extra);
            assert.equal(f.attacks.at(-1)?.s, p.extra, 'a pending local buff no longer blocks other DDs during combat');
            assert.equal(p.group.raidReadyFor, undefined, 'unfinished buffs remain scheduled after damage dealers join');
            f.tick(p.healer);
            assert.equal(f.casts.at(-1)?.selfId, 1086, 'the local provider still finishes preparation buffs during combat');
            assert.equal(queued.at(-1)?.provider, p.healer);
            p.healer.activeSupportCast = {};
            p.healer.actor.casting = true;
            p.extra.actor.hitting = false;
            const attacks = f.attacks.length;
            f.tick(p.extra);
            assert.equal(f.attacks.length, attacks + 1, 'an accepted in-flight support cast does not reserve the whole party');
            p.healer.actor.casting = false;
            p.healer.activeSupportCast = null;
            missing = false;
            f.tick(p.extra);
            assert.equal(p.group.raidReadyFor, f.boss.fetchId(), 'completed buffs hand over to ordinary combat support');
        } finally { restores.pop()(); restores.pop()(); }
    }
    {
        const f = fixture();
        const p = commandParty(f);
        p.extra.actor.skills = [new Skill({ selfId: 28, level: 1, passive: false, mp: 10, distance: 600 })];
        f.tick(p.extra);
        assert.equal(f.attacks.length, 0, 'additional tanks cannot open the boss');
        assert.equal(p.extra.lastDecision.action, 'raid_wait_main_party');
        f.boss.destId = f.tank.actor.fetchId();
        f.tick(p.extra);
        assert.equal(f.attacks.at(-1).s, p.extra, 'an additional tank participates as a damage dealer after the primary trigger');
        assert.equal(f.casts.some(cast => cast.s === p.extra && cast.selfId === 28), false, 'additional tanks never taunt the boss');
        const nativeAttack = Object.create(invoke('GameServer/Actor/Attack').prototype);
        const hateAura = new Skill({ selfId: 18, level: 1, passive: false, mp: 10 });
        assert.equal(nativeAttack.commandImpactAllowed(p.extra, p.extra.actor, f.boss, hateAura), false,
            'an additional tank aura cannot taunt the boss as a secondary native target');
        assert.equal(f.owner.partyRaidEngagement.mainTankId, f.tank.actor.fetchId());
        p.extra.actor.hitting = false;
        f.add.destId = p.healer.actor.fetchId();
        f.tick(p.extra);
        assert.equal(f.casts.at(-1)?.selfId, 28, 'an additional tank may still rescue its own healer from a minion');
        assert.equal(f.casts.at(-1)?.id, f.add.fetchId(), 'the rescue taunt targets the minion, never the boss');
        f.add.destId = p.extra.actor.fetchId();
        p.mage.actor.dead = true;
        f.tick(p.extra);
        assert.equal(f.attacks.at(-1).s, p.extra, 'a casualty in an additional party must not stop surviving damage dealers');
        p.mage.actor.dead = false;
        p.healer.actor.skills = [new Skill({ selfId: 1011, level: 1, passive: false, distance: 600, mp: 50, power: 100 })];
        f.tank.actor.hp = 100;
        p.mage.actor.hp = 300;
        Tactics.support = realSupport;
        const now = Date.now();
        f.tick(p.healer, now);
        assert.equal(f.casts.at(-1).id, p.mage.actor.fetchId(), 'additional healers treat only their own party even when the main tank has less HP');
        p.mage.actor.hp = 1000;
        const count = f.casts.length;
        f.tick(p.healer, now + 300);
        assert.equal(f.casts.length, count, 'the additional healer does not leak healing into the main party');
        p.healer.actor.skills.push(new Skill({ selfId: 1013, level: 1, passive: false, mp: 100, distance: 400, power: 49 }));
        f.owner.actor.mp = 10;
        p.mage.actor.mp = 350;
        f.tick(p.healer, now + 301);
        assert.equal(f.casts.at(-1).selfId, 1013);
        assert.equal(f.casts.at(-1).id, p.mage.actor.fetchId(), 'Recharge stays within the local party');
        f.tank.actor.dead = true;
        f.tick(f.damage);
        f.tick(p.extra);
        assert.equal(p.extra.lastDecision.action, 'raid_retreat_tank_lost');
        assert.equal(p.group.active, true, 'a failed raid preserves the additional party roster');
        assert.equal(p.group.members.size, 3);
        f.boss.destId = null;
        for (const member of [f.owner, f.damage, f.healer]) member.actor.x = 4000;
        f.tick(f.damage);
        assert.equal(f.owner.partyRaidEngagement.phase, 'retreat', 'main party safety cannot finish retreat while reinforcements are still near the boss');
        for (const member of p.group.members) member.actor.x = 4000;
        f.add.x = 3900;
        f.tick(p.extra, Date.now() + 2000);
        assert.equal(f.owner.partyRaidEngagement.phase, 'retreat', 'a minion still pursuing a member keeps the retreat active');
        assert.equal(p.extra.lastRetreatPlan.threatId, f.add.fetchId(), 'a companion who escaped the boss still retreats from its minion');
        f.add.dead = true;
        invoke('GameServer/Bot/AI/States/FleeingState').tick(p.extra, p.extra.actor, f.generics, f.ai);
        assert.equal(p.extra.lastDecision.action, 'raid_retreat_complete');
        assert.equal(f.owner.partyRaidEngagement, undefined);
        assert.equal(f.owner.partyRaidPullBlockedBossId, f.boss.fetchId());
        assert.equal(f.tick(p.extra), false, 'a completed retreat releases additional parties back to ordinary following');
    }
    {
        const f = fixture();
        const p = commandParty(f);
        f.owner.actor.fetchClanId = () => 77;
        patch(invoke('GameServer/Clan/ClanService'), 'findById', id => id === 77 ? { leaderId: f.owner.actor.fetchId() } : null);
        const transit = invoke('GameServer/Bot/AI/CompanionTownTransit');
        patch(transit, 'tick', () => ({ handled: false }));
        patch(transit, 'sameTown', () => false);
        const teleports = [];
        invoke('GameServer/Actor/Generics/TeleportTo');
        patch(require.cache[require.resolve('../src/GameServer/Actor/Generics/TeleportTo')], 'exports',
            (_session, _actor, destination) => teleports.push(destination));
        const Following = invoke('GameServer/Bot/AI/States/FollowingState');
        f.owner.actor.x = 10000;
        const ctx = { session: p.extra, bot: p.extra.actor, player: p.extra.actor,
            role: 'tank', distance: 0, leaderSeated: false, restFormationDistance: 0,
            pulling: { enabled: false }, partyThreat: null, leaderTargetId: null, impairments: {} };
        assert.equal(Following.tickTravel(ctx), true);
        assert(teleports[0].locX > 9000, 'the additional party leader catches up to the real commander, not to its own body');
        p.extra.botStay = true;
        assert.equal(Following.tickTravel(ctx), false, 'Hold keeps an additional leader in place when the commander travels away');
        assert.equal(teleports.length, 1);
        const memberContext = { ...ctx, session: p.mage, bot: p.mage.actor };
        assert.equal(Following.tickTravel(memberContext), true);
        assert(teleports[1].locX > 9000, 'members also catch up to the commander while their bot leader is away');
    }
    {
        const f = fixture();
        const p = commandParty(f);
        f.boss.destId = f.tank.actor.fetchId();
        f.tick(f.damage);
        p.group.raidReadyFor = f.boss.fetchId();
        p.mage.actor.dead = true; p.mage.actor.hp = 0;
        f.owner.actor.dead = true; f.owner.actor.hp = 0;
        p.healer.actor.skills = [new Skill({ selfId: 1016, level: 1, passive: false, mp: 10, distance: 600 })];
        Tactics.support = realSupport; Revival.tick = realRevival;
        assert.equal(Revival.combatResurrectionAllowed(p.extra), true, 'additional parties can resurrect during a raid held by the main tank');
        const rescue = Revival.tick(p.healer, p.extra, f.generics);
        assert.equal(rescue.target, p.mage.actor, 'the additional party rescues its own casualty rather than the dead human in the main party');
        f.tick(p.extra);
        assert.equal(f.attacks.at(-1).s, p.extra, 'survivors keep fighting while their own healer resurrects a casualty');
    }
    {
        const f = fixture(5);
        const p = commandParty(f);
        f.boss.destId = f.owner.actor.fetchId();
        f.tick(p.extra);
        const attacks = f.attacks.length;
        for (const member of [f.owner, f.tank, f.damage, f.healer]) { member.actor.dead = true; member.actor.hp = 0; }
        f.tick(p.extra);
        assert.equal(f.owner.partyRaidEngagement.phase, 'retreat', 'an additional party detects a wiped main party without a living main-party AI tick');
        assert.equal(f.attacks.length, attacks, 'surviving additional parties stop damage after the main tank and main party are lost');
        assert.equal(p.extra.lastDecision.action, 'raid_retreat_tank_lost');
        assert.equal(p.group.active, true);
        f.boss.destId = null;
        for (const member of p.group.members) member.actor.x = 4000;
        invoke('GameServer/Bot/AI/States/FleeingState').tick(p.extra, p.extra.actor, f.generics, f.ai);
        assert.equal(p.extra.lastDecision.action, 'raid_retreat_complete');
        assert.equal(f.owner.partyRaidEngagement, undefined, 'an additional party can complete the shared retreat after the main party wipes');
        assert.equal(p.group.raidReadyFor, undefined);
        assert.equal(f.tick(p.extra), false, 'the next tick must not restore the completed retreat');
    }
    {
        const f = fixture();
        const p = commandParty(f);
        f.tick(f.damage);
        f.owner.actor.destId = null;
        f.damage.actor.hitting = false;
        f.boss.destId = p.extra.actor.fetchId();
        f.owner.actor.fetchClanId = () => 77;
        patch(invoke('GameServer/Clan/ClanService'), 'findById', id => id === 77 ? { leaderId: f.owner.actor.fetchId() } : null);
        assert.equal(Safety.raidHasPartyCombat(f.owner, f.owner.partyRaidEngagement), true,
            'a boss attacking an additional party keeps the shared raid active');
        const later = Date.now() + 20000;
        assert.equal(Safety.syncPlayerPartyRaid(f.owner, later)?.phase, 'combat',
            'the raid must not expire while only the additional party is fighting');
        f.boss.destId = null;
        p.mage.actor.hitting = true;
        p.mage.actor.actionTarget = f.add.fetchId();
        assert.equal(Safety.raidHasPartyCombat(f.owner, f.owner.partyRaidEngagement), true,
            'additional-party attacks on raid minions are also shared combat');

        const Travel = invoke('GameServer/Bot/AI/BotTownTravel');
        assert.equal(Travel.hasCombatThreat(p.extra, p.extra.actor), true,
            'a quiet captain cannot leave while the shared raid is active');
        assert.equal(Travel.request(p.extra, p.extra.actor, f.ai, 'Sell loot.', { allowCompanion: true }), 'deferred');
        assert.equal(p.extra.plan, 'following');

        // A town errand queued before the pull must yield even while its
        // shop callback is waiting. Its old timer cannot reclaim the bot.
        const Shopping = invoke('GameServer/Bot/AI/States/ShoppingState');
        p.extra.plan = 'shopping';
        p.extra.companionShopping = { kind: 'sell_junk' };
        p.extra.shoppingTarget = { town: 'Giran' };
        p.extra.shoppingDoneAnnounced = true;
        p.extra.shoppingRestock = Promise.resolve();
        p.extra.resumeAfterShopping = { plan: 'following', followPlayerSession: p.extra };
        p.extra.townEscape = { token: Symbol('queued-town-escape') };
        p.extra.actor.casting = true;
        Shopping.tick(p.extra, p.extra.actor, f.generics, f.ai);
        assert.equal(p.extra.plan, 'following', 'raid combat preempts an already queued captain shopping visit');
        assert.equal(p.extra.townEscape, undefined, 'the delayed escape cannot teleport the captain out of the raid');
        assert.equal(p.extra.actor.casting, false, 'cancelling an escape releases its cast flag');
        assert.equal(p.extra.shoppingRestock, undefined, 'a stale restock callback loses its ownership token');
        assert.equal(p.extra.companionShopping, undefined);
        assert.equal(p.extra.followPlayerSession, p.extra, 'the captain keeps its local party membership');
        assert.equal(p.group.members.size, 3);
    }
    {
        // Raid combat buff refresh: dedicated buffers (PP/WC/OL) and eligible hybrid
        // healer-buffers (EE/SE) refresh expired regular buffs and post-resurrection
        // recovery buffs in combat without neglecting urgent tank healing or MP reserves.
        const PartyRaidCombat = invoke('GameServer/Bot/AI/PartyRaidCombat');
        const f = fixture(17); // Human player leader is also a Prophet to verify bots do not defer to human
        const sws = session(actor(5, 21), f.owner);
        const prophet = session(actor(6, 17), f.owner);
        const se = session(actor(7, 43), f.owner);
        const bishop = session(actor(8, 16), f.owner);
        const mage = session(actor(9, 27), f.owner);
        for (const member of [sws, prophet, se, bishop, mage]) {
            f.sessions.push(insertSession(member));
            Manager.sessions.push(member);
        }
        const song = new Skill({ selfId: 267, level: 1, passive: false, mp: 60, distance: 1000, buff: 120000 });
        const shield = new Skill({ selfId: 1040, level: 3, passive: false, mp: 35, distance: 600, buff: 1200000 });
        const empower = new Skill({ selfId: 1059, level: 3, passive: false, mp: 39, distance: 600, buff: 1200000 });
        const heal = new Skill({ selfId: 1217, level: 1, passive: false, spell: true, mp: 50, distance: 600, power: 500, hitTime: 5000 });
        sws.actor.skills = [song];
        prophet.actor.skills = [shield];
        f.owner.actor.skills = [shield];
        se.actor.skills = [empower, heal];
        bishop.actor.skills = [heal];
        f.boss.destId = f.tank.actor.fetchId();

        // Positive control: SWS renews missing Song of Warding during raid combat.
        const now = Date.now();
        f.casts.length = 0;
        f.tick(sws, now);
        assert.equal(f.casts.at(-1)?.s, sws, 'Positive control: SWS casts missing Song of Warding during raid combat');
        assert.equal(f.casts.at(-1)?.selfId, 267);
        assert.equal(sws.lastDecision.action, 'raid_rebuff');
        sws.pendingSupportCast = undefined;

        // Apply song across party so music is satisfied, leaving regular buffs expired.
        for (const member of f.sessions) {
            Effects.apply(member.actor, { key: 'song_of_warding', id: 267, level: 1, type: 'buff', durationMs: 120000 });
        }

        // Regression 1: Prophet refreshes expired Shield in raid combat (even alongside a human Prophet).
        f.casts.length = 0;
        prophet.actor.hitting = true;
        f.tick(prophet, now + 500);
        assert.equal(f.casts.at(-1)?.s, prophet, 'Prophet must refresh expired regular buffs during raid combat');
        assert.equal(f.casts.at(-1)?.selfId, 1040);
        assert.equal(prophet.lastDecision.action, 'raid_rebuff');
        assert.equal(prophet.actor.hitting, false, 'Prophet interrupts auto-attack to refresh expired buff');
        prophet.pendingSupportCast = undefined;

        // Regression 2: Shillien Elder (role=healer) refreshes expired Empower on mage when tank is safe & MP >= 50%.
        for (const member of f.sessions) {
            Effects.apply(member.actor, { key: 'shield', id: 1040, level: 3, type: 'buff', durationMs: 1200000 });
            if (member !== mage) {
                Effects.apply(member.actor, { key: 'empower', id: 1059, level: 3, type: 'buff', durationMs: 1200000 });
            }
        }
        f.casts.length = 0;
        f.tick(se, now + 1000);
        assert.equal(f.casts.at(-1)?.s, se, 'Shillien Elder must refresh expired Empower on mage during raid combat');
        assert.equal(f.casts.at(-1)?.selfId, 1059);
        assert.equal(f.casts.at(-1)?.id, mage.actor.fetchId());
        assert.equal(se.lastDecision.action, 'raid_rebuff');
        se.pendingSupportCast = undefined;

        // Safety negative control 1: SE below 50% MP preserves emergency heal reserve and skips combat buffs.
        f.casts.length = 0;
        se.actor.mp = 400;
        f.tick(se, now + 1500);
        assert.equal(f.casts.length, 0, 'SE below 50% MP must not spend heal reserve on combat buffs');
        se.actor.mp = 1000;

        // Safety negative control 2: Tank in rescue HP (<= 50%) blocks SE combat buffs even with incoming heal.
        f.casts.length = 0;
        f.tank.actor.hp = 450;
        bishop.actor.casting = true;
        bishop.actor.attack.activeCast = { target: f.tank.actor, skill: heal, landsAt: now + 5000 };
        f.tick(se, now + 2000);
        assert.equal(f.casts.length, 0, 'SE must not cast buffs while tank is at or below rescue HP');

        // Safety negative control 3: Tank wounded (80% HP) with NO incoming heal blocks SE combat buffs.
        f.casts.length = 0;
        f.tank.actor.hp = 800;
        bishop.actor.casting = false;
        bishop.actor.attack.activeCast = null;
        f.tick(se, now + 2500);
        assert.equal(f.casts.length, 0, 'SE must not cast buffs while tank is below 85% HP with no incoming heal');

        // Positive control for covered tank: Tank at 80% HP WITH Bishop heal incoming lets SE refresh Empower.
        f.casts.length = 0;
        bishop.actor.casting = true;
        bishop.actor.attack.activeCast = { target: f.tank.actor, skill: heal, landsAt: now + 6000 };
        f.tick(se, now + 3000);
        assert.equal(f.casts.at(-1)?.selfId, 1059, 'SE may refresh Empower when wounded tank (>50% HP) is covered by another healer');
        assert.equal(f.casts.at(-1)?.id, mage.actor.fetchId());
        se.pendingSupportCast = undefined;
        bishop.actor.casting = false;
        bishop.actor.attack.activeCast = null;
        f.tank.actor.hp = 1000;

        // Safety negative control 4: SE under direct attack does not pause to cast regular buffs.
        f.casts.length = 0;
        f.add.destId = se.actor.fetchId();
        f.tick(se, now + 3250);
        assert.equal(f.casts.length, 0, 'SE under direct raid add attack must not cast regular buffs');
        f.add.destId = null;

        // Safety negative control 5: Out-of-range recipient is not chased during combat rebuff (castInPlace).
        f.casts.length = 0;
        mage.actor.x = 1200;
        f.tick(se, now + 3500);
        assert.equal(f.casts.length, 0, 'combat rebuff must not cast at or chase an out-of-range recipient');
        mage.actor.x = 0;

        // Regression 3: Post-resurrection recovery (hotRaidNeedsRebuff) includes eligible SE as provider.
        f.casts.length = 0;
        mage.hotRaidNeedsRebuff = true;
        const recoveryCasts = [];
        const directGenerics = {
            skillExec(s, _actor, data) { recoveryCasts.push({ casterId: s.actor.fetchId(), targetId: data.id, skillId: data.selfId }); }
        };
        const seRecovered = PartyRaidCombat.combatRaidBuffs(se, f.tank, [f.tank, mage, se], directGenerics, now + 4000);
        assert.equal(seRecovered, true, 'SE (role=healer) must be eligible to rebuff a resurrected mage during hotRaidNeedsRebuff');
        assert.deepEqual(recoveryCasts, [{ casterId: se.actor.fetchId(), targetId: mage.actor.fetchId(), skillId: 1059 }]);
        se.pendingSupportCast = undefined;
        mage.hotRaidNeedsRebuff = false;
        mage.hotRaidRebuffUntil = undefined;

        // Regression 4 (seated/animated healer + expired pendingSupportCast):
        // A seated SE stands up first without queuing a premature support cast or falling through,
        // waits through the stand-up animation, then casts once standing; an expired pendingSupportCast clears cleanly.
        f.casts.length = 0;
        se.actor.seated = true;
        se.actor.state.fetchAnimated = () => !!se.actor.animated;
        se.actor.state.setAnimated = v => { se.actor.animated = v; };
        try {
            f.tick(se, now + 4500);
            assert.equal(se.actor.seated, false, 'seated SE stands up before casting combat buff');
            assert.equal(se.actor.animated, true, 'stand-up animation starts cleanly');
            assert.equal(f.casts.length, 0, 'seated SE must not dispatch buff skillExec while standing up');
            assert.equal(se.pendingSupportCast, undefined, 'seated SE must not lock pendingSupportCast while standing up');

            f.tick(se, now + 5000);
            assert.equal(se.actor.seated, false, 'standing animation must not re-sit SE');
            assert.equal(f.casts.length, 0, 'SE must wait for stand-up animation before casting buff');
            assert.equal(se.pendingSupportCast, undefined);

            clearTimeout(se.actor.postureTimer);
            se.actor.animated = false;
            f.tick(se, now + 5500);
            assert.equal(f.casts.at(-1)?.selfId, 1059, 'once standing, SE casts Empower cleanly');
            assert.equal(se.lastDecision.action, 'raid_rebuff');

            // Expired pendingSupportCast without active native cast must clear and unlock SE.
            f.casts.length = 0;
            se.pendingSupportCast = { providerId: se.actor.fetchId(), targetId: mage.actor.fetchId(), skillId: 1059, expiresAt: now + 5900 };
            f.tick(se, now + 6000);
            assert.equal(f.casts.at(-1)?.selfId, 1059, 'expired pendingSupportCast must clear instead of permanently locking combatRaidBuffs');
            se.pendingSupportCast = undefined;
        } finally {
            clearTimeout(se.actor.postureTimer);
            se.actor.seated = false;
            se.actor.animated = false;
        }

        // Regression 5 (symmetric underAttackIds):
        // When SE is under add attack while leader needs Empower (higher actionCompare priority)
        // and tank needs Shield, Prophet must NOT defer to attacked SE and must cast Shield on tank.
        Effects.remove(f.owner.actor, 'empower');
        Effects.remove(f.tank.actor, 'shield');
        f.casts.length = 0;
        f.add.destId = se.actor.fetchId();
        f.tick(prophet, now + 6500);
        assert.equal(f.casts.at(-1)?.s, prophet, 'Prophet must cast Shield instead of deferring to an attacked SE');
        assert.equal(f.casts.at(-1)?.selfId, 1040);
        assert.equal(f.casts.at(-1)?.id, f.tank.actor.fetchId());
        prophet.pendingSupportCast = undefined;
        // Positive control on same fixture: when SE is NOT under attack, SE takes leader Empower.
        f.add.destId = null;
        f.casts.length = 0;
        f.tick(se, now + 6600);
        assert.equal(f.casts.at(-1)?.s, se, 'unattacked SE takes leader Empower on the same fixture');
        assert.equal(f.casts.at(-1)?.selfId, 1059);
        assert.equal(f.casts.at(-1)?.id, f.owner.actor.fetchId());
        se.pendingSupportCast = undefined;
        Effects.apply(f.owner.actor, { key: 'empower', id: 1059, level: 3, type: 'buff', durationMs: 1200000 });
        Effects.apply(f.tank.actor, { key: 'shield', id: 1040, level: 3, type: 'buff', durationMs: 1200000 });

        // Regression 6 (transient tank HP dip preserves hotRaidNeedsRebuff):
        // A transient uncovered tank HP dip must not prematurely clear hotRaidNeedsRebuff while SE has >= 50% MP.
        recoveryCasts.length = 0;
        mage.hotRaidNeedsRebuff = true;
        mage.hotRaidRebuffUntil = undefined;
        f.tank.actor.hp = 800; // transient uncovered dip (< 85%)
        assert.equal(PartyRaidCombat.combatRaidBuffs(mage, f.tank, [f.tank, mage, se], directGenerics, now + 7000), false);
        assert.equal(mage.hotRaidNeedsRebuff, true, 'transient uncovered tank HP dip must not clear hotRaidNeedsRebuff when SE has >= 50% MP');
        f.tank.actor.hp = 1000;
        assert.equal(PartyRaidCombat.combatRaidBuffs(se, f.tank, [f.tank, mage, se], directGenerics, now + 8000), true,
            'once tank recovers, SE dispatches pending recovery Empower');
        assert.deepEqual(recoveryCasts, [{ casterId: se.actor.fetchId(), targetId: mage.actor.fetchId(), skillId: 1059 }]);
        se.pendingSupportCast = undefined;
        mage.hotRaidNeedsRebuff = false;
        mage.hotRaidRebuffUntil = undefined;

        // Regression 7 (caster-centered party/ally auras with distance: 40):
        // 3rd-class chants and Pa'agrio auras carry distance: 40 with radius 1000/400; combatRaidBuffs
        // must validate them by aura radius rather than Intent.inRange(distance=40).
        const wc = session(actor(10, 52), f.owner);
        const ol = session(actor(11, 51), f.owner);
        const cov = new Skill({ selfId: 1363, level: 1, passive: false, mp: 100, distance: 40, buff: 300000 });
        const eyeOfPaagrio = new Skill({ selfId: 1364, level: 1, passive: false, mp: 100, distance: 40, buff: 1200000 });
        wc.actor.skills = [cov];
        ol.actor.skills = [eyeOfPaagrio];
        f.tank.actor.x = 200; // > 40 cast distance, <= 400 ally radius and <= 1000 party radius
        const auraCasts = [];
        const auraGenerics = {
            skillExec(s, _actor, data) { auraCasts.push({ casterId: s.actor.fetchId(), targetId: data.id, skillId: data.selfId }); }
        };
        assert.equal(PartyRaidCombat.combatRaidBuffs(wc, f.tank, [f.tank, wc], auraGenerics, now + 9000), true,
            'Warcryer must cast distance-40 party aura Chant of Victory when recipient is 200u away (within 1000 radius)');
        assert.equal(auraCasts.at(-1)?.skillId, 1363);
        wc.pendingSupportCast = undefined;

        // Ally aura (Eye of Paagrio 1364, distance 40, radius 400) for same-clan ally at 200u vs out-of-radius 500u.
        const origTankClan = f.tank.actor.fetchClanId;
        f.tank.actor.fetchClanId = () => 77;
        ol.actor.fetchClanId = () => 77;
        f.sessions.push(insertSession(ol));
        auraCasts.length = 0;
        assert.equal(PartyRaidCombat.combatRaidBuffs(ol, f.tank, [f.tank, ol], auraGenerics, now + 9500), true,
            'Overlord must cast distance-40 ally aura Eye of Paagrio when clanmate is 200u away (within 400 radius)');
        assert.equal(auraCasts.at(-1)?.skillId, 1364);
        ol.pendingSupportCast = undefined;

        // Negative control: Overlord does not cast Eye of Paagrio when the only recipient is 500u away (> 400 radius).
        Effects.apply(ol.actor, { key: 'eye_of_paagrio', id: 1364, level: 1, type: 'buff', durationMs: 1200000 });
        f.tank.actor.x = 500;
        auraCasts.length = 0;
        assert.equal(PartyRaidCombat.combatRaidBuffs(ol, f.tank, [f.tank, ol], auraGenerics, now + 10000), false,
            'Overlord must not cast ally aura Eye of Paagrio when recipient is outside its 400 radius');
        assert.equal(auraCasts.length, 0);
        f.tank.actor.x = 0;
        f.tank.actor.fetchClanId = origTankClan;
    }
    console.log('Player party raid opening, shared tactics, healer stance, sleep, rescue, retreat and teleport checks passed');
} finally {
    for (const restore of restores.reverse()) restore();
}
