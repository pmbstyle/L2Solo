'use strict';
const assert = require('node:assert/strict'), fs = require('node:fs');
require('./helpers/databaseIsolation');
const isolated = require('./helpers/isolatedSocialDatabase')('clan-raid-assessment');
require('../src/Global'); isolated.assertConfigured(options.default);
const Data = invoke('GameServer/DataCache'); Data.init({ validate: false });
const Combat = invoke('GameServer/Bot/Population/ColdCombatProfile');
const Life = invoke('GameServer/Bot/Population/BotLifeState');
const Supply = require('../src/GameServer/Bot/Population/RaidSupplyPolicy');
const Forecast = require('../src/GameServer/Bot/Population/RaidCombatAssessment');
const Estimate = require('../src/GameServer/Clan/ClanRaidEstimate');
const Raid = require('../src/GameServer/Clan/ClanRaidPolicy');
const Random = require('../src/GameServer/Bot/Population/OpportunisticRaidPolicy');
const ClanSupply = require('../src/GameServer/Clan/ClanRaidSupply');
const Market = require('../src/GameServer/Bot/Economy/ColdMarketService');
const Afk = invoke('GameServer/AfkTrade/AfkTradeService');
const book = Afk.boardIndex();
const Npc = invoke('GameServer/Bot/Economy/MarketOpportunity');
const CrafterStock = require('../src/GameServer/Bot/Economy/CrafterStock');
// Graded shots sell to bots only from crafters' lines, most of them conditional ads.
const crafterAds = require('./helpers/crafterShotBoard').crafterShotRecords();
for (const record of crafterAds) book.put(record);
Supply.useMarket(() => ({ board: book, npcOffersFor: id => Npc.npcOffersAll(id), tripFrom: () => () => 0 }));
const frozen = require('./fixtures/raid_priority_world.json'), timestamp = Date.now();
const members = frozen.expected.map(id => {
    const row = frozen.members.find(s => s.characterId === id);
    return { ...row, level:id===2006587?50:row.level, characterId: id, classId: row.stats.classId, clanId: 77, partyId: null, party: {},
        phase: 'cold', activity: 'shopping', currentRegion: 'Giran', adena: 100000000,
        loc: { locX:83396,locY:147904,locZ:-3404 },
        stats: { ...row.stats, clanId:77, money:[100000000,0,0,0], coldCombat: { ...row.captured,
            skills: Combat.skillSnapshotsFromRecords(row.skills.map(([selfId,level])=>({selfId,level}))) } },
        inventory: Life.inventorySummaryFromItems(row.items) };
});
const spot = invoke('GameServer/RaidBoss/RaidBossSourceCatalog').findById(`raid:${frozen.bossId}`);

