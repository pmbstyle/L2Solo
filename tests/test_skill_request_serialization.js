'use strict';

const assert = require('node:assert/strict');
require('../src/Global');

const Request = invoke('GameServer/Actor/Generics/SkillRequest');
const AttackRequest = invoke('GameServer/Actor/Generics/AttackRequest');
const Attack = invoke('GameServer/Actor/Attack');
const Automation = invoke('GameServer/Automation');
const State = invoke('GameServer/Model/State');
const Store = invoke('GameServer/Effects/EffectStore');
const World = invoke('GameServer/World/World');
const Timer = invoke('GameServer/Timer');
const Skill = invoke('GameServer/Model/Skill');
const PvpFlag = invoke('GameServer/Actor/PvpFlag');
const RaidHealQueue = invoke('GameServer/Bot/AI/RaidHealQueue');
const NpcDied = invoke('GameServer/Actor/Generics/NpcDied');
const Generics = invoke(path.actor);
const { registerSessions } = require('./helpers/worldSessions');
const activeSkills = require('../data/Skills/Active/active.json');

(async () => {
    const saved = { npc: World.fetchNpc, user: World.fetchUser, users: World.user,
        peace: utils.isInPeaceZone, random: Math.random, mark: PvpFlag.mark };
    const drain = () => new Promise(setImmediate);
    const sessions = [];
    try {
        PvpFlag.mark = () => {};
        utils.isInPeaceZone = () => false;
        for (const npc of [true, false]) {
            for (const rooted of [false, true]) {
                const casts = [], timers = [], overlaps = [];
                const target = { state: new State(), fetchId: () => npc ? 1000001 : 2000002,
                    fetchLocX: () => 40, fetchLocY: () => 0, fetchLocZ: () => 0,
                    fetchRadius: () => 8, fetchAttackable: () => npc, fetchPvpFlag: () => 1 };
                const skills = new Map([1, 2, 3].map(id => [id, {
                    fetchSelfId: () => id, fetchTargetKind: () => 'enemy',
                    fetchDistance: () => 600, fetchCalculatedHitTime: () => 1000
                }]));
                const actor = { effects: {}, state: new State(), automation: new Automation(), attack: new Attack(),
                    fetchId: () => 2000001, fetchLocX: () => 0, fetchLocY: () => 0, fetchLocZ: () => 0,
                    fetchHead: () => 0, fetchDestId: () => target.fetchId(), fetchMp: () => 100, fetchRadius: () => 8,
                    isDead: () => false, isBlocked() { return this.state.isBlocked(); }, canUseSkill: () => true,
                    skillset: { fetchSkill: id => skills.get(id) },
                    backpack: { fetchEquippedWeapon: () => null, fetchTotalWeaponKind: () => 'Weapon.Knife' } };
                const session = { actor, persistenceMode: 'ephemeral', dataSendToMe() {}, dataSendToMeAndOthers() {} };
                actor.session = session;
                sessions.push(session);
                actor.attack.skillMpCost = () => 0;
                actor.attack.skillUseConditionFailure = () => null;
                actor.attack.beginRemoteCast = (_session, source, _target, skill) => {
                    if (source.state.fetchCasts()) overlaps.push(skill.fetchSelfId());
                    casts.push(skill.fetchSelfId());
                    source.state.setCasts(true);
                    return false;
                };
                actor.attack.queueTimer = (callback, ms) => timers.push({ callback, ms });
                World.fetchNpc = async () => { if (npc) return target; throw new Error('not_npc'); };
                World.fetchUser = async () => target;
                if (rooted) Store.apply(actor, { key: 'root', id: 1201, type: 'debuff', durationMs: 60000 });

                Request(session, actor, { selfId: 1 });
                Request(session, actor, { selfId: 2 });
                Request(session, actor, { selfId: 3 });
                await drain();
                assert.deepEqual(overlaps, [], 'casts must never overlap after an async lookup');
                assert.deepEqual(casts, [1], 'only one of several immediate requests may begin casting');
                assert.equal(timers.length, 1, 'only the accepted cast may schedule its landing');
                assert.equal(actor.attack.queue.data.selfId, 3, 'the latest pending skill must remain queued');

                actor.state.setCasts(false);
                actor.attack.dequeueEvent(session);
                await drain();
                assert.deepEqual(casts, [1, 3], 'the pending skill must begin after the first cast releases its slot');

                actor.state.setCasts(false);
                actor.attack.resetQueuedEvent();
                Request(session, actor, { selfId: 2 });
                actor.state.setHits(true);
                await drain();
                assert.deepEqual(casts, [1, 3], 'an attack started before target lookup completes must retain its slot');
                assert.equal(actor.attack.queue.data.selfId, 2);
                actor.state.setHits(false);
                actor.attack.dequeueEvent(session);
                await drain();
                assert.deepEqual(casts, [1, 3, 2]);

                actor.state.setCasts(false);
                const schedule = actor.automation.scheduleAction;
                let approachCallback;
                actor.automation.scheduleAction = (_session, _actor, _target, _range, callback) => { approachCallback = callback; };
                Request(session, actor, { selfId: 1 });
                await drain();
                actor.state.setCasts(true);
                approachCallback();
                assert.deepEqual(casts, [1, 3, 2], 'arrival must recheck a cast that started during the approach');
                assert.equal(actor.attack.queue.data.selfId, 1);
                actor.automation.scheduleAction = schedule;
                actor.state.setCasts(false);
                actor.attack.dequeueEvent(session);
                await drain();
                assert.deepEqual(casts, [1, 3, 2, 1]);

                actor.state.setCasts(false);
                skills.set(4, { ...skills.get(1), fetchSelfId: () => 4, fetchTargetKind: () => 'self' });
                Request(session, actor, { selfId: 2 });
                Request(session, actor, { selfId: 4 });
                await drain();
                assert.deepEqual(casts, [1, 3, 2, 1, 4], 'an immediate self cast must retain its action slot');
                assert.equal(actor.attack.queue.data.selfId, 2);
                actor.state.setCasts(false);
                actor.attack.dequeueEvent(session);
                await drain();
                assert.deepEqual(casts, [1, 3, 2, 1, 4, 2]);

                actor.state.setCasts(false);
                let attacks = 0;
                actor.attack.meleeHit = () => { attacks++; };
                Request(session, actor, { selfId: 1 });
                AttackRequest(session, actor, { id: target.fetchId(), ctrl: true });
                await drain();
                assert.equal(attacks, 0, 'an attack lookup must not start a swing over an accepted cast');
                assert.equal(actor.attack.queue.name, 'attack');
                actor.state.setCasts(false);
                actor.attack.dequeueEvent(session);
                await drain();
                assert.equal(attacks, 1, 'the pending attack must start after the cast releases its slot');
                assert.deepEqual(overlaps, []);
            }
        }
        const definition = activeSkills.find(row => row.selfId === 1016);
        for (const [kind, distance, rooted] of [
            ['living self', 0, false], ['living bot', 40, false],
            ['living bot', 1000, false], ['living bot', 1000, true],
            ['dead bot', 40, false], ['revived during approach', 1000, false]
        ]) {
            let mp = 100, reuse = false, casterX = 0, arrive;
            const packets = [], timers = [];
            const resurrection = new Skill({ selfId: 1016, ...definition.template, ...definition.time, ...definition.levels[0] });
            const actor = { effects: {}, state: new State(), automation: new Automation(), attack: new Attack(),
                fetchId: () => 2000001, fetchName: () => 'Oracle', fetchLevel: () => 20,
                fetchLocX: () => casterX, fetchLocY: () => 0, fetchLocZ: () => 0, fetchHead: () => 0,
                setLocXYZ(coords) { casterX = coords.locX; }, fetchCollectiveRunSpd: () => 148,
                fetchRadius: () => 8, fetchMp: () => mp, fetchHp: () => 100, fetchMaxHp: () => 100,
                fetchCollectiveCastSpd: () => 333, setMp(value) { mp = value; }, statusUpdateVitals() {},
                isDead() { return this.state.fetchDead(); }, isBlocked() { return this.state.isBlocked(); },
                canUseSkill: () => !reuse, markSkillReuse() { reuse = true; },
                skillset: { fetchSkill: () => resurrection },
                backpack: { fetchEquippedWeapon: () => null, fetchTotalWeaponKind: () => 'Weapon.Staff' } };
            const target = kind === 'living self' ? actor : { state: new State(),
                fetchId: () => 2000002, fetchLocX: () => distance, fetchLocY: () => 0, fetchLocZ: () => 0,
                fetchRadius: () => 8, isDead() { return this.state.fetchDead(); } };
            target.state.setDead(kind === 'dead bot' || kind === 'revived during approach');
            actor.fetchDestId = () => target.fetchId();
            const session = { actor, persistenceMode: 'ephemeral',
                dataSendToMe(packet) { packets.push(packet); },
                dataSendToMeAndOthers(packet) { packets.push(packet); } };
            actor.session = session;
            sessions.push(session);
            if (kind === 'dead bot') {
                session.partyCompanion = true;
                session.followPlayerSession = { partyRevivalAttempt: {
                    providerId: actor.fetchId(), targetId: target.fetchId(), startedAt: Date.now()
                } };
            }
            actor.attack.queueTimer = callback => timers.push(callback);
            if (rooted) Store.apply(actor, { key: 'root', id: 1201, type: 'debuff', durationMs: 60000 });
            if (kind === 'revived during approach') {
                actor.automation.scheduleAction = (_session, _actor, _target, _range, callback) => { arrive = callback; };
            }
            World.fetchNpc = async () => { throw new Error('not_npc'); };
            World.fetchUser = async () => target;

            Request(session, actor, { selfId: 1016 });
            await drain();
            if (kind === 'revived during approach') {
                target.state.setDead(false);
                arrive();
            }
            const started = packets.some(packet => packet[0] === 0x48);
            if (kind === 'dead bot') {
                assert.equal(started, true, 'Resurrection must still start on a dead character');
                assert.equal(actor.canUseSkill(resurrection), false, 'a valid Resurrection starts its reuse');
                assert.equal(session.followPlayerSession.partyRevivalAttempt.casting, true,
                    'native acceptance must protect even a Resurrection that lands between AI ticks');
                actor.automation.abortAll(actor, { notifyClient: false });
                continue;
            }

            assert.equal(started, false, `Resurrection must not animate on ${kind}`);
            assert(!packets.some(packet => packet[0] === 0x60 || packet[0] === 0x01),
                'a rejected Resurrection must not move toward a living target');
            const errors = packets.filter(packet => packet[0] === 0x64).map(packet => packet.readUInt32LE(1));
            assert.deepEqual(errors, [109], `Resurrection on ${kind} must immediately report Incorrect target`);
            assert(packets.some(packet => packet[0] === 0x25), 'the rejected cast must release the client action');
            while (timers.length) timers.shift()();
            assert.equal(mp, 100, `Resurrection on ${kind} must not consume MP after the cast time`);
            assert.equal(actor.canUseSkill(resurrection), true, 'a rejected Resurrection must remain available');
            assert.equal(target.state.fetchDead(), false, 'a rejected Resurrection must leave its living target alive');
        }
        Math.random = () => 0.5;
        for (const [id, kind, distance, rooted] of [
            [1031, 'animal', 40, false], [1031, 'plant', 1000, false], [1031, 'beast', 1000, true],
            [1031, 'player', 40, false], [1031, 'undead', 40, false],
            [1031, 'undead summon', 40, false], [1031, 'party summon', 1000, false],
            [1031, 'town summon', 1000, false], [1031, 'summon entering town', 40, false],
            [1031, 'changed during approach', 1000, false],
            [1031, 'direct cast', 40, false],
            [49, 'beast', 40, false], [1028, 'beast', 40, false],
            [1034, 'beast', 40, false], [1042, 'beast', 40, false]
        ]) {
            const definition = activeSkills.find(row => row.selfId === id);
            const spell = new Skill({ selfId: id, ...definition.template, ...definition.time, ...definition.levels[0] });
            let mp = 100, reuse = false, casterX = 0, arrive, aggro = 0;
            const summon = kind.includes('summon');
            const protectedSummon = ['party summon', 'town summon'].includes(kind);
            let undead = summon || ['undead', 'changed during approach'].includes(kind);
            const packets = [], timers = [];
            const actor = { effects: {}, state: new State(), automation: new Automation(), attack: new Attack(),
                fetchId: () => 2000001, fetchName: () => 'Shillien Oracle', fetchLevel: () => 40,
                fetchLocX: () => casterX, fetchLocY: () => 0, fetchLocZ: () => 0, fetchHead: () => 0,
                setLocXYZ(coords) { casterX = coords.locX; }, fetchCollectiveRunSpd: () => 148,
                fetchRadius: () => 8, fetchMp: () => mp, fetchHp: () => 100, fetchMaxHp: () => 100,
                fetchCollectiveCastSpd: () => 333, fetchCollectiveMAtk: () => 100,
                setMp(value) { mp = value; }, statusUpdateVitals() {},
                isDead() { return this.state.fetchDead(); }, isBlocked() { return this.state.isBlocked(); },
                canUseSkill: () => !reuse, markSkillReuse() { reuse = true; },
                skillset: { fetchSkill: () => spell },
                backpack: { fetchEquippedWeapon: () => null, fetchTotalWeaponKind: () => 'Weapon.Staff' } };
            const target = { state: new State(), hp: 1000, fetchId: () => kind === 'player' ? 2000002 : 1000001,
                fetchLocX: () => distance, fetchLocY: () => 0, fetchLocZ: () => 0, fetchHead: () => 0,
                fetchRadius: () => 8, isDead() { return this.state.fetchDead(); },
                fetchAttackable: () => kind !== 'player' && !summon, fetchUndead: () => undead,
                fetchIsSummon: () => summon, fetchPvpFlag: () => 1,
                fetchName: () => 'Target', fetchLevel: () => 20, fetchCollectiveMDef: () => 50,
                fetchHp() { return this.hp; }, setHp(value) { this.hp = value; },
                broadcastVitals() {}, automation: { replenishVitals() {} },
                enterCombatState() { aggro++; } };
            if (kind !== 'player') target.fetchKind = () => summon ? 'Summon' : 'Monster';
            actor.fetchDestId = () => target.fetchId();
            const session = { actor, persistenceMode: 'ephemeral',
                dataSendToMe(packet) { packets.push(packet); },
                dataSendToMeAndOthers(packet) { packets.push(packet); } };
            actor.session = session;
            sessions.push(session);
            if (summon) {
                const owner = { fetchId: () => 2000002, fetchPvpFlag: () => 1 };
                owner.session = { actor: owner, partyCompanion: kind === 'party summon', followPlayerSession: session };
                target.fetchOwnerId = owner.fetchId;
                registerSessions([session, owner.session]);
            }
            utils.isInPeaceZone = x => kind === 'town summon' && x === distance;
            actor.attack.queueTimer = callback => timers.push(callback);
            actor.automation.replenishVitals = () => {};
            if (rooted) Store.apply(actor, { key: 'root', id: 1201, type: 'debuff', durationMs: 60000 });
            if (kind === 'changed during approach') {
                actor.automation.scheduleAction = (_session, _actor, _target, _range, callback) => { arrive = callback; };
            }
            World.fetchNpc = async () => { if (kind === 'player') throw new Error('not_npc'); return target; };
            World.fetchUser = async () => target;

            if (kind === 'direct cast') actor.attack.remoteHit(session, target, spell);
            else Request(session, actor, { selfId: id, ctrl: true });
            await drain();
            if (kind === 'changed during approach') {
                undead = false;
                arrive();
            }
            const started = packets.some(packet => packet[0] === 0x48);
            if (kind === 'summon entering town') {
                Generics.moveTo(session, actor, {
                    from: { locX: 0, locY: 0, locZ: 0 },
                    to: { locX: -500, locY: 0, locZ: 0 }
                });
                assert.equal(actor.attack.queue.name, 'move');
                utils.isInPeaceZone = x => x === distance;
            }
            while (timers.length) timers.shift()();
            if (protectedSummon || kind === 'summon entering town') {
                assert.equal(started, !protectedSummon, `cast start must respect the protection on ${kind}`);
                assert(!packets.some(packet => packet[0] === 0x60));
                assert.equal(target.hp, 1000, `a hostile spell must leave the protected ${kind} unharmed`);
                assert.equal(mp, 100, `a blocked spell against ${kind} must preserve MP`);
                assert.equal(actor.state.fetchCasts(), false);
                assert(packets.some(packet => packet[0] === 0x25));
                if (protectedSummon) {
                    assert(!packets.some(packet => packet[0] === 0x01));
                } else {
                    assert(packets.some(packet => packet[0] === 0x49), 'the C4 client must see the cast cancelled');
                    assert(packets.some(packet => packet[0] === 0x01), 'a cancelled cast must release queued movement');
                    assert.equal(actor.attack.queue.name, undefined);
                }
                continue;
            }
            if (kind === 'undead' || kind === 'undead summon') {
                assert.equal(started, true, `${spell.fetchName()} must animate on ${kind}`);
                assert.equal(mp, 100 - spell.fetchConsumedMp(), 'a valid undead cast must consume its MP');
                assert.equal(actor.canUseSkill(spell), false, 'a valid undead cast must start its reuse');
                assert(target.hp < 1000, 'Disrupt Undead must still damage undead targets');
                continue;
            }
            assert.equal(started, false, `${spell.fetchName()} must not animate on ${kind}`);
            assert(!packets.some(packet => packet[0] === 0x60 || packet[0] === 0x01),
                'an invalid undead-only cast must not approach its target');
            assert.deepEqual(packets.filter(packet => packet[0] === 0x64).map(packet => packet.readUInt32LE(1)),
                [109], `${spell.fetchName()} must report Incorrect target on ${kind}`);
            assert(packets.some(packet => packet[0] === 0x25), 'an invalid undead-only cast must release the client action');
            assert.equal(mp, 100, 'an invalid undead-only cast must preserve MP after the cast time');
            assert.equal(actor.canUseSkill(spell), true, 'an invalid undead-only cast must preserve reuse');
            assert.equal(target.hp, 1000, 'an invalid undead-only cast must preserve target HP');
            assert.equal(aggro, 0, 'an invalid undead-only cast must not provoke the target');
        }

        // Missing-target SkillExec regression (TON14/L2Solo#95):
        // 1) Missing target cancels RaidHealQueue reservation, sends actionFailed (0x25),
        //    and does not log user_not_found. Positive control on same fixture still heals.
        // 2) Sync error inside NPC branch logs real error instead of falling through to fetchUser.
        // 3) Removing a swept/dead NPC clears stale destId & queued targeted skill, while
        //    an explicit-target skill queued via SkillExec preserves its target on dequeue.
        const savedWarn = utils.infoWarn;
        const warnings = [];
        utils.infoWarn = (scope, msg) => warnings.push(`${scope}: ${msg}`);
        try {
            const packets = [];
            const healedTargets = [];
            const healSkill = {
                fetchSelfId: () => 1011,
                fetchName: () => 'Heal',
                fetchTargetKind: () => 'friendly',
                fetchDistance: () => 600,
                fetchCalculatedHitTime: () => 500,
                fetchHitTime: () => 500,
                fetchSpell: () => true
            };
            const attackSkill = {
                fetchSelfId: () => 1230,
                fetchName: () => 'Prominence',
                fetchTargetKind: () => 'enemy',
                fetchDistance: () => 600,
                fetchCalculatedHitTime: () => 500,
                fetchHitTime: () => 500,
                fetchSpell: () => true
            };
            const healer = {
                effects: {},
                state: new State(),
                automation: new Automation(),
                attack: new Attack(),
                destId: 999001,
                fetchId: () => 2100001,
                fetchName: () => 'headless-char-healer',
                fetchLocX: () => 0, fetchLocY: () => 0, fetchLocZ: () => 0, fetchHead: () => 0,
                fetchRadius: () => 8,
                fetchHp: () => 100, fetchMaxHp: () => 100,
                fetchMp: () => 100,
                fetchCollectiveCastSpd: () => 333,
                fetchDestId() { return this.destId; },
                setDestId(id) { this.destId = id; },
                isDead: () => false,
                isBlocked() { return this.state.isBlocked(); },
                canUseSkill: () => true,
                skillset: { fetchSkill: (id) => (id === 1011 ? healSkill : id === 1230 ? attackSkill : null) },
                backpack: { fetchEquippedWeapon: () => null, fetchTotalWeaponKind: () => 'Weapon.Staff' }
            };
            const healerSession = {
                accountId: 'headless-account-healer',
                actor: healer,
                persistenceMode: 'ephemeral',
                dataSendToMe(packet) { packets.push(packet); },
                dataSendToMeAndOthers(packet) { packets.push(packet); }
            };
            healer.session = healerSession;
            sessions.push(healerSession);
            healer.attack.remoteHit = (_session, target, skill) => {
                healedTargets.push({ targetId: target.fetchId(), skillId: skill.fetchSelfId() });
            };

            const ally = {
                state: new State(),
                fetchId: () => 2100002,
                fetchLocX: () => 40, fetchLocY: () => 0, fetchLocZ: () => 0,
                fetchRadius: () => 8,
                fetchHp: () => 20, fetchMaxHp: () => 100,
                isDead: () => false
            };
            const now = Date.now();
            const missingReservationId = RaidHealQueue.reserveRequest(healerSession, ally, {
                castMs: 500,
                members: [healerSession, { actor: ally }],
                raidTank: ally,
                recipients: [ally],
                skill: healSkill
            }, now);
            assert.equal(RaidHealQueue.pending(healerSession, now)?.id, missingReservationId);

            World.fetchNpc = async () => { throw undefined; };
            World.fetchUser = async () => { throw new Error('user_not_found'); };
            Generics.skillExec(healerSession, healer, {
                id: 999001,
                selfId: 1011,
                ctrl: false,
                raidHealRequestId: missingReservationId
            });
            await drain();
            assert.equal(RaidHealQueue.pending(healerSession, now), null,
                'missing target in SkillExec must release the RaidHealQueue reservation');
            assert(packets.some((packet) => packet?.[0] === 0x25),
                'missing target in SkillExec must send actionFailed (0x25) to the player');
            assert.equal(warnings.some((line) => line.includes('user_not_found')), false,
                'missing target in SkillExec must not log user_not_found warnings');

            // Positive control on the same fixture: live ally target consumes reservation and casts.
            const liveReservationId = RaidHealQueue.reserveRequest(healerSession, ally, {
                castMs: 500,
                members: [healerSession, { actor: ally }],
                raidTank: ally,
                recipients: [ally],
                skill: healSkill
            }, now);
            World.fetchUser = async (id) => {
                if (id === ally.fetchId()) return ally;
                throw new Error('user_not_found');
            };
            Generics.skillExec(healerSession, healer, {
                id: ally.fetchId(),
                selfId: 1011,
                ctrl: false,
                raidHealRequestId: liveReservationId
            });
            await drain();
            assert.deepEqual(healedTargets, [{ targetId: ally.fetchId(), skillId: 1011 }],
                'positive control: valid target must still consume RaidHealQueue and cast');

            // Sync throw inside NPC branch must log actual error, not fall through to fetchUser.
            let fetchUserCallsOnNpcError = 0;
            World.fetchNpc = async () => ({
                fetchId: () => { throw new Error('synthetic_npc_branch_bug'); }
            });
            World.fetchUser = async () => {
                fetchUserCallsOnNpcError += 1;
                throw new Error('user_not_found');
            };
            const prevValidate = healer.attack.validateSkillTarget;
            healer.attack.validateSkillTarget = (_s, _a, target) => {
                target.fetchId();
                return true;
            };
            Generics.skillExec(healerSession, healer, { id: 999002, selfId: 1230, ctrl: true });
            await drain();
            healer.attack.validateSkillTarget = prevValidate;
            assert.equal(fetchUserCallsOnNpcError, 0,
                'sync error inside NPC branch must not fall back to World.fetchUser');
            assert(warnings.some((line) => line.includes('synthetic_npc_branch_bug')),
                'sync error inside NPC branch must be logged with its real error');

            // Removing an NPC clears stale destId and queued targeted skill on that NPC,
            // while a retargeted selection-driven skill survives removal of the previous target
            // and an explicit-target skill queued via SkillExec preserves its target on dequeue.
            healer.setDestId(888001);
            healer.state.setCasts(true);
            Request(healerSession, healer, { selfId: 1230, ctrl: true });
            assert.equal(healer.attack.queue.name, 'skill');
            NpcDied.clearRemovedNpcTarget({ user: { sessions: [healerSession] } }, 888001);
            assert.equal(healer.fetchDestId(), undefined, 'removing an NPC must clear stale destId');
            assert.equal(healer.attack.queue.name, undefined, 'removing an NPC must clear queued skill targeting it');

            const mobB = {
                state: new State(),
                fetchId: () => 888002,
                fetchLocX: () => 20, fetchLocY: () => 0, fetchLocZ: () => 0,
                fetchRadius: () => 8, fetchAttackable: () => true, isDead: () => false
            };
            healer.setDestId(888001);
            healer.state.setCasts(true);
            Request(healerSession, healer, { selfId: 1230, ctrl: true });
            assert.equal(healer.attack.queue.name, 'skill');
            assert.equal(healer.attack.queue.data.fromSelection, true);
            healer.setDestId(mobB.fetchId());
            NpcDied.clearRemovedNpcTarget({ user: { sessions: [healerSession] } }, new Set([888001, 888998]));
            assert.equal(healer.fetchDestId(), mobB.fetchId(), 'retargeted destId must survive removal of old mob A');
            assert.equal(healer.attack.queue.name, 'skill',
                'retargeted fromSelection queued skill must survive removal of previous target mob A');
            World.fetchNpc = async (id) => {
                if (id === mobB.fetchId()) return mobB;
                throw new Error('npc_not_found');
            };
            World.fetchUser = async () => { throw new Error('user_not_found'); };
            healer.state.setCasts(false);
            healer.attack.dequeueEvent(healerSession);
            await drain();
            assert.deepEqual(healedTargets[healedTargets.length - 1], { targetId: mobB.fetchId(), skillId: 1230 },
                'positive control: retargeted fromSelection queued skill casts on mob B after mob A disappears');

            healer.setDestId(888999);
            healer.state.setCasts(true);
            Generics.skillExec(healerSession, healer, { id: ally.fetchId(), selfId: 1011, ctrl: false });
            assert.equal(healer.attack.queue.name, 'skill');
            World.fetchNpc = async () => { throw undefined; };
            World.fetchUser = async (id) => {
                if (id === ally.fetchId()) return ally;
                throw new Error('user_not_found');
            };
            healer.state.setCasts(false);
            healer.attack.dequeueEvent(healerSession);
            await drain();
            assert.deepEqual(healedTargets[healedTargets.length - 1], { targetId: ally.fetchId(), skillId: 1011 },
                'queued SkillExec with explicit target must not be overwritten by stale actor.fetchDestId()');
        } finally {
            utils.infoWarn = savedWarn;
        }
        await testSkillSwitchDuringApproach();
    } finally {
        sessions.forEach(session => session.actor.automation.abortAll(session.actor, { notifyClient: false }));
        World.fetchNpc = saved.npc; World.fetchUser = saved.user; World.user = saved.users;
        utils.isInPeaceZone = saved.peace;
        PvpFlag.mark = saved.mark;
        Math.random = saved.random;
    }
    console.log('Async skill request serialization, queued casts and restricted target checks passed');
})().catch(error => { console.error(error); process.exitCode = 1; });

