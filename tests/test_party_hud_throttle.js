const assert = require('assert');

require('../src/Global');

const BotManager = invoke('GameServer/Bot/BotManager');
const BotAI = invoke('GameServer/Bot/BotAI');
const World = invoke('GameServer/World/World');
const PartyCompanionService = invoke('GameServer/Bot/AI/PartyCompanionService');
const CompanionControl = invoke('GameServer/World/Generics/NpcBypasses/CompanionControl');
const ActorGenerics = invoke(path.actor);
const BotAssault = require('../src/GameServer/Siege/BotAssault');
const BotSiegeMovement = require('../src/GameServer/Siege/BotSiegeMovement');
const HotActorLodPolicy = invoke('GameServer/Bot/AI/HotActorLodPolicy');
const PopulationService = invoke('GameServer/Bot/Population/PopulationService');
const BotGlobalChat = invoke('GameServer/Bot/Population/BotGlobalChat');
const BotPvpDefense = invoke('GameServer/Bot/AI/BotPvpDefense');
const BotTownTravel = invoke('GameServer/Bot/AI/BotTownTravel');
const ClanAllianceSupportAI = invoke('GameServer/Bot/AI/ClanAllianceSupportAI');
const ClanAmbitionQuestAI = invoke('GameServer/Bot/AI/ClanAmbitionQuestAI');
const BuffServiceChat = invoke('GameServer/Bot/Economy/BuffServiceChat');
const ChatArrivalState = invoke('GameServer/Bot/AI/ChatArrivalState');
const BuffService = invoke('GameServer/Bot/Economy/BuffService');
const BotStatus = invoke('GameServer/Bot/AI/BotStatus');
const CompanionInventoryCleanup = invoke('GameServer/Bot/AI/CompanionInventoryCleanup');
const FollowingState = invoke('GameServer/Bot/AI/States/FollowingState');

function actor(id, name) {
    return {
        locX: 0,
        fetchId: () => id,
        fetchName: () => name,
        fetchCp: () => 0,
        fetchMaxCp: () => 0,
        fetchLevel: () => 20,
        fetchClassId: () => 0,
        fetchLocX() { return this.locX; },
        fetchLocY: () => 0,
        fetchLocZ: () => 0,
        fetchIsOnline: () => true,
        hp: 100,
        mp: 100,
        fetchHp() { return this.hp; },
        fetchMaxHp: () => 100,
        fetchMp() { return this.mp; },
        fetchMaxMp: () => 100,
        setHp(value) { this.hp = value; },
        setMp(value) { this.mp = value; },
        state: {
            seated: false,
            fetchSeated() { return this.seated; },
            setSeated(value) { this.seated = value; },
            fetchAnimated: () => false, setAnimated() {},
            fetchDead: () => false,
            fetchTowards: () => false,
            fetchHits: () => false,
            fetchCasts: () => false,
            fetchPickinUp: () => false
        },
        automation: { stopReplenish() {} },
        unselect() {}
    };
}