async function main() {
    const before = JSON.stringify(members);
    const random = Random.assessment(members,spot,{timestamp,fundSupplies:true});
    const native = Estimate.estimate(members,spot,new Map(),{timestamp});
    assert(random.ready, JSON.stringify(random.reasons));
    assert(native.assessment.ready, JSON.stringify(native.assessment.reasons));
    for (const key of ['seconds','grossDps','regen','healing','healingRequired'])
        assert.equal(native.assessment[key],random[key],`the same native ${key} serves both raid owners`);
    assert.deepEqual(native.assessment.shotPlans,random.shotPlans);
    assert.equal(JSON.stringify(members),before,'forecast never buffs/refills the actual roster');
    const fit = Raid.assessment({members},spot,null,{timestamp,desiredMembers:9});
    assert(fit.ready,JSON.stringify(fit.raidAssessment || fit));
    assert.equal(fit.damageRoles,6,'equipped dwarves are real DDs in both selection paths');
    const dd=members.find(s=>Raid.raidRole(s)==='damage');
    const weak=structuredClone(dd);
    for(const [id,item] of Object.entries(weak.inventory)) if(item.equipped && [7,14].includes(item.slot)) delete weak.inventory[id];
    const Gear=invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
    const cheapWeapon=Data.items.find(item=>item.etc?.rank==='none' && String(item.template?.kind).startsWith('Weapon.')
        && Gear.suitable(item,weak,Gear.roleFor(weak),'none'));
    assert(cheapWeapon);
    weak.inventory[cheapWeapon.selfId]={selfId:cheapWeapon.selfId,amount:1,equipped:true,slot:cheapWeapon.etc.slot};
    assert(Raid.combatCapable(weak,spot),'low weapon grade is assessed through damage, not rejected by grade');
    const slow=Raid.assessment({members},spot,null,{timestamp,desiredMembers:9,maxFightSeconds:1});
    assert.equal(slow.reason,'raid_fight_too_long');
    const npc=Data.npcs.find(row=>row.selfId===spot.raidBossTemplateId);
    Data.npcs.push({...npc,selfId:9900138,vitals:{...npc.vitals,revHp:1e9}});
    {
        const noDamage=Raid.assessment({members},{...spot,id:'raid:9900138',raidBossTemplateId:9900138},null,{timestamp,desiredMembers:9});
        assert.equal(noDamage.reason,'raid_damage_below_regeneration');
        assert(!noDamage.raidEstimate,'an unwinnable fight never becomes an economic source');
    }
    const prepare=Forecast.prepared;let preparations=0;
    Forecast.prepared=(...args)=>{preparations++;return prepare(...args);};
    try {
        const cache=new Map();
        Estimate.estimate(members,spot,cache,{timestamp});
        Estimate.estimate(members,{...spot,id:'same-native-boss'},cache,{timestamp});
        assert.equal(preparations,1,'a planning job prepares its roster once across targets');
    } finally {Forecast.prepared=prepare;}
    const empty=structuredClone(members);
    for(const s of empty) for(const id of invoke('GameServer/Inventory/ShotStock').SHOT_IDS) delete s.inventory[id];
    const shotId=invoke('GameServer/Inventory/ShotStock').planForState(dd).selfId;
    const funded=Raid.assessment({members:empty},spot,null,{timestamp,desiredMembers:9});
    assert(funded.ready,JSON.stringify(funded.raidAssessment || funded));
    assert(funded.raidAssessment.supplies.some(s=>s.selfId===shotId && s.missing>0)
        && funded.raidAssessment.supplies.filter(s=>s.missing>0).every(s=>s.available===s.missing
            && s.price===CrafterStock.shotCeiling(s.selfId)),'missing graded shots are bought from the crafters\' ads');
    const unfunded=structuredClone(empty);
    for(const s of unfunded){s.adena=1;s.stats.money=[1,0,0,0];}
    assert.equal(Raid.assessment({members:unfunded},spot,null,{timestamp,desiredMembers:9}).reason,'raid_consumables_funds');
    assert.equal(Raid.assessment({members:empty},spot,null,{timestamp,desiredMembers:9,fundSupplies:false}).reason,'raid_shot_reserve',
        'physical admission cannot replace inventory with purchasing ability');
    const { ClanPlanningCoordinator }=require('../src/GameServer/Clan/ClanPlanningCoordinator');
    const worker=new ClanPlanningCoordinator();
    try {
        await worker.withJob(Date.now()+30000,Data,async jobKey=>{
            // The worker reads the board as its 'board' table: the same crafters' ads.
            const Channel=require('../src/GameServer/Bot/Population/ColdTableChannel').shared;
            const { rowOf }=require('../src/GameServer/AfkTrade/BoardIndex');
            for (const record of crafterAds) Channel.changed('board',rowOf(record));
            await new Promise(resolve=>setImmediate(resolve));
            const input={jobKey,deadlineAt:Date.now()+30000,
                clan:{id:77,level:3,physicalMemberCount:40,state:{mode:'autonomous'},members:empty},
                spots:[spot],prospects:[],previousGoal:null};
            const result=await worker.prepareRaids(input,Data,[spot]);
            assert(result.teams[spot.id]?.actualReady,'real clan worker reads the crafters\' shot ads');
            assert(result.teams[spot.id].supplies.some(s=>s.missing>0 && s.reserveCost>0));
            const physical=await worker.prepareRaids({...input,fundRaidSupplies:false},Data,[spot]);
            assert(!physical.teams[spot.id],'opening rechecks stock rather than reusing a fundable planning verdict');
        });
    } finally {await worker.shutdown();}
    await physicalSupply();
    critDamageAndTimestampChecks();
    grandBossWaveMathChecks();
    cGradeHelmetTankReadinessChecks();
    console.log('PASS shared raid math, DD grade, duration/regen, native funding, cached preparation, crit multipliers, grand boss waves, C-grade helmet tank readiness and physical clan supply');
}