async function testSkillSwitchDuringApproach() {
    const saved = {
        npc: World.fetchNpc,
        start: Timer.start,
        clear: Timer.clear,
        setTimeout: global.setTimeout,
        clearTimeout: global.clearTimeout
    };
    let timerStarts = 0;
    const drain = () => new Promise(setImmediate);
    try {
        global.setTimeout = (cb, ms) => ({ cb, ms, unref() {} });
        global.clearTimeout = () => {};
        Timer.start = (handler, cb, ms) => { timerStarts += 1; handler.timer = { cb, ms }; };
        Timer.clear = (handler) => { delete handler.timer; };

        const mob = {
            fetchId: () => 1000034,
            fetchLocX: () => 300,
            fetchLocY: () => 0,
            fetchLocZ: () => 0,
            fetchRadius: () => 10,
            fetchAttackable: () => true,
            isDead: () => false,
            state: new State(),
            effects: {}
        };
        const meleeSkillA = { fetchSelfId: () => 3, fetchTargetKind: () => 'enemy', fetchDistance: () => 40, fetchCalculatedHitTime: () => 1000 };
        const meleeSkillC = { fetchSelfId: () => 16, fetchTargetKind: () => 'enemy', fetchDistance: () => 40, fetchCalculatedHitTime: () => 1000 };
        const rangedSkillB = { fetchSelfId: () => 1177, fetchTargetKind: () => 'enemy', fetchDistance: () => 600, fetchCalculatedHitTime: () => 1000 };
        const skills = new Map([[3, meleeSkillA], [16, meleeSkillC], [1177, rangedSkillB]]);

        const casts = [];
        const actor = {
            x: 0, y: 0, z: 0,
            effects: {},
            state: new State(),
            automation: new Automation(),
            attack: new Attack(),
            fetchId: () => 2000034,
            fetchLocX() { return this.x; },
            fetchLocY() { return this.y; },
            fetchLocZ() { return this.z; },
            setLocXYZ(c) { this.x = c.locX; this.y = c.locY; this.z = c.locZ; },
            fetchHead: () => 0,
            fetchRadius: () => 10,
            fetchCollectiveRunSpd: () => 120,
            fetchDestId: () => mob.fetchId(),
            isDead: () => false,
            isBlocked: () => false,
            canUseSkill: () => true,
            skillset: { fetchSkill: (id) => skills.get(id) }
        };
        const session = { actor, accountId: 'headless_1', dataSendToMe() {}, dataSendToMeAndOthers() {} };
        actor.session = session;
        actor.attack.remoteHit = (_s, _t, sk) => casts.push(sk.fetchSelfId());
        World.fetchNpc = async () => mob;

        // Start running toward mob at 300u with melee skill A (range 40).
        Request(session, actor, { selfId: 3 });
        await drain();
        assert.strictEqual(actor.state.fetchTowards(), 'remote', 'baseline: running toward target with skill A');
        const startsAfterA = timerStarts;

        // Positive control: pressing the SAME skill A again must NOT restart the approach timer.
        Request(session, actor, { selfId: 3 });
        await drain();
        assert.strictEqual(timerStarts, startsAfterA, 'positive control: duplicate click of same skill A does not restart approach');

        // Switching to a DIFFERENT out-of-range skill C (selfId 16) replaces approach A, deduplicates C, and only casts C.
        Request(session, actor, { selfId: 16 });
        await drain();
        assert.strictEqual(actor.state.fetchTowards(), 'remote', 'switching to another out-of-range skill keeps remote approach');
        assert.strictEqual(timerStarts, startsAfterA + 1, 'switching to a different out-of-range skill replaces the approach');
        const startsAfterC = timerStarts;
        Request(session, actor, { selfId: 16 });
        await drain();
        assert.strictEqual(timerStarts, startsAfterC, 'duplicate click of new skill C does not restart approach');

        // Switching to a DIFFERENT offensive skill B (ranged 600u, already in range of 300u mob) must override and execute immediately.
        Request(session, actor, { selfId: 1177 });
        await drain();
        assert.deepStrictEqual(
            casts,
            [1177],
            `Switching to a different skill (1177) targeting the same mob while approaching with another skill must execute 1177, got casts=${JSON.stringify(casts)}`
        );
        assert.strictEqual(actor.automation.fetchPendingSkillId(), null, 'pending approached skill ID clears once skill dispatches');
    } finally {
        World.fetchNpc = saved.npc;
        Timer.start = saved.start;
        Timer.clear = saved.clear;
        global.setTimeout = saved.setTimeout;
        global.clearTimeout = saved.clearTimeout;
    }
}