const originalBotSessions = BotManager.sessions;
const originalWakeup = BotAI.wakeup;
const originalNow = Date.now;
const originalRender = CompanionControl.render;
const originalUpdatePosition = ActorGenerics.updatePosition;
const originalSetTimeout = global.setTimeout;
try {
    let now = 10000;
    Date.now = () => now;
    CompanionControl.render = () => {};
    const packets = [];
    const leaderSession = {
        actor: actor(1, 'leader'),
        dataSendToMe(packet) { packets.push(packet); }
    };
    const companion = actor(2, 'companion');
    const companionSession = {
        actor: companion,
        partyCompanion: true,
        followPlayerSession: leaderSession
    };
    BotManager.sessions = [companionSession];

    PartyCompanionService.updateMember(companionSession);
    assert.strictEqual(packets.filter((packet) => packet[0] === 0x52).length, 1, 'the HUD should receive an initial vitals update');
    assert.strictEqual(packets.filter((packet) => packet[0] === 0xee).length, 0, 'an ordinary AI tick must not resend PartySpelled');

    PartyCompanionService.updateMember(companionSession);
    assert.strictEqual(packets.filter((packet) => packet[0] === 0x52).length, 1, 'repeated AI ticks must not flood PartySmallWindowUpdate');

    companion.locX = 200;
    PartyCompanionService.updateMember(companionSession);
    assert.strictEqual(packets.filter((packet) => packet[0] === 0xa7).length, 2, 'a material movement should still refresh party positions');

    now += 1000;
    PartyCompanionService.updateMember(companionSession);
    assert.strictEqual(packets.filter((packet) => packet[0] === 0x52).length, 2, 'HUD vitals should refresh after the bounded interval');

    const joiningBot = actor(3, 'joining');
    let abortedCasts = 0;
    let clearedAttackTimers = 0;
    let resetAttackQueues = 0;
    let abortedAutomation = 0;
    let urgentWakeups = 0;
    let joinTeleport = null;
    joiningBot.hp = 15;
    joiningBot.mp = 20;
    joiningBot.state.seated = true;
    joiningBot.attack = {
        abortCast() { abortedCasts += 1; },
        clearTimers() { clearedAttackTimers += 1; },
        resetQueuedEvent() { resetAttackQueues += 1; }
    };
    joiningBot.automation.abortAll = () => { abortedAutomation += 1; };
    const joiningSession = {
        accountId: 'bot_joining',
        actor: joiningBot,
        plan: 'resting',
        aiActive: true,
        dataSendToMeAndOthers() {}
    };
    BotAI.wakeup = (session, options) => {
        assert.strictEqual(session, joiningSession, 'party attachment should wake the joining bot session');
        assert.deepStrictEqual(options, { urgent: true }, 'party attachment should bypass a stale background AI timeout');
        assert.ok(joinTeleport, 'party AI must wake only after the join teleport has been scheduled');
        urgentWakeups += 1;
    };
    ActorGenerics.updatePosition = (targetSession, targetActor, destination, options) => {
        joinTeleport = { targetSession, targetActor, destination, options };
    };
    global.setTimeout = (callback) => { callback(); return 1; };
    joiningBot.isDead = () => false;
    joiningBot.clearDestId = () => {};
    BotManager.sessions = [companionSession, joiningSession];
    assert(PartyCompanionService.syncClientDistribution(leaderSession, 0));
    assert.strictEqual(PartyCompanionService.attach(leaderSession, joiningSession), true, 'the invited bot should join the party');
    assert.strictEqual(packets.filter((packet) => packet[0] === 0x4e).at(-1).readInt32LE(5), 0,
        'joining companions inherit the client-reported mode instead of the legacy Random default');
    assert.strictEqual(abortedCasts, 1, 'joining should abort an old cast before changing the bot to party follow');
    assert.strictEqual(clearedAttackTimers, 1, 'joining should clear old attack callbacks before a distant catch-up');
    assert.strictEqual(resetAttackQueues, 1, 'joining should discard queued actions from the bot previous combat');
    assert.strictEqual(abortedAutomation, 2, 'joining should abort the old solo move and clear automation again for teleport');
    assert.strictEqual(urgentWakeups, 1, 'joining should start party follow without waiting for the previous AI schedule');
    assert.strictEqual(joiningBot.fetchHp(), joiningBot.fetchMaxHp(), 'joining companion should restore HP immediately');
    assert.strictEqual(joiningBot.fetchMp(), joiningBot.fetchMaxMp(), 'joining companion should restore MP immediately');
    assert.strictEqual(joiningBot.state.fetchSeated(), false, 'joining companion should stand after the instant recovery');
    assert.strictEqual(joiningSession.plan, 'following', 'joining companion should return to party follow after recovery');
    assert.strictEqual(joinTeleport.targetSession, joiningSession);
    assert.strictEqual(joinTeleport.targetActor, joiningBot);
    assert.deepStrictEqual(joinTeleport.options, { immediateNpcInfo: true, forceRefresh: true }, 'join teleport should complete the authoritative position refresh before AI wakes');
    assert.ok(Math.hypot(joinTeleport.destination.locX, joinTeleport.destination.locY) < 400,
        'the accepted companion should arrive directly beside the leader');

    console.info('party HUD throttling tests passed');
} finally {
    BotManager.sessions = originalBotSessions;
    BotAI.wakeup = originalWakeup;
    Date.now = originalNow;
    CompanionControl.render = originalRender;
    ActorGenerics.updatePosition = originalUpdatePosition;
    global.setTimeout = originalSetTimeout;
}