function critDamageAndTimestampChecks() {
    const Offense = require('../src/GameServer/Clan/ClanRaidOffense');
    const Selection = require('../src/GameServer/Bot/Population/RaidTargetSelection');
    const Rules = invoke('GameServer/Skills/C4SkillRules');
    const pastAt = new Date(2025, 0, 15, 2, 0, 0, 0).getTime();
    const futureAt = new Date(2030, 0, 15, 2, 0, 0, 0).getTime();
    const dd = members.find(s => Raid.raidRole(s) === 'damage');
    const bossNpc = Data.npcs.find(row => row.selfId === spot.raidBossTemplateId);
    const bossStats = Combat.npcCombatStats(bossNpc);
    const baseProfile = Combat.fightProfile(dd, pastAt);
    assert(baseProfile.critical > 0, 'test DD has positive critical rate');
    const critRate = Math.min(1, Math.max(0, Number(baseProfile.critical) || 0) / 1000);

    const dwSemantic = Rules.resolveCached({ selfId: 1242, level: 3 });
    const dofSemantic = Rules.resolveCached({ selfId: 274, level: 1 });
    assert.equal(dwSemantic.stats.pCritDamageMul, 1.35);
    assert.equal(dofSemantic.stats.pCritDamageMul, 1.5);
    const dwEffect = { id: 1242, key: 'death_whisper', type: 'buff', expiresAt: pastAt + 1200000, stats: { ...dwSemantic.stats } };
    const dofEffect = { id: 274, key: 'dance_of_fire', type: 'buff', expiresAt: pastAt + 120000, stats: { ...dofSemantic.stats } };
    const flatCritEffect = { id: 9991242, key: 'crit_add_test', type: 'buff', expiresAt: pastAt + 1200000, stats: { pCritDamageAdd: 200 } };

    const baseHit = Forecast.attack(baseProfile, bossStats, true, pastAt);
    const withDw = Forecast.attack({ ...baseProfile, effects: [...baseProfile.effects, dwEffect] }, bossStats, true, pastAt);
    const withDof = Forecast.attack({ ...baseProfile, effects: [...baseProfile.effects, dofEffect] }, bossStats, true, pastAt);
    const withBoth = Forecast.attack({ ...baseProfile, effects: [...baseProfile.effects, dwEffect, dofEffect] }, bossStats, true, pastAt);
    const withFlat = Forecast.attack({ ...baseProfile, effects: [...baseProfile.effects, flatCritEffect] }, bossStats, true, pastAt);

    const expectedRatio = mul => ((1 - critRate) + critRate * 2 * mul) / ((1 - critRate) + critRate * 2);
    assert(Math.abs(withDw.dps / baseHit.dps - expectedRatio(1.35)) < 1e-9,
        'Death Whisper Lv 3 scales critical hit portion by 1.35x');
    assert(Math.abs(withDof.dps / baseHit.dps - expectedRatio(1.5)) < 1e-9,
        'Dance of Fire scales critical hit portion by 1.5x');
    assert(Math.abs(withBoth.dps / baseHit.dps - expectedRatio(1.35 * 1.5)) < 1e-9,
        'Death Whisper and Dance of Fire stack multiplicatively');
    assert(withFlat.dps > baseHit.dps, 'pCritDamageAdd increases physical raid attack DPS');

    // Negative control: at zero crit rate, crit damage buffs must not alter hit DPS.
    const zeroCritBase = Forecast.attack({ ...baseProfile, critical: 0 }, bossStats, true, pastAt);
    const zeroCritBuffed = Forecast.attack({ ...baseProfile, critical: 0,
        effects: [...baseProfile.effects, dwEffect, dofEffect, flatCritEffect] }, bossStats, true, pastAt);
    assert.equal(zeroCritBuffed.dps, zeroCritBase.dps, 'crit damage modifiers affect critical hits only');

    // Shifted timestamp: timed buffs active at preparation.at (in the past relative to Date.now())
    // must apply in attack(), damageEstimate(), assessment(), target selection, and clan offense.
    const timedProfile = { ...baseProfile, effects: [...baseProfile.effects, dwEffect] };
    const expiredHit = Forecast.attack({ ...timedProfile }, bossStats, true, pastAt + 2000000);
    assert.equal(expiredHit.dps, baseHit.dps, 'timed crit buff expires after its expiresAt');
    const activeEstimate = Forecast.damageEstimate([{ state: dd, profile: timedProfile }], bossNpc, { at: pastAt });
    const expiredEstimate = Forecast.damageEstimate([{ state: dd, profile: { ...timedProfile } }], bossNpc, { at: pastAt + 2000000 });
    assert(activeEstimate.grossDps > expiredEstimate.grossDps,
        'damageEstimate() evaluates timed buffs at options.at rather than Date.now()');

    // Bow attack reuse buff active at pastAt (expired at Date.now()) uses at in normalAttackMs.
    const bowProfile = { ...baseProfile, equipment: { ...baseProfile.equipment, weaponKind: 'Weapon.Bow', attackReuseDelay: 1500 },
        effects: [...baseProfile.effects, { id: 9991243, key: 'bow_reuse_test', type: 'buff', expiresAt: pastAt + 1200000, stats: { atkReuseMul: 0.5 } }] };
    const fastBow = Forecast.attack({ ...bowProfile }, bossStats, true, pastAt);
    const slowBow = Forecast.attack({ ...bowProfile }, bossStats, true, pastAt + 2000000);
    assert(fastBow.rate > slowBow.rate && fastBow.dps > slowBow.dps,
        'attack() passes at into Combat.normalAttackMs for timed bow reuse buffs');

    // ClanRaidOffense.forRaid threads timestamp into physicalAttack for non-mage party members.
    const fakeMage = { state: { ...dd, characterId: 9991244, classId: 12, stats: { ...dd.stats, classId: 12 } }, profile: baseProfile, role: 'damage' };
    const physFighter = { state: dd, profile: { ...timedProfile }, role: 'damage' };
    const expiredPhysFighter = { state: dd, profile: { ...timedProfile }, role: 'damage' };
    const raidOffensePast = Offense.forRaid([fakeMage, physFighter], pastAt, Forecast.attack, { coldReuse: true });
    const raidOffenseExpired = Offense.forRaid([fakeMage, expiredPhysFighter], pastAt + 2000000, Forecast.attack, { coldReuse: true });
    assert.equal(raidOffensePast(physFighter, bossStats, 60).dps, withDw.dps,
        'ClanRaidOffense.forRaid threads timestamp to physicalAttack');
    assert.equal(raidOffenseExpired(expiredPhysFighter, bossStats, 60).dps, baseHit.dps);

    // Full assessment, RaidTargetSelection, and ClanRaidEstimate at historical timestamp match future timestamp,
    // and strictly beat a roster without Death Whisper (1242).
    const pastRandom = Random.assessment(members, spot, { timestamp: pastAt, fundSupplies: true });
    const futureRandom = Random.assessment(members, spot, { timestamp: futureAt, fundSupplies: true });
    const pastClan = Estimate.estimate(members, spot, new Map(), { timestamp: pastAt });
    const pastSelection = Selection.assess(members, [spot], { timestamp: pastAt, fundSupplies: true });
    assert(pastRandom.ready && futureRandom.ready && pastClan.assessment.ready && pastSelection.ready);
    assert.equal(pastRandom.grossDps, futureRandom.grossDps, 'assessment() evaluates timed buffs at preparation.at, not Date.now()');
    assert.equal(pastRandom.seconds, futureRandom.seconds);
    assert.equal(pastClan.assessment.seconds, pastRandom.seconds, 'ClanRaidEstimate matches assessment at shifted timestamp');
    assert.equal(pastSelection.targetSelection.seconds, pastRandom.seconds, 'RaidTargetSelection matches assessment at shifted timestamp');

    const withoutDw = structuredClone(members);
    for (const s of withoutDw) s.stats.coldCombat.skills = s.stats.coldCombat.skills.filter(skill => Number(skill.selfId) !== 1242);
    const unbuffedRandom = Random.assessment(withoutDw, spot, { timestamp: pastAt, fundSupplies: true });
    assert(unbuffedRandom.ready && pastRandom.grossDps > unbuffedRandom.grossDps && pastRandom.seconds < unbuffedRandom.seconds,
        'positive control: Prophet Death Whisper (1242) measurably increases raid DPS and shortens fight duration');
}

