const assert=require('assert');
require('../src/Global');
const Planner=invoke('GameServer/Bot/AI/BotSupportPlanner');
const Loadout=invoke('GameServer/Bot/AI/PartyBuffLoadout');
const Effects=invoke('GameServer/Effects/EffectStore');
const Stats=invoke('GameServer/Effects/EffectStats');
const Rules=invoke('GameServer/Skills/C4SkillRules');
const Ticker=invoke('GameServer/Effects/EffectTicker');
const World=invoke('GameServer/World/World');
const {registerSessions}=require('./helpers/worldSessions');
const Bots=invoke('GameServer/Bot/BotManager');
const FollowingState=invoke('GameServer/Bot/AI/States/FollowingState');
const Admin=invoke('GameServer/World/Generics/NpcBypasses/AdminFullBuff');
const originalRefresh=Ticker.refreshEffects;
Ticker.refreshEffects=()=>{};

function skill(id,level=1) {
    const semantic=Rules.resolve({selfId:id,level});
    return {fetchSelfId:()=>id,fetchLevel:()=>level,fetchName:()=>semantic.effect,
        fetchSemantic:()=>semantic,fetchPassive:()=>false,fetchConsumedMp:()=>10,fetchPower:()=>0,
        fetchTargetKind:()=>semantic.target,fetchDistance:()=>semantic.target==='party'?-1:600,
        fetchBuffTime:()=>semantic.isDance?120000:semantic.durationMs||1200000};
}
let id=8800000;
function member(classId,skills=[],shield=false) {
    const actor={id:++id,mp:100,fetchId(){return this.id;},fetchClassId:()=>classId,
        fetchName:()=>String(classId),fetchMp(){return this.mp;},fetchMaxMp:()=>100,
        fetchHp:()=>100,fetchMaxHp:()=>100,fetchLocX:()=>0,fetchLocY:()=>0,fetchLocZ:()=>0,
        isDead:()=>false,fetchIsOnline:()=>true,skillset:{fetchSkills:()=>skills},
        state:{fetchDead:()=>false,fetchHits:()=>false,fetchCasts:()=>false,fetchTowards:()=>false},
        backpack:{fetchTotalWeaponKind:()=>classId===34?'Weapon.Dual':'Weapon.Sword',
            fetchItems:()=>shield?[{fetchEquipped:()=>true,fetchSlot:()=>8}]:[]}};
    const session={actor,plan:'following'};actor.session=session;return {actor,session};
}
// Cast the party's support rotation to its end, landing each buff through the store.
function rotate(rows,providers,limit=100) {
    let casts=0;
    for(;casts<limit;casts++) {
        const action=Planner.nextPartyAction(rows,providers);if(!action)break;
        const s=action.skill.fetchSemantic(),targets=action.skill.fetchTargetKind()==='party'?rows.map(r=>r.actor):[action.target];
        for(const a of targets) Effects.apply(a,{...s,key:s.effect,id:action.skill.fetchSelfId(),level:action.skill.fetchLevel(),type:'buff',durationMs:action.skill.fetchBuffTime()});
    }
    return casts;
}
// A companion standing idle by its leader: FollowingState reads more of the actor than the
// planner does; every other accessor answers 0/false (no target, not seated, not moving).
function idle(row) {
    Object.assign(row.actor,{select(){},unselect(){},moveTo(){}});
    const stub=target=>new Proxy(target,{get:(t,k)=>k in t||!/^(fetch|is|set)[A-Z]/.test(String(k))?t[k]:()=>0});
    row.actor.state=stub(row.actor.state);row.actor.backpack=stub(row.actor.backpack);
    row.actor=stub(row.actor);row.session.actor=row.actor;row.actor.session=row.session;
    Object.assign(row.session,{accountId:`bot_${row.actor.id}`,dataSendToMe(){},dataSendToOthers(){},dataSendToMeAndOthers(){}});
    return row;
}
function companionIdleTicks(companion,ticks) {
    const clock=Date.now;let at=clock();
    try {
        Date.now=()=>at;
        for(let i=0;i<ticks;i++) {
            at+=1000;
            FollowingState.tick(companion.session,companion.actor,{skillExec(){}},{say(){},executeCombat(){},executePvPCombat(){}});
        }
    } finally {Date.now=clock;}
}
const buffKeys=actor=>Effects.list(actor).filter(Effects.includedInBuffCount).map(e=>e.key).sort();
try {
    const leader=member(6,[],true),healer=member(43,[skill(1059,3),skill(1268,3)]),
        prophet=member(17,[1040,1045,1048,1032,1044,1036,1182,1189,1191,1204,1243,1077,1240,1242,1068,1086,1085,1078].map(id=>skill(id))),
        tank=member(20,[],true),singer=member(21,[264,265,266,267,268,269,270,306].map(id=>skill(id)),true),
        orc=member(52,[1002,1006,1007,1009,1251,1252,1253,1308,1309,1310].map(id=>skill(id))),
        dwarf=member(57,[],true),dancer=member(34,[271,272,273,274,275,276,277,309].map(id=>skill(id)));
    const rows=[leader,healer,prophet,tank,singer,orc,dwarf,dancer];leader.leader=true;
    rows.slice(1).forEach(r=>Object.assign(r.session,{partyCompanion:true,followPlayerSession:leader.session}));
    registerSessions(rows.map(r=>r.session));Bots.sessions=rows.slice(1).map(r=>r.session);
    const providers=rows.map(r=>r.actor),context={fire:true,poison:true};
    let selected=Planner.desiredLoadout(rows,providers,context);
    for(const row of rows) {
        const keys=selected.selected.get(row.actor);
        assert(keys.size<=20);
        for(const key of ['song_of_earth','song_of_hunter','song_of_warding','dance_of_warrior','dance_of_fire','dance_of_fury']) {
            assert(keys.has(key),`${row.actor.fetchClassId()}: reserve space for ${key}`);
        }
        assert(!keys.has('invigor'));assert(!keys.has('resist_aqua'));assert(!keys.has('resist_wind'));
        assert(keys.has('resist_fire'),`observed fire attacks justify protection: ${row.actor.fetchClassId()} ${[...keys]}`);
    }
    for(const row of [healer,prophet]) {
        const keys=selected.selected.get(row.actor);
        assert(!keys.has('bless_shield'),'no shield, no shield buff');
        assert(!keys.has('chant_of_battle'),'selective Might prevents pollution from the party chant');
        assert(!keys.has('chant_of_fury'),'selective Haste leaves caster slots free');
    }
    assert(!selected.selected.get(dancer.actor).has('bless_shield'),'dual swords cannot use shield buffs');
    const casterOrc=member(52);
    casterOrc.actor.backpack.fetchEquippedWeapon=()=>({fetchKind:()=>'Weapon.Etc',fetchName:()=>"Unicorn's Horn",fetchPAtk:()=>100,fetchMAtk:()=>143});
    assert.strictEqual(Loadout.useful(casterOrc.actor,skill(1068),{}),false,'caster-armed Warcryer does not request melee buffs');
    assert.strictEqual(Loadout.useful(singer.actor,skill(1068),{}),true,'Sword Singer retains physical support buffs');
    const serialize=plan=>rows.map(r=>[...plan.selected.get(r.actor)].sort());
    const steady=serialize(selected);prophet.actor.mp=0;
    assert.deepStrictEqual(serialize(Planner.desiredLoadout(rows,providers,context)),steady,'temporary MP loss must not churn the loadout');prophet.actor.mp=100;
    const empty=Planner.desiredLoadout(rows,providers,{});
    assert(!empty.selected.get(leader.actor).has('resist_fire'),'fire resistance is not unconditional');
    assert.strictEqual(Planner.isUsefulForTarget(healer.actor,skill(1032),null,{bleed:true}),true);

    const block=skill(1304,3),elder=member(30,[block]),shieldlessLeader=member(9),shieldTarget=member(6);
    const Backpack=invoke('GameServer/Model/Backpack'),shieldBag=new Backpack({});
    let equipped=false;
    shieldTarget.actor.backpack=shieldBag;
    shieldBag.items=[{isArmor:()=>true,fetchKind:()=>'Armor.Shield',fetchSlot:()=>8,fetchEquipped:()=>equipped}];
    const blockRows=[{...shieldlessLeader,leader:true},shieldTarget,elder];
    const blockProviders=[elder.actor];
    assert.strictEqual(Planner.nextPartyAction(blockRows,blockProviders),null,'Advanced Block skips a shield in the bag');
    equipped=true;
    shieldBag.equipPaperdoll(8,1,19);
    assert.strictEqual(Planner.nextPartyAction(blockRows,blockProviders)?.target,shieldTarget.actor,
        'Advanced Block targets the member who equipped a shield');
    equipped=false;
    shieldBag.unequipPaperdoll(8);
    assert.strictEqual(Planner.nextPartyAction(blockRows,blockProviders),null,'unequipping the shield invalidates the planned cast');
    const AttackModel=invoke('GameServer/Actor/Attack'),attackModel=new AttackModel();
    const automatedSession={botSession:true,dataSendToMe(){}};
    assert.strictEqual(attackModel.validateSkillTarget(automatedSession,elder.actor,shieldTarget.actor,block),false,
        'a bot cast arriving after the target unequips the shield is rejected');
    assert.strictEqual(attackModel.validateSkillTarget({},elder.actor,shieldTarget.actor,block),true,
        'a manual cast uses the original skill targeting rules');

    // Simulate the actual overfull legacy party and converge by native effects,
    // preserving party-wide landing and the normal nextAction/capacity guards.
    const legacy=[1002,1007,1009,1032,1036,1044,1045,1048,1059,1078,1182,1189,1191,1204,1243,1251,1253,1308,1309,1310];
    for(const r of rows) for(const sid of legacy){const k=skill(sid),s=k.fetchSemantic();Effects.apply(r.actor,{...s,key:s.effect,id:sid,type:'buff',durationMs:1200000});}
    const passive={key:'armor_set:test',id:3516,type:'item_passive',dispellable:false,stats:{maxHpAdd:270}};
    Effects.apply(prophet.actor,passive);
    assert.strictEqual(Effects.list(prophet.actor).filter(Effects.includedInBuffCount).length,20);
    assert.strictEqual(Effects.packetEffects(prophet.actor).length,20,'passives do not enter effect packets');
    assert.strictEqual(Stats.add(prophet.actor,'maxHpAdd'),270,'the armor bonus still contributes to stats');
    const firstCasts=rotate(rows,providers,180);
    assert(firstCasts<180,'the rotation must terminate instead of endlessly replacing buffs');
    assert.strictEqual(Planner.hasPendingAction(rows,providers),false,'finished buffing releases the pull');
    assert(Effects.list(prophet.actor).some(e=>e.type==='item_passive'),'buffing cannot remove set bonuses');
    for(const r of rows) assert(Effects.list(r.actor).filter(Effects.includedInBuffCount).length<=20);
    // The overfull legacy buffs end by expiry, never by the planner; then the
    // rotation lands the party music.
    const clock=Date.now,afterLegacy=clock()+1200001,refreshAt=afterLegacy+91000;
    let casts=0,refreshes=0;
    try {
        Date.now=()=>afterLegacy;
        casts=rotate(rows,providers,180);
        assert(casts>0 && casts<180,'the rotation must terminate instead of endlessly replacing buffs');
        assert.strictEqual(Planner.hasPendingAction(rows,providers),false,'finished buffing releases the pull');
        for(const r of rows) {
            const effects=Effects.list(r.actor);
            assert(effects.filter(Effects.includedInBuffCount).length<=20);
            assert(effects.some(e=>e.key==='dance_of_fury'),`after ${casts} casts, ${r.actor.fetchClassId()}: ${effects.map(e=>e.key)}`);
            assert(effects.some(e=>e.key==='song_of_hunter'));
        }
        assert.strictEqual(Planner.needsSkill(leader.actor,skill(1040)),false,'ordinary Shield coexists with Song of Earth');
        Date.now=()=>refreshAt;
        for(;refreshes<100;refreshes++) {
            const action=Planner.nextPartyAction(rows,providers);if(!action)break;
            const s=action.skill.fetchSemantic();
            assert(s.isDance,'only short-duration music is due after 91 seconds');
            for(const {actor} of rows) Effects.apply(actor,{...s,key:s.effect,id:action.skill.fetchSelfId(),level:action.skill.fetchLevel(),type:'buff',durationMs:action.skill.fetchBuffTime()});
        }
        assert(refreshes>0 && refreshes<100,'music refresh also converges without eviction loops');
    } finally {Date.now=clock;}
    const musicOnly=member(6);
    Effects.apply(musicOnly.actor,{key:'song_of_earth',id:264,level:1,type:'buff',stats:{pDefMul:1.25},durationMs:120000});
    assert.strictEqual(Planner.needsSkill(musicOnly.actor,skill(1040)),true,'a song cannot substitute for an ordinary buff');
    Effects.apply(musicOnly.actor,{key:'armor:test',id:999,type:'item_passive',stats:{pDefMul:1.25}});
    assert.strictEqual(Planner.needsSkill(musicOnly.actor,skill(1040)),true,'armor cannot substitute for an ordinary buff');

    // Non-dispellable or externally supplied effects are reserved, not silently
    // budgeted as removable space. Even a single full recipient blocks an aura.
    const protectedTarget=member(6),other=member(6),externalRows=[protectedTarget,other];
    Effects.apply(protectedTarget.actor,{key:'might',id:1068,type:'buff',dispellable:false,durationMs:1200000});
    for(let i=0;i<19;i++)Effects.apply(protectedTarget.actor,{key:`external_${i}`,id:8000+i,type:'buff',durationMs:1200000});
    const externalPlan=Planner.desiredLoadout(externalRows,[singer.actor],{});
    assert.strictEqual(externalPlan.chosen.length,0,'a party aura must not evict external effects on another member');
    rotate(externalRows,[prophet.actor,singer.actor]);
    assert.strictEqual(Effects.list(protectedTarget.actor).length,20,'protected effects survive party buffing');

    const weak=member(17,[skill(1068,1)]),strong=member(52,[skill(1007,3)]),fighter=member(6),caster=member(43);
    const strengthPlan=Planner.desiredLoadout([fighter,caster,weak,strong],[weak.actor,strong.actor],{});
    assert(strengthPlan.selected.get(fighter.actor).has('chant_of_battle'),'do not replace a stronger chant with a weaker individual buff');
    const away=member(6),nearSinger=member(21,[skill(264)]);
    away.actor.fetchLocX=()=>3000;
    Effects.apply(away.actor,{key:'song_of_earth',id:264,level:1,type:'buff',stats:{pDefMul:1.25},durationMs:120000});
    rotate([away,nearSinger],[nearSinger.actor]);
    assert(Effects.list(away.actor).some(e=>e.key==='song_of_earth'),'leaving aura range must not strip an existing song');
    const outsider=member(6),overlord=member(51,[skill(1005),skill(1032)]);
    Effects.apply(outsider.actor,{key:'invigor',id:1032,level:1,type:'buff',durationMs:1200000});
    const Attack=invoke('GameServer/Actor/Attack'),resolve=Attack.prototype.resolveSkillTargets;
    try {
        Attack.prototype.resolveSkillTargets=()=>[overlord.actor,outsider.actor];
        rotate([overlord],[overlord.actor]);
        assert(Effects.list(outsider.actor).some(e=>e.key==='invigor'),'clan aura recipients outside the party retain ownership of their buffs');
    } finally {Attack.prototype.resolveSkillTargets=resolve;}

    // Native songs/dances also land on party summons. Their existing aura
    // effects must not turn into protected outsiders' buffs on the next tick.
    const musicLeader=member(6),musicSinger=member(21,[skill(267)]),musicDancer=member(34,[skill(274)]),
        warlock=member(14),necromancer=member(13),shieldProvider=member(17,[skill(1040)]);
    const musicRows=[musicLeader,musicSinger,musicDancer,warlock,necromancer,shieldProvider];
    musicLeader.leader=true;
    musicRows.slice(1).forEach(r=>Object.assign(r.session,{partyCompanion:true,followPlayerSession:musicLeader.session}));
    const summons=[warlock,necromancer].map((owner,index)=>{
        const summon=member(0).actor;
        delete summon.session;
        summon.fetchOwnerId=()=>owner.actor.fetchId();
        owner.actor[index===0?'summon':'pet']=summon;
        Effects.apply(summon,{key:'shield',id:1040,level:1,type:'buff',durationMs:1200000});
        return summon;
    });
    const originalUsers=World.user,originalBots=Bots.sessions,musicClock=Date.now;
    let musicNow=musicClock();
    const musicActors=[...musicRows.map(r=>r.actor),...summons],musicProviders=musicRows.map(r=>r.actor);
    const NativeEffects=invoke('GameServer/Skills/C4SkillEffects'),attack=new Attack();
    const castNative=action=>{
        const targets=action.skill.fetchTargetKind()==='party'
            ? attack.resolveSkillTargets(action.provider.session,action.provider,action.target,action.skill)
            : [action.target];
        if(action.skill.fetchTargetKind()==='party') {
            assert(summons.every(s=>targets.includes(s)),'native music reaches both a summon and a pet');
        }
        for(const target of targets) {
            assert(NativeEffects.execute(action.provider.session,action.provider,target,action.skill,{magicSkill:false}).effect,
                'the native cast must create a real effect');
        }
    };
    try {
        Date.now=()=>musicNow;
        registerSessions(musicRows.map(r=>r.session));Bots.sessions=musicRows.slice(1).map(r=>r.session);
        const initial=Planner.desiredLoadout(musicRows,musicProviders,{});
        for(const provider of [musicSinger.actor,musicDancer.actor]) {
            const musicSkill=provider.skillset.fetchSkills()[0];
            castNative({provider,target:musicLeader.actor,skill:musicSkill});
        }
        musicNow+=1100;
        const afterCast=Planner.desiredLoadout(musicRows,musicProviders,{});
        for(const actor of musicActors) {
            assert.deepStrictEqual([...afterCast.selected.get(actor)].sort(),[...initial.selected.get(actor)].sort(),
                'landing music on a summon must not change the desired party loadout');
        }
        for(const actor of musicActors) {
            assert(Effects.packetEffects(actor).some(e=>e.id===267 && e.duration===119));
            assert(Effects.packetEffects(actor).some(e=>e.id===274 && e.duration===119));
            const packets=[{buffer:invoke('GameServer/Network/Response/PartySpelled').fromActor(actor),offset:13,countOffset:9}];
            if(!summons.includes(actor))packets.push({buffer:invoke('GameServer/Network/Response/AbnormalStatusUpdate').fromActor(actor),offset:3,countOffset:1});
            for(const {buffer,offset,countOffset} of packets) {
                const count=countOffset===1?buffer.readUInt16LE(countOffset):buffer.readInt32LE(countOffset);
                const entries=Array.from({length:count},(_,i)=>({id:buffer.readInt32LE(offset+i*10),duration:buffer.readInt32LE(offset+i*10+6)}));
                assert(entries.some(e=>e.id===267 && e.duration===119),'the native client packet retains the song');
                assert(entries.some(e=>e.id===274 && e.duration===119),'the native client packet retains the dance');
            }
        }
        for(const summon of summons) {
            assert(Effects.list(summon).some(e=>e.key==='shield'),'a pet keeps its single-target shield after the music rotation');
        }
        for(let i=0;i<10;i++) {
            const action=Planner.nextPartyAction(musicRows,musicProviders);if(!action)break;
            castNative(action);
        }
        assert.strictEqual(Planner.hasPendingAction(musicRows,musicProviders),false,'buffing with summons converges');
        musicNow+=90000;
        let musicRefreshes=0;
        for(;musicRefreshes<10;musicRefreshes++) {
            const action=Planner.nextPartyAction(musicRows,musicProviders);if(!action)break;
            assert(action.skill.fetchSemantic().isDance,'only music is due before its two-minute expiry');
            castNative(action);
            musicNow+=1000;
        }
        assert.strictEqual(musicRefreshes,2,'each song/dance refreshes once without an eviction loop');
        assert(musicActors.every(actor=>Effects.packetEffects(actor).some(e=>e.id===267 && e.duration>110)));
    } finally {
        musicActors.forEach(actor=>Ticker.clearAll(actor));
        Date.now=musicClock;World.user=originalUsers;Bots.sessions=originalBots;
    }

    // Read the native NPC combat-skill list, and retain context across short
    // gaps between pulls instead of removing/recasting resistance each kill.
    const realNow=Date.now,oldNpc=World.npc,oldRadius=World.fetchNpcsInRadius;
    let now=900000,nearby=true;
    try {
        Date.now=()=>now;
        World.npc={grid:{}};
        World.fetchNpcsInRadius=()=>nearby?[{fetchId:()=>771,fetchName:()=>'',fetchAttackable:()=>true,isDead:()=>false,
            fetchLocX:()=>0,fetchLocY:()=>0,fetchCombatSkills:()=>[{fetchSemantic:()=>({trait:'fire'})}]}]:[];
        const target=member(6),provider=member(17,[skill(1191)]),party=[target,provider];target.leader=true;
        assert(Planner.desiredLoadout(party,[provider.actor]).selected.get(target.actor).has('resist_fire'));
        nearby=false;now+=1000;
        assert(Planner.desiredLoadout(party,[provider.actor]).selected.get(target.actor).has('resist_fire'),'keep resistance between nearby pulls');
        now+=61000;
        assert(!Planner.desiredLoadout(party,[provider.actor]).selected.get(target.actor).has('resist_fire'),'retire resistance after leaving the encounter');
    } finally {Date.now=realNow;World.npc=oldNpc;World.fetchNpcsInRadius=oldRadius;}
    assert.strictEqual(Loadout.useful(leader.actor,skill(1191),{fire:true}),true);

    // Raid preparation trades a few unused caster slots for substantially
    // fewer native casts, while ordinary mixed-party slot policy stays intact.
    const raidTank=member(6), raidHealer=member(43,[skill(1040,3),skill(1059,3)]),
        raidProphet=member(17,[skill(1040,3),skill(1068,3)]),
        raidOrc=member(52,[skill(1009,3),skill(1007,3)]),
        raidDps=member(0), raidSinger=member(21,[skill(264)]), raidDancer=member(34,[skill(271)]);
    const raidRows=[raidTank,raidHealer,raidProphet,raidOrc,raidDps,raidSinger,raidDancer];
    const raidProviders=raidRows.map(r=>r.actor);
    const Parties=invoke('GameServer/Bot/Population/BackgroundPartyState'),findParty=Parties.find;
    raidTank.actor.session.hotBackgroundPartyId='buff-test-raid';
    try {
        Parties.find=id=>id==='buff-test-raid'?{stats:{objective:{sourceKind:'raid'}}}:findParty.call(Parties,id);
        const raidLoadout=Planner.desiredLoadout(raidRows,raidProviders,{});
        assert(raidLoadout.selected.get(raidTank.actor).has('chant_of_battle'),
            'prefer a same-strength group chant over many individual Might casts during a raid');
        assert(raidLoadout.selected.get(raidTank.actor).has('chant_of_shielding'));
        for(const r of raidRows) {
            assert(raidLoadout.selected.get(r.actor).size<=20);
            assert(raidLoadout.selected.get(r.actor).has('song_of_earth'));
            assert(raidLoadout.selected.get(r.actor).has('dance_of_warrior'));
        }
        let raidCasts=0,healerCasts=0;
        for(;raidCasts<30;raidCasts++) {
            const action=Planner.nextPartyAction(raidRows,raidProviders,{partyMusicLast:true});
            if(!action)break;
            if(action.provider===raidHealer.actor) {
                healerCasts++;
                assert.equal(action.skill.fetchSelfId(),1059,'healer only supplies its unique Empower, not shared Shield');
            }
            const semantic=action.skill.fetchSemantic();
            const recipients=action.skill.fetchTargetKind()==='party'?raidRows.map(r=>r.actor):[action.target];
            for(const recipient of recipients)Effects.apply(recipient,{...semantic,key:semantic.effect,
                id:action.skill.fetchSelfId(),level:action.skill.fetchLevel(),type:'buff',durationMs:action.skill.fetchBuffTime()});
        }
        assert(raidCasts<15,'mass buffs must converge with fewer casts than two single-target buffs per member');
        assert(healerCasts>0,'the healer still supplies useful unique buffs');
        assert.equal(Planner.hasPendingAction(raidRows,raidProviders),false,
            'readiness must use the same raid loadout as casting, not wait for replaced single buffs');
        assert(Effects.list(raidTank.actor).some(e=>e.key==='chant_of_battle'),
            'loadout maintenance must not strip the selected raid chant');
        console.log(`Raid group-buff preparation converged in ${raidCasts} casts (${healerCasts} unique healer casts)`);
    } finally {Parties.find=findParty;}
    // Native family replacement and the desired loadout must agree, otherwise
    // Avatar/Body or Prophecy/CoV keep evicting one another on every bot tick.
    const familyTank=member(6),familyProphet=member(17,[skill(1036,2),skill(1045,6),skill(1356)]),
        familyOrc=member(52,[skill(1006,3),skill(1311,6),skill(1363)]),
        familyHealer=member(43,[skill(1355)]);
    const familyRows=[familyTank,familyProphet,familyOrc,familyHealer];
    const familyProviders=familyRows.slice(1).map(row=>row.actor);
    const familyClock=Date.now;
    let familyNow=Date.now(),familyCasts=0;
    try {
        Date.now=()=>familyNow;
        for(;familyCasts<40;familyCasts++) {
            const action=Planner.nextPartyAction(familyRows,familyProviders);
            if(!action)break;
            const semantic=action.skill.fetchSemantic();
            const recipients=action.skill.fetchTargetKind()==='party'?familyRows.map(row=>row.actor):[action.target];
            for(const recipient of recipients)Effects.apply(recipient,{...semantic,key:semantic.effect,
                id:action.skill.fetchSelfId(),level:action.skill.fetchLevel(),type:'buff',durationMs:action.skill.fetchBuffTime()});
            familyNow+=1000;
        }
        assert(familyCasts>0 && familyCasts<40,'shared native families must converge');
        assert.strictEqual(Planner.hasPendingAction(familyRows,familyProviders),false);
        for(const {actor} of familyRows) {
            for(const family of ['MagicDefUp','MaxHPUp','CoV']) {
                assert.strictEqual(Effects.list(actor).filter(effect=>effect.stackFamily===family).length,1,
                    `one ${family} effect per recipient`);
            }
        }
        familyNow+=1000;
        assert.strictEqual(Planner.nextPartyAction(familyRows,familyProviders),null,'no immediate family rebuff loop');
    } finally {Date.now=familyClock;}

    // A buff ends by expiry, dispel, death, same-type replacement or the
    // 21st-buff eviction (C4), never because a party member plans another.
    const warcryerChants=()=>[1002,1006,1007,1009,1251,1252,1253,1308,1309,1310].map(id=>skill(id,2));
    const oldNpcs=World.npc,oldNpcRadius=World.fetchNpcsInRadius,oldBotSessions=Bots.sessions,oldTargets=Attack.prototype.resolveSkillTargets;
    try {
        World.npc={grid:{},spawns:[]};World.fetchNpcsInRadius=()=>[];
        const admin=idle(member(2)),warcryer=idle(member(52,warcryerChants()));
        admin.session.accountId='admin_player';
        Object.assign(warcryer.session,{partyCompanion:true,followPlayerSession:admin.session});
        registerSessions([admin.session,warcryer.session]);Bots.sessions=[warcryer.session];
        Admin.applyProfile(admin.session,admin.actor,'melee',{refresh:false,scheduleExpiry:false});
        const adminBuffs=buffKeys(admin.actor);
        assert.strictEqual(adminBuffs.length,20);
        companionIdleTicks(warcryer,3);
        assert.deepStrictEqual(buffKeys(admin.actor),adminBuffs,'companion idle ticks keep all 20 admin buffs on the player');

        // The player stands outside the Warcryer's chant radius but inside the
        // Overlord's reach; the party keeps Chant of Shielding, so does he.
        const at=(row,x)=>{row.actor.fetchLocX=()=>x;return idle(row);};
        const player=at(member(2),0),fighter=at(member(2),1500),wc=at(member(52,[skill(1009,3)]),1500),
            ol=at(member(51,[skill(1005,3)]),700),r6=[player,fighter,wc,ol];
        player.session.accountId='r6_player';
        [fighter,wc,ol].forEach(r=>Object.assign(r.session,{partyCompanion:true,followPlayerSession:player.session}));
        registerSessions(r6.map(r=>r.session));Bots.sessions=[fighter,wc,ol].map(r=>r.session);
        const shielding=skill(1009,3).fetchSemantic();
        for(const r of r6) Effects.apply(r.actor,{...shielding,key:shielding.effect,id:1009,level:3,type:'buff',durationMs:1200000});
        Attack.prototype.resolveSkillTargets=()=>[ol.actor,player.actor];
        companionIdleTicks(ol,2);companionIdleTicks(wc,2);
        for(const r of r6) assert(Effects.list(r.actor).some(e=>e.key==='chant_of_shielding'),
            'every member keeps Chant of Shielding, the player outside the chant radius included');
    } finally {
        World.npc=oldNpcs;World.fetchNpcsInRadius=oldNpcRadius;Bots.sessions=oldBotSessions;Attack.prototype.resolveSkillTargets=oldTargets;
    }

    // An admin-buffed player loses only the buffs C4 evicts when a chant of a
    // new stack type lands; weaker chants of his types do not land on him.
    const buffed=member(2),chanter=member(52,warcryerChants()),partner=member(2),chantRows=[buffed,chanter,partner];
    buffed.leader=true;
    [chanter,partner].forEach(r=>Object.assign(r.session,{partyCompanion:true,followPlayerSession:buffed.session}));
    Admin.applyProfile(buffed.session,buffed.actor,'melee',{refresh:false,scheduleExpiry:false});
    const beforeChants=buffKeys(buffed.actor);
    assert(rotate(chantRows,[chanter.actor])<100,'the chant rotation terminates');
    const afterChants=buffKeys(buffed.actor);
    const lost=beforeChants.filter(k=>!afterChants.includes(k)),gained=afterChants.filter(k=>!beforeChants.includes(k));
    for(const key of ['guidance','death_whisper','vampiric_rage'])
        assert(afterChants.includes(key),`the player keeps the stronger ${key}: lost ${lost}, gained ${gained}`);
    for(const key of ['chant_of_eagle','chant_of_rage','chant_of_vampire'])
        assert(!afterChants.includes(key),`a weaker ${key} does not land beside or over the prophet buff`);
    assert.strictEqual(lost.length,gained.length,`one buff leaves per chant landed: lost ${lost}, gained ${gained}`);
    assert.strictEqual(afterChants.length,20);

    // The planner's benefit names agree with the store's stack types.
    for(const [key,id] of Object.entries({chant_of_battle:1007,power_of_paagrio:1003,chant_of_shielding:1009,
        chant_of_flame:1002,chant_of_fire:1006,chant_of_fury:1251,chant_of_rage:1253,chant_of_eagle:1309,
        chant_of_vampire:1310,chant_of_predator:1308,chant_of_evasion:1252,soul_of_paagrio:1365,
        wisdom_of_paagrio:1004,eye_of_paagrio:1364,vision_of_paagrio:1249,protection_of_paagrio:1250,
        blessing_of_paagrio:1005,glory_of_paagrio:1008,tact_of_paagrio:1260,rage_of_paagrio:1261,
        body_of_avatar:1311,prophecy_of_water:1355,prophecy_of_fire:1356,prophecy_of_wind:1357,chant_of_victory:1363})) {
        const semantic=Rules.resolve({selfId:id,level:1});
        assert.strictEqual(semantic.effect,key);
        assert.strictEqual(Loadout.family(key),Loadout.family(key,semantic.stackFamily),`${key}: benefit name follows its stack type`);
    }
    // Cold-state bless_shield shield detection (via inventory despite empty coldBuffActor.backpack.fetchItems)
    // and berserker_spirit / rage_of_paagrio role guards.
    const Data=invoke('GameServer/DataCache');
    Data.init({validate:false});
    const Combat=invoke('GameServer/Bot/Population/ColdCombatProfile');
    const Background=invoke('GameServer/Bot/Population/BackgroundResolver');
    const shieldItem=Data.items.find(item=>item.template?.kind==='Armor.Shield' && item.etc?.slot===8);
    assert(shieldItem,'shield template exists');
    const coldActor=(classId,inventory={})=>({
        classId,inventory,fetchId:()=>++id,fetchClassId:()=>classId,isDead:()=>false,
        backpack:{fetchItems:()=>[],fetchEquippedWeapon:()=>null,fetchTotalWeaponKind:()=>''}
    });
    const shieldedColdTank=coldActor(20,{[shieldItem.selfId]:{selfId:shieldItem.selfId,amount:1,equipped:true,slot:8}});
    const bagShieldColdTank=coldActor(20,{[shieldItem.selfId]:{selfId:shieldItem.selfId,amount:1,equipped:false,slot:8}});
    const shieldlessColdTank=coldActor(20,{});
    const blessShield=skill(1243,6),berserk=skill(1062,2),rage=skill(1261,2);
    assert.strictEqual(Loadout.canTarget(shieldedColdTank,'bless_shield'),true,'cold actor with equipped shield can receive Bless Shield');
    assert.strictEqual(Loadout.useful(shieldedColdTank,blessShield,{}),true,'cold shielded tank finds Bless Shield useful');
    assert.strictEqual(Loadout.canTarget(bagShieldColdTank,'bless_shield'),false,'cold actor with unequipped shield cannot receive Bless Shield');
    assert.strictEqual(Loadout.useful(bagShieldColdTank,blessShield,{}),false,'cold unequipped shield skips Bless Shield');
    assert.strictEqual(Loadout.canTarget(shieldlessColdTank,'bless_shield'),false,'cold shieldless actor cannot receive Bless Shield');
    assert.strictEqual(Loadout.useful(shieldlessColdTank,blessShield,{}),false,'cold shieldless actor skips Bless Shield');

    for(const nonDdClass of [20,30,17,51,52,12]) {
        const targetActor=coldActor(nonDdClass);
        assert.strictEqual(Loadout.useful(targetActor,berserk,{}),false,`class ${nonDdClass} must not receive Berserker Spirit`);
        assert.strictEqual(Loadout.useful(targetActor,rage,{}),false,`class ${nonDdClass} must not receive Rage of Paagrio`);
    }
    for(const ddClass of [8,9,2,55,57]) {
        const targetActor=coldActor(ddClass);
        assert.strictEqual(Loadout.useful(targetActor,berserk,{}),true,`damage dealer class ${ddClass} retains Berserker Spirit`);
        assert.strictEqual(Loadout.useful(targetActor,rage,{}),true,`damage dealer class ${ddClass} retains Rage of Paagrio`);
    }

    const auraOverlord=member(51,[rage]),auraTank=member(20,[],true),auraHealer=member(30),
        auraProphet=member(17),auraWarcryer=member(52),auraArcher=member(9);
    const auraApi={
        skills:actor=>actor.skillset.fetchSkills(),
        recipients:(rows)=>rows.map(r=>r.actor),
        isAura:s=>s.fetchSemantic().target==='ally',
        effects:()=>[],
        useful:(actor,s)=>Loadout.useful(actor,s,{})
    };
    const withTankAura=Loadout.build([auraOverlord,auraTank,auraArcher],[auraOverlord.actor],{},auraApi);
    assert.strictEqual(withTankAura.chosen.length,0,'Overlord skips Rage of Paagrio aura when a tank is among recipients');
    for(const [label,support] of [['healer',auraHealer],['Prophet',auraProphet],['Warcryer',auraWarcryer]]) {
        const withSupportAura=Loadout.build([auraOverlord,support,auraArcher],[auraOverlord.actor],{},auraApi);
        assert.strictEqual(withSupportAura.chosen.length,0,
            `Overlord skips Rage of Paagrio aura when a ${label} caster support is among recipients`);
    }
    const ddOnlyAura=Loadout.build([auraOverlord,auraArcher],[auraOverlord.actor],{},auraApi);
    assert.strictEqual(ddOnlyAura.chosen.length,1,'positive control: Overlord still casts Rage of Paagrio for a DD-only clan group');

    // End-to-end cold raid preparation: Prophet casts Bless Shield on the shielded tank
    // and Berserker Spirit only on the damage dealer, never on tank/healer/buffer.
    const coldState=(characterId,classId,learned=[],inventory={})=>{
        const state={characterId,level:52,clanId:0,loc:{locX:0,locY:0,locZ:0},inventory,
            stats:{classId,coldCombat:{classId,skills:Combat.skillSnapshotsFromRecords(learned.map(([selfId,level])=>({selfId,level}))),effects:[]}}};
        const p=Combat.profileFor(state);
        state.vitals={hp:p.maxHp,maxHp:p.maxHp,mp:p.maxMp,maxMp:p.maxMp};
        return state;
    };
    const coldPrep=Background.prepareRaidParty([
        coldState(99001,20,[],{[shieldItem.selfId]:{selfId:shieldItem.selfId,amount:1,equipped:true,slot:8}}),
        coldState(99002,17,[[1243,6],[1062,2]]),
        coldState(99003,30,[]),
        coldState(99004,9,[])
    ],1800000000000);
    assert.strictEqual(coldPrep.ready,true);
    const effectsOf=index=>coldPrep.memberResults[index].result.patch.stats.coldCombat.effects.map(e=>e.key);
    assert(effectsOf(0).includes('bless_shield'),'cold raid prep buffs shielded tank with Bless Shield');
    assert(!effectsOf(0).includes('berserker_spirit'),'cold raid prep never debuffs tank with Berserker Spirit');
    assert(!effectsOf(1).includes('bless_shield') && !effectsOf(1).includes('berserker_spirit'),'cold raid prep skips Bless Shield and Berserker Spirit on shieldless buffer');
    assert(!effectsOf(2).includes('bless_shield') && !effectsOf(2).includes('berserker_spirit'),'cold raid prep skips Bless Shield and Berserker Spirit on shieldless healer');
    assert(!effectsOf(3).includes('bless_shield') && effectsOf(3).includes('berserker_spirit'),'positive control: cold raid prep still gives Berserker Spirit to archer DD');

    // 3rd-class buff exclusions and role filters: Dance of Shadow (366), Touch of Life (341),
    // Dance of Siren (365), and Prophecies (1355-1357) vs universal Chant of Victory (1363).
    const SkillModel = invoke('GameServer/Model/Skill');
    const nativeBuff = (selfId, level = 1) => {
        const def = Data.skills.find(entry => Number(entry.selfId) === selfId);
        const row = def.levels.find(entry => Number(entry.level) === level);
        return new SkillModel({ ...utils.crushOb(def), ...row });
    };
    const danceShadow = nativeBuff(366), touchOfLife = nativeBuff(341), danceSiren = nativeBuff(365),
        bodyOfAvatar = nativeBuff(1311), chantOfVictory = nativeBuff(1363),
        prophecyWater = nativeBuff(1355), prophecyFire = nativeBuff(1356), prophecyWind = nativeBuff(1357),
        danceWarrior = nativeBuff(271);
    const archmage = member(94), phoenixKnight = member(90, [touchOfLife]), sagittarius = member(92),
        maestro = member(118), fortuneSeeker = member(117), swordMuse = member(100),
        spectralDancer = member(107, [danceShadow, danceSiren, danceWarrior]),
        hierophant = member(98, [prophecyFire]), evasSaint = member(105, [prophecyWater]),
        shillienSaint = member(112, [prophecyWind]), meleeDoomcryer = member(116, [bodyOfAvatar, chantOfVictory]),
        casterDoomcryer = member(116);
    spectralDancer.actor.backpack.fetchTotalWeaponKind = () => 'Weapon.Dual';
    casterDoomcryer.actor.backpack.fetchEquippedWeapon = () => ({
        fetchKind: () => 'Weapon.Etc', fetchName: () => "Unicorn's Horn", fetchPAtk: () => 100, fetchMAtk: () => 143
    });

    assert.strictEqual(Planner.supportSkills(phoenixKnight.actor).length, 0, 'Touch of Life (HP sacrifice) is excluded from supportSkills');
    assert.strictEqual(Planner.supportSkills(meleeDoomcryer.actor).map(s => s.fetchSelfId()).sort((a, b) => a - b).join(','),
        '1311,1363', 'positive control: zero-HP-cost healPercent buffs Body of Avatar and Chant of Victory stay in supportSkills');
    assert(!Planner.supportSkills(spectralDancer.actor).some(s => s.fetchSelfId() === 366),
        'Dance of Shadow is excluded from supportSkills');
    assert(Planner.supportSkills(spectralDancer.actor).some(s => s.fetchSelfId() === 271),
        'positive control: combat dances remain in supportSkills');
    assert.strictEqual(Loadout.useful(phoenixKnight.actor, touchOfLife, {}), false);
    assert.strictEqual(Loadout.useful(archmage.actor, danceShadow, {}), false);
    assert.strictEqual(Loadout.useful(phoenixKnight.actor, danceShadow, {}), false);

    // Dance of Siren: mage-only; skipped in pure fighter party, cast when a mage joins.
    assert.strictEqual(Loadout.useful(archmage.actor, danceSiren, {}), true, 'positive control: Dance of Siren is useful for mages');
    for (const nonMage of [phoenixKnight, sagittarius, maestro, fortuneSeeker, swordMuse, spectralDancer, hierophant, evasSaint]) {
        assert.strictEqual(Loadout.useful(nonMage.actor, danceSiren, {}), false,
            `Dance of Siren must be rejected for class ${nonMage.actor.fetchClassId()}`);
    }
    const fighterDancerParty = [phoenixKnight, sagittarius, spectralDancer];
    const fighterSirenPlan = Planner.desiredLoadout(fighterDancerParty, [spectralDancer.actor], {});
    assert(!fighterSirenPlan.chosen.some(c => c.key === 'dance_of_siren'),
        'Spectral Dancer skips Dance of Siren in a pure physical fighter party');
    assert(fighterSirenPlan.chosen.some(c => c.key === 'dance_of_warrior'),
        'positive control: Spectral Dancer still plans Dance of Warrior for a physical party');
    const mageDancerParty = [archmage, spectralDancer];
    const mageSirenPlan = Planner.desiredLoadout(mageDancerParty, [spectralDancer.actor], {});
    assert(mageSirenPlan.chosen.some(c => c.key === 'dance_of_siren'),
        'positive control: Spectral Dancer plans Dance of Siren when a mage is in the party');

    // Prophecies: Water for casters only; Fire & Wind for physical roles only; Chant of Victory universal.
    for (const casterMember of [archmage, hierophant, evasSaint, shillienSaint, casterDoomcryer]) {
        assert.strictEqual(Loadout.useful(casterMember.actor, prophecyWater, {}), true,
            `Prophecy of Water is useful for caster class ${casterMember.actor.fetchClassId()}`);
        assert.strictEqual(Loadout.useful(casterMember.actor, prophecyFire, {}), false,
            `Prophecy of Fire must not target caster class ${casterMember.actor.fetchClassId()}`);
        assert.strictEqual(Loadout.useful(casterMember.actor, prophecyWind, {}), false,
            `Prophecy of Wind must not target caster class ${casterMember.actor.fetchClassId()}`);
        assert.strictEqual(Loadout.useful(casterMember.actor, chantOfVictory, {}), true,
            `positive control: Chant of Victory remains useful for caster class ${casterMember.actor.fetchClassId()}`);
    }
    for (const physicalMember of [phoenixKnight, sagittarius, maestro, fortuneSeeker, swordMuse, spectralDancer, meleeDoomcryer]) {
        assert.strictEqual(Loadout.useful(physicalMember.actor, prophecyWater, {}), false,
            `Prophecy of Water must not target physical class ${physicalMember.actor.fetchClassId()}`);
        assert.strictEqual(Loadout.useful(physicalMember.actor, prophecyFire, {}), true,
            `Prophecy of Fire is useful for physical class ${physicalMember.actor.fetchClassId()}`);
        assert.strictEqual(Loadout.useful(physicalMember.actor, prophecyWind, {}), true,
            `Prophecy of Wind is useful for physical class ${physicalMember.actor.fetchClassId()}`);
        assert.strictEqual(Loadout.useful(physicalMember.actor, chantOfVictory, {}), true,
            `positive control: Chant of Victory remains useful for physical class ${physicalMember.actor.fetchClassId()}`);
    }

    console.log(`Party buff loadout: mixed roles, equipment, encounter protection, stable allocation, passive slots and ${casts} casts converged`);
} finally {Ticker.refreshEffects=originalRefresh;}