// Siege companion ticks that return early in BotAssault.tick or recoverGateFloor must still sync party HUD vitals.
{
    const makeSiegeActor = (id, name, { hp = 100, dead = false } = {}) => {
        const mock = {
            hp,
            mp: 100,
            cp: 50,
            dead,
            locX: 0,
            locY: 0,
            locZ: 0,
            fetchId: () => id,
            fetchName: () => name,
            fetchCp() { return this.cp; },
            fetchMaxCp: () => 50,
            fetchHp() { return this.hp; },
            fetchMaxHp: () => 100,
            fetchMp() { return this.mp; },
            fetchMaxMp: () => 100,
            fetchLevel: () => 60,
            fetchClassId: () => 2,
            fetchClanId: () => 0,
            fetchLocX() { return this.locX; },
            fetchLocY() { return this.locY; },
            fetchLocZ() { return this.locZ; },
            fetchIsOnline: () => true,
            isDead() { return this.dead; },
            state: {
                fetchDead() { return mock.dead; },
                fetchSeated: () => false,
                fetchTowards: () => false,
                fetchHits: () => false,
                fetchCasts: () => false,
                fetchPickinUp: () => false
            },
            automation: { stopReplenish() {}, abortAll() {} },
            unselect() {}
        };
        return mock;
    };

    const decodePartyUpdateHp = (packet) => {
        // 0x52: opcode(1) + objectId(4) + utf16le null-terminated name + cp(4) + maxCp(4) + hp(4) + maxHp(4)
        let offset = 5;
        while (offset + 1 < packet.length && packet.readUInt16LE(offset) !== 0) offset += 2;
        offset += 2; // null terminator
        return {
            objectId: packet.readInt32LE(1),
            cp: packet.readInt32LE(offset),
            maxCp: packet.readInt32LE(offset + 4),
            hp: packet.readInt32LE(offset + 8),
            maxHp: packet.readInt32LE(offset + 12)
        };
    };

    const originals = {
        now: Date.now,
        botSessions: BotManager.sessions,
        worldUsers: World.user,
        assaultTick: BotAssault.tick,
        recoverGateFloor: BotSiegeMovement.recoverGateFloor,
        updateMember: PartyCompanionService.updateMember,
        lodEval: HotActorLodPolicy.evaluate,
        lodBudget: HotActorLodPolicy.budgetExceeded,
        lodRefresh: HotActorLodPolicy.shouldRefreshStatus,
        recordHotTick: PopulationService.recordHotTick,
        offerReply: BotGlobalChat.offerReply,
        pvpTick: BotPvpDefense.tick,
        holdMeeting: BotTownTravel.holdMeeting,
        allyTick: ClanAllianceSupportAI.tick,
        ambitionTick: ClanAmbitionQuestAI.tick,
        buffDuty: BuffServiceChat.onDuty,
        chatArrival: ChatArrivalState.tick,
        buyOnAnswer: BuffService.buyOnAnswer,
        getStatus: BotStatus.getStatus,
        announceCap: CompanionInventoryCleanup.announceCapacity,
        followingTick: FollowingState.tick
    };

    try {
        let now = 50000;
        let updateMemberCalls = 0;
        Date.now = () => now;
        HotActorLodPolicy.evaluate = () => ({ tier: 'active' });
        HotActorLodPolicy.budgetExceeded = () => false;
        HotActorLodPolicy.shouldRefreshStatus = () => false;
        PopulationService.recordHotTick = () => {};
        BotGlobalChat.offerReply = () => {};
        BotPvpDefense.tick = () => false;
        BotTownTravel.holdMeeting = () => false;
        ClanAllianceSupportAI.tick = () => false;
        ClanAmbitionQuestAI.tick = () => false;
        BuffServiceChat.onDuty = () => false;
        ChatArrivalState.tick = () => false;
        BuffService.buyOnAnswer = () => false;
        BotStatus.getStatus = () => ({});
        CompanionInventoryCleanup.announceCapacity = () => {};
        FollowingState.tick = () => {};
        BotAssault.tick = () => true;
        BotSiegeMovement.recoverGateFloor = () => false;
        PartyCompanionService.updateMember = function wrappedUpdateMember(...args) {
            updateMemberCalls += 1;
            return originals.updateMember.apply(this, args);
        };

        const siegePackets = [];
        const leaderActor = makeSiegeActor(2000104, 'headless-char-4');
        const leaderSession = {
            actor: leaderActor,
            accountId: 'headless_1',
            dataSendToMe: (pkt) => siegePackets.push(pkt),
            dataSendToOthers: () => {},
            dataSendToMeAndOthers: () => {}
        };
        leaderActor.session = leaderSession;

        const companionActor = makeSiegeActor(2000105, 'headless-char-5', { hp: 100 });
        const companionSession = {
            actor: companionActor,
            accountId: 'bot_headless_5',
            botSession: true,
            partyCompanion: true,
            followPlayerSession: leaderSession,
            plan: 'following',
            dataSendToMe: () => {},
            dataSendToOthers: () => {},
            dataSendToMeAndOthers: () => {}
        };
        companionActor.session = companionSession;
        BotManager.sessions = [companionSession];
        World.user = { sessions: [leaderSession] };

        // Positive control: outside siege (no botSiegeParty), BotAI.tick refreshes PartySmallWindowUpdate (0x52) once.
        siegePackets.length = 0;
        updateMemberCalls = 0;
        companionActor.hp = 80;
        BotAI.tick(companionSession);
        assert.strictEqual(updateMemberCalls, 1, 'positive control: non-siege tick calls updateMember exactly once');
        const controlUpdates = siegePackets.filter((pkt) => pkt[0] === 0x52);
        assert.strictEqual(controlUpdates.length, 1, 'positive control: non-siege BotAI.tick sends PartySmallWindowUpdate (0x52)');
        assert.strictEqual(decodePartyUpdateHp(controlUpdates[0]).hp, 80, 'positive control: HP=80 reported to leader');

        // Throttle preservation: repeated tick within 1000ms does not resend 0x52.
        siegePackets.length = 0;
        now += 200;
        companionActor.hp = 75;
        BotAI.tick(companionSession);
        assert.strictEqual(siegePackets.filter((pkt) => pkt[0] === 0x52).length, 0, 'non-siege tick remains throttled within 1000ms');

        // Siege case 1: companion joins player's siege (botSiegeParty set), takes damage (hp=35) while BotAssault.tick returns early.
        companionSession.botSiegeParty = [leaderActor.fetchId(), companionActor.fetchId()];
        companionSession.botSiegeCastleId = 1;

        siegePackets.length = 0;
        updateMemberCalls = 0;
        now += 2000;
        companionActor.hp = 35;
        BotAI.tick(companionSession);
        assert.strictEqual(updateMemberCalls, 1, 'siege BotAssault early return calls updateMember once');
        const siegeHitUpdates = siegePackets.filter((pkt) => pkt[0] === 0x52);
        assert.strictEqual(
            siegeHitUpdates.length,
            1,
            'Siege companion tick must still send PartySmallWindowUpdate (0x52) to player leader when BotAssault.tick handles the tick'
        );
        assert.strictEqual(decodePartyUpdateHp(siegeHitUpdates[0]).hp, 35, 'Siege party HUD reflects damaged HP=35');

        // Siege case 2: companion dies inside the 1000ms throttle window -> immediate HP=0 refresh, then dead ticks stay throttled.
        siegePackets.length = 0;
        now += 150;
        companionActor.hp = 0;
        companionActor.dead = true;
        BotAI.tick(companionSession);
        const immediateDeathUpdates = siegePackets.filter((pkt) => pkt[0] === 0x52);
        assert.strictEqual(immediateDeathUpdates.length, 1, 'Dead siege companion immediately refreshes PartySmallWindowUpdate (0x52) to 0 HP');
        assert.strictEqual(decodePartyUpdateHp(immediateDeathUpdates[0]).hp, 0, 'Siege party HUD reflects dead HP=0');

        siegePackets.length = 0;
        now += 150;
        BotAI.tick(companionSession);
        assert.strictEqual(siegePackets.filter((pkt) => pkt[0] === 0x52).length, 0, 'Repeated dead siege ticks stay throttled within 1000ms');

        siegePackets.length = 0;
        now += 2000;
        BotAI.tick(companionSession);
        const siegeDeathUpdates = siegePackets.filter((pkt) => pkt[0] === 0x52);
        assert.strictEqual(siegeDeathUpdates.length, 1, 'Dead siege companion refreshes PartySmallWindowUpdate (0x52) after interval');
        assert.strictEqual(decodePartyUpdateHp(siegeDeathUpdates[0]).hp, 0, 'Siege party HUD still reflects dead HP=0');

        // Siege case 3: recoverGateFloor early return also refreshes party HUD without skipping updateMember.
        BotSiegeMovement.recoverGateFloor = () => true;
        companionSession.lastPathfinding = { routeUsable: false };
        companionActor.dead = false;
        companionActor.hp = 55;
        siegePackets.length = 0;
        updateMemberCalls = 0;
        now += 2000;
        BotAI.tick(companionSession);
        assert.strictEqual(updateMemberCalls, 1, 'recoverGateFloor early return calls updateMember once');
        const gateUpdates = siegePackets.filter((pkt) => pkt[0] === 0x52);
        assert.strictEqual(gateUpdates.length, 1, 'recoverGateFloor early return sends PartySmallWindowUpdate (0x52)');
        assert.strictEqual(decodePartyUpdateHp(gateUpdates[0]).hp, 55, 'recoverGateFloor HUD update reflects current HP=55');

        // Negative control: non-companion siege bot never sends party HUD updates.
        const soloSiegeActor = makeSiegeActor(2000106, 'headless-char-6', { hp: 50 });
        const soloSiegeSession = {
            actor: soloSiegeActor,
            accountId: 'bot_headless_6',
            botSession: true,
            partyCompanion: false,
            followPlayerSession: null,
            botSiegeParty: [soloSiegeActor.fetchId()],
            botSiegeCastleId: 1,
            dataSendToMe: () => {},
            dataSendToOthers: () => {},
            dataSendToMeAndOthers: () => {}
        };
        soloSiegeActor.session = soloSiegeSession;
        siegePackets.length = 0;
        updateMemberCalls = 0;
        now += 2000;
        BotAI.tick(soloSiegeSession);
        assert.strictEqual(updateMemberCalls, 0, 'non-companion siege bot does not call updateMember');
        assert.strictEqual(siegePackets.filter((pkt) => pkt[0] === 0x52).length, 0, 'non-companion siege bot emits no party HUD packets');

        // Force flag on updateMember (used by Die.js on lethal companion death) immediately refreshes HP=0 within the throttle window.
        companionActor.hp = 90;
        companionActor.dead = false;
        now += 2000;
        PartyCompanionService.updateMember(companionSession);
        siegePackets.length = 0;
        now += 50;
        companionActor.hp = 0;
        companionActor.dead = true;
        PartyCompanionService.updateMember(companionSession, { force: true });
        const forcedDeathUpdates = siegePackets.filter((pkt) => pkt[0] === 0x52);
        assert.strictEqual(forcedDeathUpdates.length, 1, 'forced companion death update bypasses throttle window');
        assert.strictEqual(decodePartyUpdateHp(forcedDeathUpdates[0]).hp, 0, 'forced companion death update reports HP=0');

        // Direct Die.js integration: lethal companion death immediately emits HP=0 PartySmallWindowUpdate within the throttle window.
        invoke('GameServer/DataCache').init();
        const Actor = invoke('GameServer/Actor/Actor');
        const dieActor = new Actor(null, {
            id: 2000107,
            name: 'headless-char-7',
            title: '',
            race: 0,
            sex: 0,
            classId: 2,
            level: 60,
            exp: 0,
            sp: 0,
            hp: 500,
            maxHp: 500,
            mp: 200,
            maxMp: 200,
            cp: 100,
            maxCp: 100,
            str: 40,
            dex: 30,
            con: 43,
            int: 21,
            wit: 11,
            men: 25,
            locX: 0,
            locY: 0,
            locZ: 0,
            head: 0,
            pAtk: 100,
            pDef: 100,
            mAtk: 50,
            mDef: 100,
            pSpd: 300,
            mSpd: 333,
            runSpd: 115,
            walkSpd: 80,
            crit: 40,
            maxLoad: 50000,
            radius: 9,
            size: 23,
            items: [],
            paperdoll: {}
        });
        const dieCompanionSession = {
            actor: dieActor,
            accountId: 'headless_bot_7',
            botSession: true,
            partyCompanion: true,
            followPlayerSession: leaderSession,
            dataSendToMe: () => {},
            dataSendToOthers: () => {},
            dataSendToMeAndOthers: () => {}
        };
        dieActor.session = dieCompanionSession;
        BotManager.sessions = [companionSession, dieCompanionSession];
        now += 2000;
        PartyCompanionService.updateMember(dieCompanionSession);
        siegePackets.length = 0;
        now += 50;
        dieActor.setHp(0);
        ActorGenerics.die(dieCompanionSession, dieActor);
        const liveDieUpdates = siegePackets.filter((pkt) => pkt[0] === 0x52);
        assert.strictEqual(liveDieUpdates.length, 1, 'Die.js immediately pushes PartySmallWindowUpdate (0x52) for a fallen companion');
        assert.strictEqual(decodePartyUpdateHp(liveDieUpdates[0]).hp, 0, 'Die.js party HUD update reports HP=0');

        // Companion-eligible early returns (e.g. ClanAllianceSupportAI.tick) also sync HUD once via finally.
        companionSession.botSiegeParty = null;
        BotSiegeMovement.recoverGateFloor = () => false;
        ClanAllianceSupportAI.tick = () => true;
        companionActor.dead = false;
        companionActor.hp = 66;
        siegePackets.length = 0;
        updateMemberCalls = 0;
        now += 2000;
        BotAI.tick(companionSession);
        assert.strictEqual(updateMemberCalls, 1, 'ClanAllianceSupportAI early return calls updateMember exactly once');
        const allianceUpdates = siegePackets.filter((pkt) => pkt[0] === 0x52);
        assert.strictEqual(allianceUpdates.length, 1, 'ClanAllianceSupportAI early return emits PartySmallWindowUpdate (0x52)');
        assert.strictEqual(decodePartyUpdateHp(allianceUpdates[0]).hp, 66, 'ClanAllianceSupportAI HUD update reflects HP=66');

        // Cold supply errand early return skips companion HUD sync.
        companionSession.supplyErrandPhase = 'cold';
        siegePackets.length = 0;
        updateMemberCalls = 0;
        now += 2000;
        BotAI.tick(companionSession);
        assert.strictEqual(updateMemberCalls, 0, 'cold supply errand does not run companion HUD sync');
        delete companionSession.supplyErrandPhase;

        // Throwing tick must rethrow and NOT run updateMember in finally.
        ClanAllianceSupportAI.tick = () => { throw new Error('synthetic tick failure'); };
        siegePackets.length = 0;
        updateMemberCalls = 0;
        now += 2000;
        assert.throws(() => BotAI.tick(companionSession), /synthetic tick failure/, 'throwing tick propagates error');
        assert.strictEqual(updateMemberCalls, 0, 'throwing tick must not call updateMember in finally');
        ClanAllianceSupportAI.tick = () => false;

        // Direct leader transfer via PartyCompanionService.attach resets throttle/dead state for the new leader.
        const secondLeaderPackets = [];
        const secondLeaderActor = makeSiegeActor(2000108, 'headless-char-8');
        const secondLeaderSession = {
            actor: secondLeaderActor,
            accountId: 'headless_2',
            dataSendToMe: (pkt) => secondLeaderPackets.push(pkt),
            dataSendToOthers: () => {},
            dataSendToMeAndOthers: () => {}
        };
        secondLeaderActor.session = secondLeaderSession;
        const origBringToLeader = PartyCompanionService.bringToLeader;
        const origWakeup = BotAI.wakeup;
        const origRender = CompanionControl.render;
        try {
            PartyCompanionService.bringToLeader = () => true;
            BotAI.wakeup = () => {};
            CompanionControl.render = () => {};
            companionSession.lastPartyMemberUpdateAt = now;
            companionSession.lastPartyMemberDead = true;
            assert.strictEqual(PartyCompanionService.attach(secondLeaderSession, companionSession, { sendJoin: false }), true);
            assert.strictEqual(companionSession.lastPartyMemberUpdateAt, 0, 'leader transfer resets lastPartyMemberUpdateAt');
            assert.strictEqual(companionSession.lastPartyMemberDead, undefined, 'leader transfer resets lastPartyMemberDead');
            secondLeaderPackets.length = 0;
            PartyCompanionService.updateMember(companionSession);
            assert.strictEqual(secondLeaderPackets.filter((pkt) => pkt[0] === 0x52).length, 1, 'new leader immediately receives PartySmallWindowUpdate (0x52)');
        } finally {
            PartyCompanionService.bringToLeader = origBringToLeader;
            BotAI.wakeup = origWakeup;
            CompanionControl.render = origRender;
        }

        console.info('siege companion party HUD sync tests passed');
    } finally {
        Date.now = originals.now;
        BotManager.sessions = originals.botSessions;
        World.user = originals.worldUsers;
        BotAssault.tick = originals.assaultTick;
        BotSiegeMovement.recoverGateFloor = originals.recoverGateFloor;
        PartyCompanionService.updateMember = originals.updateMember;
        HotActorLodPolicy.evaluate = originals.lodEval;
        HotActorLodPolicy.budgetExceeded = originals.lodBudget;
        HotActorLodPolicy.shouldRefreshStatus = originals.lodRefresh;
        PopulationService.recordHotTick = originals.recordHotTick;
        BotGlobalChat.offerReply = originals.offerReply;
        BotPvpDefense.tick = originals.pvpTick;
        BotTownTravel.holdMeeting = originals.holdMeeting;
        ClanAllianceSupportAI.tick = originals.allyTick;
        ClanAmbitionQuestAI.tick = originals.ambitionTick;
        BuffServiceChat.onDuty = originals.buffDuty;
        ChatArrivalState.tick = originals.chatArrival;
        BuffService.buyOnAnswer = originals.buyOnAnswer;
        BotStatus.getStatus = originals.getStatus;
        CompanionInventoryCleanup.announceCapacity = originals.announceCap;
        FollowingState.tick = originals.followingTick;
    }
}