function grandBossWaveMathChecks() {
    const prep = Forecast.prepared(members, timestamp);
    const baseFighters = Forecast.fightersFor(prep, Raid.raidRole).filter(f => f.role !== 'healer');
    const scaleRoster = (mult, copies = 1) => Array.from({ length: copies }, () =>
        baseFighters.map(f => ({ ...f, profile: { ...f.profile, pAtk: f.profile.pAtk * mult } }))).flat();

    // Queen Ant (12001), Core (12052), and Orfen (12169):
    // capable clan rosters produce finite bounded duration <= 720s strictly decreasing
    // as roster DPS rises (even when guard clear duration > guard respawnSeconds),
    // while underpowered rosters are cleanly rejected (seconds > 720 or grossDps <= regen).
    const capableMult = { 12001: 1.5, 12052: 2.5, 12169: 2.5 };
    for (const bossId of [12001, 12052, 12169]) {
        const bossNpc = Data.npcs.find(row => row.selfId === bossId);
        assert(bossNpc, `Grand Boss ${bossId} exists in DataCache`);
        const underRegen = Forecast.damageEstimate(scaleRoster(0.5, 1), bossNpc, { at: prep.at });
        assert(underRegen.grossDps <= underRegen.regen && underRegen.seconds === Infinity,
            `Grand Boss ${bossId}: under-regen roster cleanly rejected with Infinity`);

        const slowRoster = Forecast.damageEstimate(scaleRoster(1.2, 2), bossNpc, { at: prep.at });
        assert(slowRoster.grossDps > slowRoster.regen && Number.isFinite(slowRoster.seconds) && slowRoster.seconds > 720,
            `Grand Boss ${bossId}: finite underpowered roster cleanly exceeds 720s cap`);

        const capableRoster = scaleRoster(capableMult[bossId], 3);
        const strongerRoster = scaleRoster(capableMult[bossId] + 1, 3);
        const strongestRoster = scaleRoster(capableMult[bossId] + 2, 3);
        const capEst = Forecast.damageEstimate(capableRoster, bossNpc, { at: prep.at });
        const strongerEst = Forecast.damageEstimate(strongerRoster, bossNpc, { at: prep.at });
        const strongestEst = Forecast.damageEstimate(strongestRoster, bossNpc, { at: prep.at });

        assert(Number.isFinite(capEst.seconds) && capEst.seconds > 0 && capEst.seconds <= 720,
            `Grand Boss ${bossId}: capable roster gives bounded duration <= 720s (got ${capEst.seconds})`);
        assert(strongerEst.grossDps > capEst.grossDps && strongestEst.grossDps > strongerEst.grossDps);
        assert(strongestEst.seconds < strongerEst.seconds && strongerEst.seconds < capEst.seconds,
            `Grand Boss ${bossId}: fight duration strictly decreases as roster DPS rises`);

        // Verify exact closed-form wave equation (value * (1 + bossSeconds / (value + respawnSeconds))).
        const bossStats = Combat.npcCombatStats(bossNpc);
        const bossSeconds = bossStats.maxHp / (capEst.grossDps - capEst.regen);
        const expectedSeconds = bossSeconds + capEst.adds.reduce((sum, guard) => {
            if (!guard.profile) return sum;
            const guardDps = capableRoster.reduce((acc, f) =>
                acc + Forecast.attack(f.profile, guard.profile, f.charged !== false, prep.at).dps * (f.contribution ?? 1), 0) * .65;
            const value = guard.profile.maxHp * guard.count / Math.max(1, guardDps);
            return sum + (value > 0 ? value * (1 + bossSeconds / (value + guard.respawnSeconds)) : 0);
        }, 0);
        assert(Math.abs(capEst.seconds - expectedSeconds) < 1e-9,
            `Grand Boss ${bossId}: matches closed-form guard-respawn duration`);
    }

    // Positive control: ordinary guarded raid boss retains the unchanged 300s 4-pass wave formula.
    const ordinaryNpc = Data.npcs.find(row => row.selfId === 10431);
    assert(ordinaryNpc && Forecast.guardProfiles(ordinaryNpc).length > 0, 'ordinary raid boss 10431 has guards');
    const ordinaryEst = Forecast.damageEstimate(baseFighters, ordinaryNpc, { at: prep.at });
    const ordinaryBoss = Combat.npcCombatStats(ordinaryNpc);
    const ordinaryBossSeconds = ordinaryBoss.maxHp / (ordinaryEst.grossDps - ordinaryEst.regen);
    let expectedOrdinary = ordinaryBossSeconds + ordinaryEst.addSeconds;
    for (let i = 0; i < 4; i++) {
        expectedOrdinary = ordinaryBossSeconds + ordinaryEst.addSeconds * Math.max(1, Math.ceil(expectedOrdinary / 300));
    }
    assert(Math.abs(ordinaryEst.seconds - expectedOrdinary) < 1e-9,
        'positive control: ordinary guarded raid boss preserves unchanged 300s wave math');
}

