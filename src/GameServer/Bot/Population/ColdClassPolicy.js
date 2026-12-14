const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const SkillRankIndex = require('../../Skills/SkillRankIndex');
const WeaponMask = invoke('GameServer/Skills/WeaponMask');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const SkillModel = invoke('GameServer/Model/Skill');
const DataCache = invoke('GameServer/DataCache');
const Formulas = invoke('GameServer/Formulas');
const ColdCombatProfile = invoke('GameServer/Bot/Population/ColdCombatProfile');
const NativeSelector = require('../AI/BotCombatUtilityNative');
const { coldRestRegenPerTick, restMpPerTick } = require('./ColdRest');

// A cold fight has no pathfinding geometry. Reuse class/skill validity and
// intent while keeping its existing damage, time and outcome abstraction.
// Adapters are built once per combat profile, not per attack. Every fight
// builds a new profile object, so the skill models, which depend only on the
// skill record, are shared by record content across fights and bots.
const adapters = new WeakMap();
const skillModels = new Map();
// The content key (JSON) cost the worker ~1.4 % of its time, and a kit's
// records are the same objects fight after fight (the kit store keeps the
// saved list). recordModels: record -> its model last time; modelFields:
// model -> the own keys and primitive values of the record it was built from
// (none with a nested value). A plain record that still has exactly those
// keys, in that order, and values stringifies to that model's key, so it
// takes the model without the key; any change goes through the key again.
const recordModels = new WeakMap(), modelFields = new WeakMap();
function sameFields(record, fields) {
    if (Object.getPrototypeOf(record) !== Object.prototype) return false;
    let index = 0;
    for (const key in record) {
        if (key !== fields.keys[index] || record[key] !== fields.values[index]) return false;
        index++;
    }
    return index === fields.keys.length;
}
function primitive(value) {
    return value === null || (typeof value !== 'object' && typeof value !== 'function');
}
function skillModel(record) {
    const held = recordModels.get(record), fields = held && modelFields.get(held);
    if (fields && sameFields(record, fields)) return held;
    const skill = contentModel(record);
    if (typeof record === 'object' && record !== null && modelFields.has(skill)) recordModels.set(record, skill);
    return skill;
}
function contentModel(record) {
    const key=JSON.stringify(record);
    if (skillModels.has(key)) return skillModels.get(key);
    const source=ItemTemplateIndex.findStrictRequired(DataCache.skills ?? [], record.selfId);
    const definition=SkillRankIndex.findStrict(source?.levels ?? [], record.level) || {};
    const skill=new SkillModel({...utils.crushOb(source || {}),...definition,...record,
        spell:definition.spell??source?.template?.spell??record.spell,
        hitTime:record.hitTime||definition.hitTime||source?.time?.hitTime||0,
        reuse:record.reuse||definition.reuse||source?.time?.reuse||0,
        distance:record.distance??definition.distance??source?.template?.distance??0});
    skill.model.distance=skill.fetchSemantic().castRange??skill.model.distance;
    skill.coldRecord={...record,mp:skill.fetchConsumedMp(),hp:skill.fetchConsumedHp(),
        power:skill.fetchPower(),hitTime:skill.fetchHitTime(),reuse:skill.fetchReuseTime(),spell:skill.fetchSpell()};
    skillModels.set(key,skill);
    const keys=Object.keys(record), values=keys.map(name=>record[name]);
    if (values.every(primitive)) modelFields.set(skill,{keys,values});
    return skill;
}
function finiteNum(value, fallback = 0) {
    const n = Number(value);
    return Number.isFinite(n) ? n : fallback;
}
function adapter(profile) {
    if (adapters.has(profile)) return adapters.get(profile);
    const state={};
    const skills=(profile.skills||[]).map(skillModel);
    let seatedMp=null,seatedHp=null;
    const seatedMpPerMs = () => seatedMp??=restMpPerTick({classId:profile.classId,level:profile.level},{profile})/Formulas.REGEN_TICK_MS;
    const seatedHpPerMs = () => seatedHp??=coldRestRegenPerTick({classId:profile.classId,level:profile.level},{profile}).hp/Formulas.REGEN_TICK_MS;
    const normalAttackMs = ColdCombatProfile.normalAttackMs(profile);
    // The numbers BotCombatUtility's MP price reads: the cold normal
    // attack time and the rate the cold rest (resolveRest) refills MP at.
    const actor={
        // A bot's id (ColdCombatProfile): a split-kit first class fights for
        // its future second class (BotRoles.kitClassId), hot and cold.
        characterId:profile.characterId,
        // Its numbers are the profile's for its life (SoloSelfHeal lists its heals once).
        fixedProfile:true,
        fetchClassId:()=>profile.classId,fetchLevel:()=>profile.level,
        fetchPAtk:()=>profile.pAtk,fetchMAtk:()=>profile.mAtk,fetchAtkSpd:()=>profile.atkSpd,fetchCastSpd:()=>profile.castSpd,
        fetchNormalAttackMs:()=>normalAttackMs,
        fetchSeatedMpPerMs:seatedMpPerMs,
        fetchSeatedHpPerMs:seatedHpPerMs,
        fetchHp:()=>state.hp,fetchMaxHp:()=>profile.maxHp,
        fetchHealReceivedMultiplier:()=>ColdCombatProfile.statMultiplier(profile,'gainHpMul',state.time),
        fetchMp:()=>state.mp,fetchMaxMp:()=>profile.maxMp,
        fetchCharges:()=>state.charges,
        skillReadyInMs:skill=>Math.max(0,Number(state.cooldowns[skill.fetchSelfId()]||0)-state.time),
        canUseSkill:skill=>actor.skillReadyInMs(skill)<=0,
        skillset:{skills,fetchSkills:()=>skills,fetchSkill:id=>skills.find(s=>s.fetchSelfId()===id)},
        backpack:{fetchTotalWeaponKind:()=>profile.equipment?.weaponKind||'',
            fetchEquippedArmors:()=>profile.equipment?.shieldPDef>0?[{fetchKind:()=> 'Armor.Shield'}]:[]}
    };

    const nativeSet = NativeSelector.compileSkillSet(skills);
    const n = skills.length;
    const skillSelfIds = new Int32Array(n);
    const skillIsSpell = new Uint8Array(n);
    const coldRecords = new Array(n);
    for (let i = 0; i < n; i++) {
        const sk = skills[i];
        skillSelfIds[i] = Number(sk.fetchSelfId()) | 0;
        skillIsSpell[i] = sk.fetchSpell() === true ? 1 : 0;
        coldRecords[i] = sk.coldRecord;
    }
    const role = Roles.combatRoleFor(actor);
    const weaponKind = profile.equipment?.weaponKind || '';
    const weaponVulnIdx = NativeSelector.weaponVulnIdxOf(weaponKind);
    const result = {
        actor,
        state,
        profile,
        nativeSet,
        skillSelfIds,
        skillIsSpell,
        coldRecords,
        hasChargePrep: nativeSet.hasChargePrep,
        neededVulnsMask: nativeSet.neededVulnsMask(weaponVulnIdx),
        role,
        roleCode: NativeSelector.roleCodeOf(role),
        weaponMask: WeaponMask.weaponMaskFor(actor) | 0,
        weaponVulnIdx,
        usesCasterWeapon: Roles.usesCasterWeaponCombat(actor),
        normalAttackMs: Math.max(1, finiteNum(normalAttackMs, 1)),
        seatedMpPerMs,
        pAtk: finiteNum(profile.pAtk, 0),
        mAtk: finiteNum(profile.mAtk, 0),
        atkSpd: Math.max(1, finiteNum(profile.atkSpd, 0)),
        castSpd: Math.max(1, finiteNum(profile.castSpd, 0)),
        maxHp: Number(profile.maxHp),
        maxMp: finiteNum(profile.maxMp, 0),
        modeData: new Map()
    };
    adapters.set(profile, result);
    return result;
}
// mobHp: the mob's HP now (the MP price caps damage at it), else its max HP.
function select(profile, options) {
    return NativeSelector.selectCold(adapter(profile), options);
}
// Compile full-health solo priorities once per hunting profile, on the scale
// the matchup adds a target's resistance on (BotTargetMatchup.soloChannels:
// 180 x log2 of the effectiveness): 180 x log2 of the skill's priced damage
// rate at full HP and MP (BotCombatUtility.manaPrice), cast after cast:
// a skill's reuse bounds its rate, so the fight's channel is the skill the bot
// keeps casting, not a long-reuse opener. Transient planning data.
function soloAttackScores(profile, { summon = false } = {}) {
    return NativeSelector.soloAttackScoresCold(adapter(profile), summon === true);
}
// The profile as the hot actor the shared bot rules read (SoloSelfHeal), at
// the fight's HP, MP, reuse and time.
function actorFor(profile,{hp,mp,cooldowns,time,charges=0}){
    const cached=adapter(profile);Object.assign(cached.state,{hp,mp,cooldowns,time,charges});return cached.actor;
}
let fightMods = null;
function coldFightProfile(profile) {
    const cached = adapter(profile);
    if (cached.fightBundle) return cached.fightBundle;
    const m = fightMods ||= {
        Rules: invoke('GameServer/Skills/C4SkillRules'), HitRules: invoke('GameServer/Combat/HitRules'),
        NpcCombatChoice: invoke('GameServer/Npc/NpcCombatChoice'), SoloSelfHeal: invoke('GameServer/Bot/AI/SoloSelfHeal'),
        PetHealRule: invoke('GameServer/Bot/AI/PetHealRule'), PetTankRule: invoke('GameServer/Bot/AI/PetTankRule'),
        ShotStock: invoke('GameServer/Inventory/ShotStock'), WorldDataNative: invoke('GameServer/WorldDataNative')
    };
    const { Rules, HitRules, NpcCombatChoice, SoloSelfHeal, PetHealRule, PetTankRule, ShotStock, WorldDataNative } = m;
    const { VULN_INDEX, RESIST_STAT_CODE } = WorldDataNative;
    const skills = cached.actor.skillset.skills, n = skills.length, weaponKind = profile.equipment?.weaponKind || '';
    const u32 = new Uint32Array(n * 9), f64 = new Float64Array(n * 20), strs = new Array(n * 2);
    for (let i = 0; i < n; i++) {
        const sk = skills[i], rec = cached.coldRecords[i], sem = sk.fetchSemantic?.() || {}, rsem = Rules.resolveCached(rec);
        const spell = sk.fetchSpell?.() === true, stype = rsem.skillType, shotKind = ShotStock.actionShotKind(spell, rsem.ssBoost);
        const dot = HitRules.dotOf(rsem, rec.level, rec.power), isDebuff = Boolean(rsem.effect && rsem.effectType === 'debuff');
        const durMs = Number(rsem.durationMs ?? rec.buffTime) || 0;
        const isHardCtrl = isDebuff && durMs > 0 && NpcCombatChoice.category({ fetchSemantic: () => rsem }) === 'hard_control';
        const isSelfHeal = !sk.fetchPassive?.() && SoloSelfHeal.selfHeal(sem, sk.fetchTargetKind?.(), false);
        const isHotHeal = isSelfHeal && Boolean(sem.hot);
        const flags = (spell ? 1 : 0) | (stype === Rules.BLOW ? 2 : 0) | (stype === Rules.DRAIN ? 4 : 0)
            | (stype === Rules.DEATH_LINK ? 8 : 0) | (stype === Rules.FATAL ? 16 : 0) | (rsem.overHit === true ? 32 : 0)
            | (Rules.hitsArea(rsem) ? 64 : 0) | (HitRules.rollsMagicLevel(rsem, spell) ? 128 : 0)
            | (rsem.lethal?.sourceFormula === true ? 256 : 0) | (rsem.lethal && rsem.lethal.sourceFormula !== true ? 512 : 0)
            | (isHardCtrl ? 1024 : 0) | (isDebuff && dot ? 2048 : 0) | (isSelfHeal && !isHotHeal ? 4096 : 0) | (isHotHeal ? 8192 : 0)
            | (sem.skillType === Rules.HEAL_PERCENT ? 16384 : 0) | (sem.skillType === Rules.HEAL_STATIC ? 32768 : 0)
            | (Rules.shotBoostsHeal(sem.skillType) ? 65536 : 0) | (shotKind === 'soulshot' ? 131072 : 0) | (shotKind === 'spiritshot' ? 262144 : 0);
        const vulnStat = spell ? HitRules.elementVulnStat(rsem.trait) : HitRules.weaponVulnStat(weaponKind, rsem.trait, true);
        const vulnIdx = vulnStat ? (VULN_INDEX[vulnStat] || 0) : 0, resCode = RESIST_STAT_CODE[HitRules.debuffResistStat(rsem)] || 0;
        const effTrait = rsem.effectTrait || rsem.trait || '';
        const effLvlDep = rsem.levelDepend || (rsem.effect === 'paralyze' || rsem.effect === 'fear' || effTrait === 'paralyze' || effTrait === 'fear' ? 1 : 2);
        u32.set([Number(rec.selfId) >>> 0, Number(rec.level || 1) >>> 0, flags >>> 0, Math.max(0, Number(rsem.requires?.charges) || 0) >>> 0,
            Math.max(0, Number(rsem.chargeOnUse) || 0) >>> 0, Math.max(0, Number(rsem.maxCharges) || 0) >>> 0,
            (Number(rsem.requires?.condition) || 0) >>> 0, (vulnIdx | (resCode << 8)) >>> 0, dot ? Math.max(0, Number(dot.count) || 0) >>> 0 : 0], i * 9);
        f64.set([Number(rec.mp || 0), Number(rec.reuse || 0), Number(rec.hitTime || 0), Number(rec.power || 0), Number(rsem.baseCritRate) || 0,
            Number(rsem.magicLevel) || 0, Number(rsem.levelDepend) || 0, effLvlDep, rsem.baseLandRate === undefined ? 80 : (Number(rsem.baseLandRate) || 0),
            Number(rsem.magicLevel ?? rec.level) || 0, Number(rsem.lethal?.killChance) || 0, Number(rsem.lethal?.halfKillChance) || 0,
            Number(rsem.absorbPart) || 0, Number(rsem.absorbAbs) || 0, durMs, dot ? Math.max(1, Number(dot.intervalMs) || 3000) : 0,
            dot ? Math.max(0, Number(dot.damage) || 0) : 0, Number(sem.healPower ?? rec.power) || 0,
            sem.condition?.actorHpPercentAtMost !== undefined ? Number(sem.condition.actorHpPercentAtMost) : NaN,
            Math.max(1, Formulas.calcSkillHitTime(Number(sk.fetchHitTime?.()) || (spell ? 1000 : 600), spell ? cached.castSpd : cached.atkSpd, { magic: spell }))], i * 20);
        strs[i * 2] = String(rsem.effect || ''); strs[i * 2 + 1] = String(effTrait);
    }
    const nativeBotSkills = new (WorldDataNative.current().NativeColdBotSkills)(cached.nativeSet, u32, f64, strs);
    return cached.fightBundle = {
        cached, nativeBotSkills, effectSkillTraits: nativeBotSkills.effectSkillTraits(),
        modeData: NativeSelector.getModeData(cached, false, false),
        hasSummonSkills: ColdCombatProfile.summonSkills(profile).length > 0,
        hasPetHealSkills: (profile.skills || []).some(PetHealRule.isPetHeal),
        hasMusicSkills: ColdCombatProfile.partyMusicSkills(profile).length > 0,
        petTankBinds: PetTankRule.binds(profile)
    };
}
module.exports={select,DEFAULT_SELECT:select,soloAttackScores,actorFor,coldFightProfile};
