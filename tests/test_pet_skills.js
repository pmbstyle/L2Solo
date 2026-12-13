const assert = require('assert');
require('../src/Global');
const DataCache = invoke('GameServer/DataCache');
const World = invoke('GameServer/World/World');
const Backpack = invoke('GameServer/Actor/Backpack');
const Rules = invoke('GameServer/Pets/PetRules');
const Skills = invoke('GameServer/Npc/NpcSkills');
const Control = invoke('GameServer/Npc/SummonControl');
const AI = invoke('GameServer/Pets/BabyPetAI');
const Effects = invoke('GameServer/Effects/EffectStore');
const wait = ms => new Promise(resolve=>setTimeout(resolve,ms));
function sessionFor(backpack, skill, options = {}) {
    let hp = 100;
    let mp = options.mp ?? 100;
    let casts = false;
    let destId = options.destId;
    const loc = {
        locX: options.locX ?? 1000,
        locY: options.locY ?? 2000,
        locZ: options.locZ ?? -50
    };
    const actor = {
        backpack,
        skillset: { fetchSkill: () => skill },
        summon: options.summon || null,
        fetchId: () => 2000001,
        fetchName: () => 'Summoner',
        fetchTitle: () => '',
        fetchRace: () => 0,
        fetchSex: () => 0,
        fetchClassId: () => 0,
        fetchLevel: () => 65,
        fetchExp: () => 0,
        fetchSp: () => 0,
        fetchStr: () => 40,
        fetchDex: () => 30,
        fetchCon: () => 43,
        fetchInt: () => 21,
        fetchWit: () => 11,
        fetchMen: () => 25,
        fetchLocX: () => loc.locX,
        fetchLocY: () => loc.locY,
        fetchLocZ: () => loc.locZ,
        setLocXYZ(coords) {
            loc.locX = coords.locX;
            loc.locY = coords.locY;
            loc.locZ = coords.locZ;
        },
        fetchHead: () => 0,
        fetchRadius: () => 10,
        fetchDestId: () => destId,
        clearDestId() { destId = undefined; },
        setDestId(value) { destId = value; },
        fetchIsOnline: () => true,
        fetchMp: () => mp,
        setMp(value) { mp = value; },
        fetchMaxMp: () => 100,
        fetchCp: () => 0,
        fetchMaxCp: () => 0,
        fetchMaxLoad: () => 1000,
        fetchCollectivePAtk: () => 1,
        fetchCollectivePDef: () => 1,
        fetchCollectiveEvasion: () => 1,
        fetchCollectiveAccur: () => 1,
        fetchCollectiveCritical: () => 1,
        fetchCollectiveMAtk: () => 1,
        fetchCollectiveMDef: () => 1,
        fetchPvpFlag: () => 0,
        fetchKarma: () => 0,
        fetchCollectiveRunSpd: () => 1,
        fetchCollectiveWalkSpd: () => 1,
        fetchSwim: () => 0,
        fetchAtkSpdMultiplier: () => 1,
        fetchSize: () => 1,
        fetchHair: () => 0,
        fetchHairColor: () => 0,
        fetchFace: () => 0,
        fetchIsGM: () => 0,
        fetchPrivateStoreType: () => 0,
        fetchIsCrafter: () => 0,
        fetchPk: () => 0,
        fetchPvp: () => 0,
        fetchRecRemain: () => 0,
        fetchEvalScore: () => 0,
        fetchHp: () => hp,
        setHp(value) { hp = value; },
        fetchMaxHp: () => 100,
        fetchCollectiveCastSpd: () => 333,
        fetchCollectiveAtkSpd: () => 333,
        statusUpdateVitals() {},
        isDead: () => false,
        automation: { replenishVitals() {}, abortAll() {} },
        state: {
            fetchDead: () => false,
            fetchHits: () => false,
            fetchSeated: () => false,
            fetchWalkin: () => false,
            fetchCombats: () => false,
            fetchStateInvisible: () => false,
            setHits() {},
            setCasts(value) { casts = value; },
            fetchCasts: () => casts
        }
    };

    return {
        actor,
        packets: [],
        dataSendToMe(packet) {
            this.packets.push(packet);
        },
        dataSendToMeAndOthers(packet) {
            this.packets.push(packet);
        }
    };
}
let session;
async function main() {
    DataCache.init();
    const expectedMp = {
        4710:[3,5,7,9,12,14,17,18,18,19,20,20],
        4711:[46,76,104,139,179,220,258,275,288,298,305,309],
        4712:[6,6,7,7,8,8,9,9,10,10,11,11],
        4713:[5,9,11,15,19,23,27,28,30,30,32,32],
        4717:[5,8,12,17,20,25,29,32,33,33,34,34],
        4718:[33,59,88,122,159,195,228,242,252,259,262,262]
    };
    const data=require('../data/Pets/c4-skills.json');
    for(const template of data.skills) assert.deepStrictEqual(template.levels.map(row=>row.mp),expectedMp[template.selfId],`C4 MP table ${template.selfId}`);
    for(const [level,wanted] of [[9,1],[26,2],[35,3],[55,5],[69,6],[70,7],[74,7],[75,8],[79,8],[80,9]]) assert.strictEqual(Rules.skillLevel(level),wanted);
    for(const [npcId,wanted] of [[12077,[]],[12311,[4710,4711]],[12526,[4710,4711]],[12312,[4712,4713]],[12527,[4712,4713]],[12313,[]],[12528,[]],[12780,[4717,4718]],[12781,[4717,4718]],[12782,[4717,4718]]]) {
        assert.deepStrictEqual(Skills.forNpc({fetchSelfId:()=>npcId,fetchIsPet:()=>true,fetchLevel:()=>55}).map(s=>s.fetchSelfId()),wanted);
    }
    session=sessionFor(new Backpack({items:[],paperdoll:Array.from({length:16},()=>({}))}));
    session.persistenceMode='ephemeral';session.actor.session=session;
    session.actor.fetchMaxHp=()=>3000;session.actor.setHp(1500);
    World.user={sessions:[session]};World.npc={spawns:[],grid:{},nextId:9000001};
    async function spawn(itemId,level) {
        session.actor.backpack.insertItem(itemId,itemId,{amount:1,petData:{level}});
        session.actor.backpack.spawnPetFromItem(session,{itemObjectId:itemId,npcId:Rules.TYPES[itemId].npcId});
        const pet=session.actor.pet; assert(pet);await pet.persistTail;
        clearInterval(pet.timer.babyHeal);clearInterval(pet.timer.petFeed);Control.stop(session,pet);
        return pet;
    }
    async function dismiss() {const pet=session.actor.pet;Control.unsummon(session,session.actor,pet);await pet.teardownTail;}
    async function heal(pet,hp,skillId,cost,power) {
        pet.automation.stopReplenish();pet.skillReuseUntil.clear();pet.setMp(pet.fetchMaxMp());
        session.actor.setHp(hp);session.packets.length=0;
        const skill=Skills.forNpc(pet).find(s=>s.fetchSelfId()===skillId);
        assert.strictEqual(skill.fetchConsumedMp(),cost);assert.strictEqual(skill.fetchPower(),power);
        const ownerMp=session.actor.fetchMp();
        assert(AI.tick(pet,()=>0));
        assert.strictEqual(session.packets.some(packet=>packet[0]===0x2b),false,
            'a baby pet healing its owner outside combat must not announce an attack stance');
        assert.strictEqual(pet.fetchMp(),pet.fetchMaxMp(),'no initial MP cost: charged when heal lands');
        await wait(skill.fetchHitTime()*333/pet.fetchCollectiveCastSpd()+150);
        pet.automation.stopReplenish();
        assert.strictEqual(session.actor.fetchHp(),hp+power,'sourced flat heal, not percent or invented M.Atk bonus');
        assert.strictEqual(pet.fetchMp(),pet.fetchMaxMp()-cost,'exact pet MP expenditure');
        assert.strictEqual(session.actor.fetchMp(),ownerMp,'owner MP is untouched');
        assert.strictEqual(session.packets.some(packet=>packet[0]===0x2b),false,
            'finishing an out-of-combat heal must not leave a baby pet in attack stance');
        const packet=session.packets.findLast(p=>p[0]===0xb5);
        assert(packet,'pet window receives immediate status');
        assert.strictEqual(packet.readInt32LE(39),pet.fetchMaxMp()-cost,'wire MP agrees with server');
        session.actor.setHp(hp);
        assert.strictEqual(AI.tick(pet,()=>0),false,'same heal cannot bypass reuse');
    }
    const cougar=await spawn(6649,26);
    assert.strictEqual(cougar.fetchMaxMp(),115);
    await heal(cougar,1500,4717,8,16);
    cougar.automation.replenishVitalsTick(cougar);assert.strictEqual(cougar.fetchMp(),112,'first 3-second regen tick');
    cougar.automation.replenishVitalsTick(cougar);assert.strictEqual(cougar.fetchMp(),115,'weak heal refills within two regen ticks');
    await heal(cougar,500,4718,59,64);
    cougar.skillReuseUntil.clear();cougar.setMp(58);session.actor.setHp(500);
    assert.strictEqual(AI.tick(cougar,()=>0),false,'no emergency heal without its full MP cost');
    cougar.setMp(7);session.actor.setHp(1500);assert.strictEqual(AI.tick(cougar,()=>0),false,'no weak heal without MP');
    await dismiss();
    const wind=await spawn(3500,35);
    const stun=Skills.forNpc(wind).find(s=>s.fetchSelfId()===4710).fetchSemantic();
    assert.strictEqual(stun.baseLandRate,15);assert.strictEqual(stun.levelDepend,1);assert.strictEqual(stun.magicLevel,30);
    assert.strictEqual(stun.ssBoost,1);assert.strictEqual(stun.durationMs,9000);assert(stun.overHit);
    assert.strictEqual(stun.castRange,40);assert.strictEqual(stun.effectRange,200);
    const before=wind.fetchMp(),pdef=wind.fetchCollectivePDef();
    Control.useSkillAction(session,session.actor,wind,1004);
    await wait(1100*333/wind.fetchCollectiveAtkSpd()+150);
    wind.automation.stopReplenish();
    assert.strictEqual(wind.fetchMp(),before-104,'manual Wild Defense consumes sourced MP');
    assert.strictEqual(wind.fetchCollectivePDef(),pdef*5);
    assert.strictEqual(invoke('GameServer/Effects/EffectRestrictions').canMove(wind),false,'ImmobileBuff prevents movement');
    const effect=Effects.list(wind).find(e=>e.id===4711);assert(effect);
    assert(effect.expiresAt-Date.now()>29000 && effect.expiresAt-Date.now()<=30000);
    await dismiss();
    const star=await spawn(3501,35);star.setHp(1);
    const mp=star.fetchMp();
    Control.useSkillAction(session,session.actor,star,1006);
    await wait(3000*333/star.fetchCollectiveCastSpd()+150);star.automation.stopReplenish();
    assert.strictEqual(star.fetchMp(),mp-11);assert.strictEqual(star.fetchHp(),99,'Bright Heal restores only its caster');
    const burst=Skills.forNpc(star).find(s=>s.fetchSelfId()===4712);
    star.markSkillReuse(burst,100);assert.strictEqual(star.canUseSkill(burst,100),true,'Bright Burst has no artificial one-second cooldown');

    // Single-target friendly buffs/heals/recharges via SkillExec must dispatch
    // onto live friendly pets/summons (rejecting hostile/dead summons and mobs)
    // and refresh client PetInfo/PetStatusUpdate when effects apply.
    {
        const SkillExec = invoke('GameServer/Actor/Generics/SkillExec');
        const EffectRestrictions = invoke('GameServer/Effects/EffectRestrictions');
        const PartyBuffLoadout = invoke('GameServer/Bot/AI/PartyBuffLoadout');
        const Attack = invoke('GameServer/Actor/Attack');
        const Skill = invoke('GameServer/Model/Skill');

        const origFetchNpc = World.fetchNpc;
        const origFetchUser = World.fetchUser;
        const origActiveSummon = Control.activeSummon;
        const origCanCast = EffectRestrictions.canCast;
        const origCanTarget = PartyBuffLoadout.canTarget;
        const origWorldUser = World.user;

        try {
            EffectRestrictions.canCast = () => true;
            PartyBuffLoadout.canTarget = () => true;

            const friendlyBuff = {
                fetchSelfId: () => 1204,
                fetchTargetKind: () => 'friendly',
                fetchDistance: () => 400,
                fetchSemantic: () => ({ target: 'friendly', effect: 'wind_walk', effectType: 'buff' })
            };
            const petOnlyBuff = {
                fetchSelfId: () => 1140,
                fetchTargetKind: () => 'pet',
                fetchDistance: () => 400,
                fetchSemantic: () => ({ target: 'pet', effect: 'servitor_physical_shield', effectType: 'buff' })
            };
            const allyPlayer = {
                fetchId: () => 1002,
                fetchName: () => 'headless-char-2',
                fetchPvpFlag: () => 0,
                fetchKarma: () => 0,
                fetchClanId: () => 0,
                isDead: () => false,
                fetchLocX: () => 100, fetchLocY: () => 100, fetchLocZ: () => 0
            };
            const enemyPlayer = {
                fetchId: () => 1003,
                fetchName: () => 'headless-char-3',
                fetchPvpFlag: () => 1,
                fetchKarma: () => 0,
                fetchClanId: () => 0,
                isDead: () => false,
                fetchLocX: () => 100, fetchLocY: () => 100, fetchLocZ: () => 0
            };
            const playerSummon = {
                fetchId: () => 9001,
                fetchName: () => 'Shadow',
                isDead: () => false,
                fetchIsSummon: () => true,
                fetchIsPet: () => false,
                fetchOwnerId: () => 1001,
                fetchAttackable: () => false,
                fetchLocX: () => 100, fetchLocY: () => 100, fetchLocZ: () => 0,
                model: { isSummon: true, kind: 'Summon', ownerId: 1001 }
            };
            const allyPet = {
                fetchId: () => 9002,
                fetchName: () => 'Hatchling',
                isDead: () => false,
                fetchIsSummon: () => false,
                fetchIsPet: () => true,
                fetchOwnerId: () => 1002,
                fetchAttackable: () => false,
                fetchLocX: () => 100, fetchLocY: () => 100, fetchLocZ: () => 0,
                model: { isPet: true, kind: 'Pet', ownerId: 1002 }
            };
            const enemySummon = {
                fetchId: () => 9003,
                fetchName: () => 'EnemyShadow',
                isDead: () => false,
                fetchIsSummon: () => true,
                fetchIsPet: () => false,
                fetchOwnerId: () => 1003,
                fetchAttackable: () => false,
                fetchLocX: () => 100, fetchLocY: () => 100, fetchLocZ: () => 0,
                model: { isSummon: true, kind: 'Summon', ownerId: 1003 }
            };
            const deadSummon = {
                fetchId: () => 9004,
                fetchName: () => 'DeadShadow',
                isDead: () => true,
                state: { fetchDead: () => true },
                fetchIsSummon: () => true,
                fetchIsPet: () => false,
                fetchOwnerId: () => 1001,
                fetchAttackable: () => false,
                fetchLocX: () => 100, fetchLocY: () => 100, fetchLocZ: () => 0
            };
            const monster = {
                fetchId: () => 9005,
                fetchName: () => 'Gremlin',
                isDead: () => false,
                fetchIsSummon: () => false,
                fetchIsPet: () => false,
                fetchAttackable: () => true,
                fetchLocX: () => 100, fetchLocY: () => 100, fetchLocZ: () => 0
            };

            const remoteHitCalls = [];
            const caster = {
                fetchId: () => 1001,
                fetchName: () => 'headless-char-1',
                fetchClanId: () => 0,
                isDead: () => false,
                isBlocked: () => false,
                fetchLocX: () => 100, fetchLocY: () => 100, fetchLocZ: () => 0,
                skillset: {
                    fetchSkill: (id) => (id === 1204 ? friendlyBuff : id === 1140 ? petOnlyBuff : null)
                },
                automation: {
                    scheduleAction: (_session, _actor, _target, _range, cb) => cb()
                },
                attack: {
                    validateSkillTarget: () => true,
                    remoteHit: (_session, target, skill) => {
                        remoteHitCalls.push({ targetId: target.fetchId(), skillId: skill.fetchSelfId() });
                    }
                }
            };
            const casterSession = { actor: caster, dataSendToMe: () => {} };
            const allySession = { actor: allyPlayer, partyCompanion: true, followPlayerSession: casterSession, dataSendToMe: () => {} };
            const enemySession = { actor: enemyPlayer, dataSendToMe: () => {} };
            caster.session = casterSession;
            allyPlayer.session = allySession;
            enemyPlayer.session = enemySession;
            World.user = { sessions: [casterSession, allySession, enemySession] };

            const npcsById = new Map([
                [9001, playerSummon],
                [9002, allyPet],
                [9003, enemySummon],
                [9004, deadSummon],
                [9005, monster]
            ]);
            Control.activeSummon = (a) => (a === caster ? playerSummon : null);
            World.fetchNpc = async (id) => {
                const found = npcsById.get(Number(id));
                if (found) return found;
                throw new Error('npc_not_found');
            };
            World.fetchUser = async (id) => {
                if (Number(id) === allyPlayer.fetchId()) return allyPlayer;
                throw new Error('user_not_found');
            };

            // Positive control 1: friendly buff on another player executes remoteHit.
            SkillExec(casterSession, caster, { id: allyPlayer.fetchId(), selfId: 1204, ctrl: false });
            await new Promise((r) => setImmediate(r));
            assert.deepStrictEqual(remoteHitCalls, [{ targetId: allyPlayer.fetchId(), skillId: 1204 }],
                'friendly single-target buff on player must invoke remoteHit');

            // Positive control 2: pet-only buff (targetKind=pet) on own summon executes remoteHit.
            remoteHitCalls.length = 0;
            SkillExec(casterSession, caster, { id: playerSummon.fetchId(), selfId: 1140, ctrl: false });
            await new Promise((r) => setImmediate(r));
            assert.deepStrictEqual(remoteHitCalls, [{ targetId: playerSummon.fetchId(), skillId: 1140 }],
                'targetKind=pet buff on own summon must invoke remoteHit');

            // Single-target friendly buff on own summon executes remoteHit.
            remoteHitCalls.length = 0;
            SkillExec(casterSession, caster, { id: playerSummon.fetchId(), selfId: 1204, ctrl: false });
            await new Promise((r) => setImmediate(r));
            assert.deepStrictEqual(remoteHitCalls, [{ targetId: playerSummon.fetchId(), skillId: 1204 }],
                'single-target friendly buff (Wind Walk 1204) on own summon must execute remoteHit');

            // Single-target friendly buff on a party ally's pet executes remoteHit.
            remoteHitCalls.length = 0;
            SkillExec(casterSession, caster, { id: allyPet.fetchId(), selfId: 1204, ctrl: false });
            await new Promise((r) => setImmediate(r));
            assert.deepStrictEqual(remoteHitCalls, [{ targetId: allyPet.fetchId(), skillId: 1204 }],
                'single-target friendly buff on a friendly party pet must execute remoteHit');

            // Hostile enemy summon, dead summon, and ordinary monster must NOT accept friendly single-target buffs.
            for (const [label, targetId] of [['hostile enemy summon', 9003], ['dead summon', 9004], ['monster', 9005]]) {
                remoteHitCalls.length = 0;
                SkillExec(casterSession, caster, { id: targetId, selfId: 1204, ctrl: false });
                await new Promise((r) => setImmediate(r));
                assert.deepStrictEqual(remoteHitCalls, [],
                    `single-target friendly buff must not execute on ${label}`);
            }

            // Real buff execution onto a live pet refreshes client PetInfo (0xb1) and PetStatusUpdate (0xb5).
            const windWalkData = DataCache.skills.find((entry) => entry.selfId === 1204);
            const windWalk = new Skill({ ...utils.crushOb(windWalkData), ...windWalkData.levels[1] });
            const baseRunSpd = star.fetchCollectiveRunSpd();
            World.user = origWorldUser;
            World.fetchNpc = async (id) => {
                if (Number(id) === star.fetchId()) return star;
                throw new Error('npc_not_found');
            };
            session.actor.skillset = { fetchSkill: (id) => (Number(id) === 1204 ? windWalk : null) };
            session.actor.attack = new Attack();
            session.actor.automation.scheduleAction = (_s, _a, _t, _r, cb) => cb();
            session.actor.setMp(100);
            session.packets.length = 0;

            const realSetTimeout = global.setTimeout;
            global.setTimeout = (fn, delay) => realSetTimeout(fn, delay > 5000 ? delay : 0);
            try {
                SkillExec(session, session.actor, { id: star.fetchId(), selfId: 1204, ctrl: false });
                await new Promise((r) => setImmediate(r));
                await new Promise((r) => realSetTimeout(r, 40));
            } finally {
                global.setTimeout = realSetTimeout;
            }
            assert(Effects.list(star).some((e) => e.id === 1204), 'Wind Walk must apply to the targeted pet');
            assert(star.fetchCollectiveRunSpd() > baseRunSpd, 'Wind Walk must raise pet run speed');
            assert(session.packets.some((p) => p[0] === 0xb1), 'buffing a pet must send PetInfo (0xb1) to owner');
            assert(session.packets.some((p) => p[0] === 0xb5), 'buffing a pet must send PetStatusUpdate (0xb5) to owner');

            // Refresh guards: destroyed/leaving owner sockets, BotSessions, and lightweight mock summons must not throw or build wasted packets.
            const BroadcastVitals = invoke('GameServer/Npc/Generics/BroadcastVitals');
            const Response = invoke('GameServer/Network/Response');
            const origPetInfo = Response.petInfo;
            const origPetStatusUpdate = Response.petStatusUpdate;
            let builtPetPackets = 0;
            try {
                Response.petInfo = (...args) => { builtPetPackets += 1; return origPetInfo(...args); };
                Response.petStatusUpdate = (...args) => { builtPetPackets += 1; return origPetStatusUpdate(...args); };
                const guardAttack = new Attack();
                const origVisibleReal = World.fetchVisibleRealPlayers;
                World.fetchVisibleRealPlayers = () => [];
                try {
                    const guardedSessions = [
                        { label: 'destroyed socket', sess: { actor: session.actor, socket: { destroyed: true }, packets: [], dataSendToMe(p) { this.packets.push(p); } } },
                        { label: 'leaving session', sess: { actor: session.actor, characterLeaving: true, packets: [], dataSendToMe(p) { this.packets.push(p); } } },
                        { label: 'bot session', sess: { actor: session.actor, botSession: true, accountId: 'bot_guard_test', packets: [], dataSendToMe(p) { this.packets.push(p); } } }
                    ];
                    const savedOwnerSession = star.ownerSession;
                    try {
                        for (const { label, sess } of guardedSessions) {
                            builtPetPackets = 0;
                            star.ownerSession = sess;
                            guardAttack.refreshSummonClientStatus(sess, star);
                            BroadcastVitals(star);
                            assert.strictEqual(builtPetPackets, 0, `${label} must skip building PetInfo/PetStatusUpdate packets`);
                            assert.strictEqual(sess.packets.length, 0, `${label} must receive zero pet status packets`);
                        }
                    } finally {
                        star.ownerSession = savedOwnerSession;
                    }

                    // Lightweight mock summon omitting optional PetInfo/PetStatusUpdate getters must not throw.
                    const partialSummon = {
                        ownerSession: session,
                        fetchId: () => 990099,
                        fetchOwnerId: () => session.actor.fetchId(),
                        fetchIsSummon: () => true,
                        fetchIsPet: () => false,
                        fetchLocX: () => 100,
                        fetchLocY: () => 100,
                        fetchHp: () => 50,
                        fetchName: () => 'PartialSummon',
                        fetchCollectivePAtk: () => 10
                    };
                    session.packets.length = 0;
                    assert.doesNotThrow(() => guardAttack.refreshSummonClientStatus(session, partialSummon),
                        'refreshSummonClientStatus must not throw on partial mock summon');
                    assert.doesNotThrow(() => BroadcastVitals(partialSummon),
                        'BroadcastVitals must not throw on partial mock summon');
                    assert.strictEqual(session.packets.length, 0,
                        'partial mock summon missing required wire fields must not emit broken packets');
                } finally {
                    World.fetchVisibleRealPlayers = origVisibleReal;
                }
            } finally {
                Response.petInfo = origPetInfo;
                Response.petStatusUpdate = origPetStatusUpdate;
            }
        } finally {
            World.fetchNpc = origFetchNpc;
            World.fetchUser = origFetchUser;
            Control.activeSummon = origActiveSummon;
            EffectRestrictions.canCast = origCanCast;
            PartyBuffLoadout.canTarget = origCanTarget;
            World.user = origWorldUser;
            invoke('GameServer/Effects/EffectTicker').clearAll(star);
        }
    }

    await dismiss();
    console.log('C4 pet skills: species, MP tables/packets, exact cougar heals/regen, gates, manual casts, Wild Stun and ImmobileBuff passed');
}
main().catch(error=>{console.error(error);process.exitCode=1;}).finally(()=>{
    session?.actor?.pet?.destructor(session);
});