function cGradeHelmetTankReadinessChecks() {
    const Gear = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
    const equip = ids => Object.fromEntries(ids.map(selfId => {
        const item = Data.items.find(row => row.selfId === selfId);
        assert(item, `catalog item ${selfId} exists`);
        return [selfId, { selfId, amount: 1, equipped: true, slot: item.etc.slot }];
    }));
    const bGradeBoss = { id: 'raid:b-grade-helmet', avgLevel: 55 };
    const makeTank = (characterId, itemIds, level = 55) => ({
        characterId,
        classId: 5,
        level,
        phase: 'cold',
        stats: { classId: 5 },
        inventory: equip(itemIds)
    });

    // Real Gear.combatReadiness averages slot 6 equally (1.80 / 1.75 / 1.60 / 1.50 < 2.0),
    // yet PersonalGearProgression.isCGradeHelmet forbids acquiring C-grade helmets.
    const twoPieceDHelm = makeTank(910001, [135, 354, 381, 2462, 2438, 45]);
    const twoPieceNgHelm = makeTank(910002, [135, 354, 381, 2462, 2438, 42]);
    const fullBodyDHelm = makeTank(910003, [135, 356, 2462, 2438, 45]);
    const fullBodyNgHelm = makeTank(910004, [135, 356, 2462, 2438, 42]);
    const fullBodyNoHelm = makeTank(910005, [135, 356, 2462, 2438]);
    const mixedBChestNgHelm = makeTank(910006, [135, 2376, 381, 2462, 2438, 42]);

    assert.equal(Gear.combatReadiness(twoPieceDHelm).armorRank, 1.8);
    assert.equal(Gear.combatReadiness(fullBodyDHelm).armorRank, 1.75);
    assert.equal(Gear.combatReadiness(twoPieceNgHelm).armorRank, 1.6);
    assert.equal(Gear.combatReadiness(fullBodyNgHelm).armorRank, 1.5);

    const cache = new Map();
    assert.equal(Raid.combatCapable(twoPieceDHelm, bGradeBoss, cache), true,
        'complete 2-piece C-grade tank with D helmet qualifies for a B-grade raid');
    assert.equal(Raid.combatCapable(twoPieceNgHelm, bGradeBoss, cache), true,
        'complete 2-piece C-grade tank with NG helmet qualifies for a B-grade raid');
    assert.equal(Raid.combatCapable(fullBodyDHelm, bGradeBoss, cache), true,
        'complete full-body C-grade tank with D helmet qualifies for a B-grade raid');
    assert.equal(Raid.combatCapable(fullBodyNgHelm, bGradeBoss, cache), true,
        'complete full-body C-grade tank with NG helmet qualifies for a B-grade raid');
    assert.equal(Raid.combatCapable(fullBodyNoHelm, bGradeBoss, cache), true,
        'positive control: complete full-body C-grade tank without helmet qualifies');
    assert.equal(Raid.combatCapable(mixedBChestNgHelm, bGradeBoss, cache), true,
        'mixed B-chest + C-rest tank with NG helmet qualifies for a B-grade raid');

    // Negative controls on the exact same tank/boss fixture.
    const plainD = makeTank(910007, [135, 58, 59, 61, 553, 45], 60);
    const incompleteTwoPiece = makeTank(910008, [135, 354, 381, 45]);
    const cRobeChest = Data.items.find(item => item.etc?.rank === 'c' && item.etc?.slot === 10 && item.template?.kind === 'Armor.Fabric');
    const cRobeLegs = Data.items.find(item => item.etc?.rank === 'c' && item.etc?.slot === 11 && item.template?.kind === 'Armor.Fabric');
    assert(cRobeChest && cRobeLegs, 'catalog has C-grade robe pieces');
    const unsuitableRobeTank = makeTank(910009, [135, cRobeChest.selfId, cRobeLegs.selfId, 2462, 2438, 45]);

    assert.equal(Raid.combatCapable(plainD, bGradeBoss, cache), false,
        'negative control: plain D-grade tank armor still fails B-grade raid requirement');
    assert.equal(Raid.combatCapable(incompleteTwoPiece, bGradeBoss, cache), false,
        'negative control: chest + legs + D helmet without gloves/boots cannot bypass tank armor gate');
    assert.equal(Raid.combatCapable(unsuitableRobeTank, bGradeBoss, cache), false,
        'negative control: unsuitable C-grade robe armor cannot qualify a heavy tank');

    // Same parity at A-grade boss (Lv 65, required tank armor rank 3.0): B-grade body + NG helmet qualifies, C-grade body does not.
    const aGradeBoss = { id: 'raid:a-grade-helmet', avgLevel: 65 };
    const bTankNgHelm = makeTank(910010, [79, 2376, 2379, 5714, 5730, 42], 65);
    const cTankDHelmLv65 = makeTank(910011, [135, 354, 381, 2462, 2438, 45], 65);
    assert.equal(Gear.combatReadiness(bTankNgHelm).armorRank, 2.4);
    assert.equal(Raid.combatCapable(bTankNgHelm, aGradeBoss, cache), true,
        'complete B-grade tank with NG helmet qualifies for an A-grade raid');
    assert.equal(Raid.combatCapable(cTankDHelmLv65, aGradeBoss, cache), false,
        'negative control: C-grade tank at boss level still fails A-grade raid armor requirement');

    // Healer coreArmorSummary (weight >= 2) positive and negative controls with veteranCompensation inactive.
    const makeHealer = (characterId, itemIds, level = 55) => ({
        characterId,
        classId: 16,
        level,
        phase: 'cold',
        stats: { classId: 16 },
        inventory: equip(itemIds)
    });
    const cMagicWeapon = Data.items.find(item => item.etc?.rank === 'c' && [7, 14].includes(Number(item.etc?.slot))
        && Gear.suitable(item, { classId: 16, level: 55, stats: { classId: 16 } }, 'healer', 'c'));
    assert(cMagicWeapon, 'catalog has suitable C-grade healer weapon');
    const healerMixedNgHelm = makeHealer(910012, [cMagicWeapon.selfId, 443, 471, 5714, 2438, 42]);
    const healerFullBodyB = makeHealer(910013, [cMagicWeapon.selfId, 444, 42]);
    const healerSingleChestB = makeHealer(910014, [cMagicWeapon.selfId, 443, 42]);
    const healerPlainCNgHelm = makeHealer(910015, [cMagicWeapon.selfId, 439, 471, 2462, 2438, 42]);
    assert(Gear.combatReadiness(healerMixedNgHelm).armorRank === 2
        && Gear.combatReadiness(healerMixedNgHelm).effectiveLevel < bGradeBoss.avgLevel + Raid.EFFECTIVE_LEVEL_GEAR_COMPENSATION);
    assert(Gear.combatReadiness(healerFullBodyB).armorRank === 1.5
        && Gear.combatReadiness(healerFullBodyB).effectiveLevel < bGradeBoss.avgLevel + Raid.EFFECTIVE_LEVEL_GEAR_COMPENSATION);
    assert.equal(Raid.combatCapable(healerMixedNgHelm, bGradeBoss, cache), true,
        'healer with mixed B/C robe armor and NG helmet qualifies via core armor rank');
    assert.equal(Raid.combatCapable(healerFullBodyB, bGradeBoss, cache), true,
        'healer with B full-body robe (weight 2) and NG helmet qualifies via core armor rank');
    assert.equal(Raid.combatCapable(healerSingleChestB, bGradeBoss, cache), false,
        'negative control: healer with only 1-slot B chest + NG helmet (weight 1 < 2) cannot bypass armor gate');
    assert.equal(Raid.combatCapable(healerPlainCNgHelm, bGradeBoss, cache), false,
        'negative control: plain C-grade healer without veteran compensation still fails B-grade armor requirement');
}

async function physicalSupply() {
    const DB=invoke('Database'),Native=require('./helpers/nativeMarketFixture');
    await DB.init();
    await Native.character(DB,97901,'ClanRaidSupply','bot_clan_supply');
    await DB.execute(['INSERT INTO clans(id,name,leaderId) VALUES(77,\'SupplyClan\',97901)',[]]);
    await DB.updateCharacterClan(97901,77,0,0,0);
    await DB.setItem(97901,{selfId:57,name:'Adena',amount:1000000});
    const objective={clanId:77,clanGoalKey:'clan-supply',sourceKind:'raid',spotId:spot.id,status:'open',priority:'required',
        fullRoster:{generation:'clan-supply-one',memberIds:[97901]}};
    // No-grade soulshots: the NPC is the repeatable supply behind a cheaper public stack.
    const shot=1835,target={id:97901,selfId:shot,target:100},price=Math.min(...Npc.npcOffersAll(shot)
        .filter(s=>s.town==='Giran').map(s=>s.price));
    let state=await Life.upsertState({...members[3],characterId:97901,name:'ClanRaidSupply',accountName:'bot_clan_supply',
        activity:'party_wait',spotId:spot.id,adena:1000000,inventory:Life.inventorySummaryFromItems(await DB.fetchItems(97901)),
        stats:{...members[3].stats,money:[1000000,0,0,0],clanPartyObjective:objective}},'clan_supply_fixture');
    book.put({id:97302,ownerId:98302,storeType:1,kind:'shop',town:'Giran',
        lines:[{lineId:973020,selfId:shot,count:100,price:1}]});
    const nativeMarket={...Market,planPurchase:(s,id,n,o)=>Market.planPurchase(s,id,n,{...o,cost:()=>0})};
    const order=ClanSupply.reserve(state,objective,target,nativeMarket,new Map());
    assert(order.ok);
    assert.equal(order.marker.supply.cashNeeded,100*price);
    state=await Life.upsertState({...state,stats:{...state.stats,raidSupplyPreparation:order.marker}},'clan_supply_reserved');
    assert(Supply.held(state));
    const Formation=require('../src/GameServer/Bot/Population/RequiredPartyFormation');
    assert(!Formation.eligible(state),'a pending supply order cannot join an unfinished roster');
    assert.equal(Supply.held({...state,stats:{...state.stats,clanPartyObjective:null}}),null,'goal rotation revokes purchasing authority');
    const departed=await ClanSupply.advance(state,Life,nativeMarket);
    const errand=require('../src/GameServer/Bot/Population/CombinedErrandPolicy').pending(departed)[0];
    assert(errand && errand.raidPreparationId===order.marker.id);
    assert.equal(errand.money,100*price);
    book.remove(97302); // Any buyer can exhaust the public stack during travel.
    const arrived=await Life.upsertState({...departed,activity:'shopping',currentRegion:'Giran',
        stats:{...departed.stats,travel:null}},'clan_supply_arrived');
    const bought=await Market.tryPurchase(arrived);
    assert(bought.purchased,JSON.stringify(bought));
    assert.equal(Native.amount(await DB.fetchItems(97901),shot),100);
    assert.equal(Native.amount(await DB.fetchItems(97901),57),1000000-100*price);
    const complete=await ClanSupply.advance({...bought.state,activity:'party_wait',
        stats:{...bought.state.stats,travel:null,marketReturn:null}},Life,nativeMarket);
    assert.equal(complete.stats.raidSupplyPreparation,null,'a physically supplied member returns to clan assembly');
    assert(Formation.eligible(complete),JSON.stringify({message:'formation after procurement',phase:complete.phase,
        activity:complete.activity,party:complete.party,partyId:complete.partyId,
        objective:complete.stats.clanPartyObjective,request:complete.stats.partyRequest,equipment:complete.stats.equipmentPlan}));
    assert.equal(Supply.purchaseBudget(complete,{itemId:shot,raidPreparationId:order.marker.id}),0,'completed order cannot debit twice');
    await DB.close();
}

main().catch(error=>{console.error(error);process.exitCode=1;}).finally(async()=>{
    await invoke('Database').close();fs.rmSync(isolated.directory,{recursive:true,force:true});
});
