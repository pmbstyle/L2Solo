const NativeAddon = require('../../NativeAddon');

const requireSkillsAddon = NativeAddon.createRequiredLoader([
    'skillsResolveRule',
    'skillsShotBoostsHeal',
    'skillsHitsArea',
    'skillsProvokesNpc',
    'skillsSourcedMaxLevel',
    'skillsMaterializeSourcedLevel',
    'skillsNormalizeKey'
]);

const DAMAGE = 'damage';
const DAMAGE_EFFECT = 'damageEffect';
const DEATH_LINK = 'deathLink';
const FATAL = 'fatal';
const DRAIN = 'drain';
const HEAL = 'heal';
const HEAL_PERCENT = 'healPercent';
const BALANCE_LIFE = 'balanceLife';
const HEAL_HOT = 'healHot';
const HEAL_STATIC = 'healStatic';
const HOT = 'hot';
const EFFECT = 'effect';
const PASSIVE = 'passive';
const BLOW = 'blow';
const CLEANSE = 'cleanse';
const HEAL_CLEANSE = 'healCleanse';
const MANA_RECHARGE = 'manaRecharge';
const MANA_HEAL = 'manaHeal';
const MANA_HOT = 'manaHot';
const COMBAT_POINT_HEAL = 'combatPointHeal';
const COMBAT_POINT_DAMAGE = 'combatPointDamage';
const CREATE_ITEM = 'createItem';
const GIVE_SP = 'giveSp';
const RESURRECT = 'resurrect';
const RECALL = 'recall';
const SOULSHOT = 'soulshot';
const SPIRITSHOT = 'spiritshot';
const SUMMON = 'summon';
const GET_PLAYER = 'getPlayer';
const SUMMON_PET = 'summonPet';
const FEED_PET = 'feedPet';
const BEAST_FEED = 'beastFeed';
const ENCHANT_WEAPON = 'enchantWeapon';
const ENCHANT_ARMOR = 'enchantArmor';
const COSMETIC_FACE_LIFT = 'cosmeticFaceLift';
const COSMETIC_HAIR_COLOR = 'cosmeticHairColor';
const COSMETIC_HAIR_STYLE = 'cosmeticHairStyle';
const DUMMY = 'dummy';
const NOT_DONE = 'notDone';
const AGGRO_DAMAGE = 'aggroDamage';
const AGGRO_REMOVE = 'aggroRemove';
const AGGRO_REDUCE = 'aggroReduce';
const AGGRO_REDUCE_CHAR = 'aggroReduceChar';
const CANCEL = 'cancel';
const BANE = 'bane';
const CHARGE = 'charge';
const UNLOCK = 'unlock';
const SWEEP = 'sweep';
const SPOIL = 'spoil';
const SEED = 'seed';
const DRAIN_SOUL = 'drainSoul';
const SOW = 'sow';
const HARVEST = 'harvest';
const TAKE_CASTLE = 'takeCastle';
const SIEGE_FLAG = 'siegeFlag';

const statsObj = (entries = []) => {
    const out = {};
    for (const e of entries) {
        out[e.key] = e.kind === 'bool' ? e.boolVal : e.kind === 'str' ? e.strVal : e.numVal;
    }
    return out;
};

const mapTick = (t, isHot) => {
    if (!t) return null;
    const out = { count: t.count, intervalMs: t.intervalMs };
    if (isHot) {
        out.heal = t.amount ?? undefined;
        if (t.amountByLevel && t.amountByLevel.length) out.healByLevel = t.amountByLevel;
    } else {
        if (t.amount !== undefined) out.damage = t.amount;
        if (t.amountByLevel && t.amountByLevel.length) out.damageByLevel = t.amountByLevel;
    }
    return out;
};

const mapCondition = (c) => {
    if (!c) return null;
    const out = {};
    if (c.actorHpPercentAtMost !== undefined) out.actorHpPercentAtMost = c.actorHpPercentAtMost;
    if (c.actorStanding !== undefined) out.actorStanding = c.actorStanding;
    if (c.clanLeader !== undefined) out.clanLeader = c.clanLeader;
    if (c.elementalSeeds && c.elementalSeeds.length) {
        out.elementalSeeds = {};
        for (const s of c.elementalSeeds) out.elementalSeeds[s.key] = s.count;
    }
    if (c.night !== undefined) out.night = c.night;
    if (c.siegeAttacker !== undefined) out.siegeAttacker = c.siegeAttacker;
    return out;
};

const mapRequires = (r) => {
    if (!r) return null;
    const out = {};
    if (r.weaponsAllowed !== undefined) out.weaponsAllowed = r.weaponsAllowed;
    if (r.weaponKinds && r.weaponKinds.length) out.weaponKinds = r.weaponKinds;
    if (r.itemKind !== undefined) out.itemKind = r.itemKind;
    if (r.armorKind !== undefined) out.armorKind = r.armorKind;
    if (r.armorSetKind !== undefined) out.armorSetKind = r.armorSetKind;
    if (r.excludedArmorSetKinds && r.excludedArmorSetKinds.length) out.excludedArmorSetKinds = r.excludedArmorSetKinds;
    if (r.shield !== undefined) out.shield = r.shield;
    if (r.charges !== undefined) out.charges = r.charges;
    if (r.condition !== undefined) out.condition = r.condition;
    if (r.conditionValue !== undefined) out.conditionValue = r.conditionValue;
    return out;
};

const mapSelfEffect = (s) => {
    if (!s) return null;
    const out = {};
    if (s.effect !== undefined) out.effect = s.effect;
    if (s.effectType !== undefined) out.effectType = s.effectType;
    if (s.traitName !== undefined) out.trait = s.traitName;
    if (s.stackFamily !== undefined) out.stackFamily = s.stackFamily;
    if (s.stackOrder !== undefined) out.stackOrder = s.stackOrder;
    if (s.durationMs !== undefined) out.durationMs = s.durationMs;
    if (s.stats && s.stats.length) out.stats = statsObj(s.stats);
    return out;
};

function resolve(skill = {}) {
    const raw = requireSkillsAddon().skillsResolveRule(
        Number(skill.selfId) || 0,
        Number(skill.level) || 1,
        String(skill.name || ''),
        Number(skill.power) || 0,
        Number(skill.buff) || 0,
        skill.spell === true,
        Number(skill.distance) || 0
    );
    let lethal = null;
    if (raw.hasLethalFalse) lethal = false;
    else if (raw.lethal) {
        lethal = raw.lethal.kind === 'sourceFormula' ? { sourceFormula: true } : { halfKillChance: raw.lethal.halfKillChance };
    }
    return {
        skillType: raw.skillType,
        target: raw.target,
        sourceTarget: raw.sourceTarget ?? null,
        radius: raw.radius,
        effect: raw.hasEffectNull ? null : (raw.effect ?? undefined),
        effectType: raw.hasEffectTypeNull ? null : (raw.effectType ?? undefined),
        effectTargetKind: raw.effectTargetKind ?? null,
        selfEffect: mapSelfEffect(raw.selfEffect),
        trait: raw.traitName,
        isMagic: raw.isMagic,
        effectTrait: raw.effectTrait ?? null,
        ssBoost: raw.ssBoost,
        baseLandRate: raw.baseLandRate,
        baseCritRate: raw.baseCritRate ?? null,
        levelDepend: raw.levelDepend,
        magicLevel: raw.magicLevel ?? null,
        blowChance: raw.blowChance,
        healPower: raw.healPower ?? null,
        manaPower: raw.manaPower ?? null,
        manaHealPercent: raw.manaHealPercent ?? null,
        cpDamagePercent: raw.cpDamagePercent ?? null,
        absorbPart: raw.absorbPart,
        absorbAbs: raw.absorbAbs,
        dot: mapTick(raw.dot, false),
        manaDot: mapTick(raw.manaDot, false),
        manaHot: mapTick(raw.manaHot, true),
        hot: mapTick(raw.hot, true),
        cleanse: (raw.cleanse || []).map((c) => {
            const entry = { maxLevel: c.maxLevel };
            if (c.category !== undefined) entry.category = c.category;
            if (c.skillId !== undefined) entry.skillId = c.skillId;
            if (c.maxLevelByLevel !== undefined) entry.maxLevelByLevel = c.maxLevelByLevel;
            return entry;
        }),
        lethal,
        condition: mapCondition(raw.condition),
        requires: mapRequires(raw.requires),
        maxCharges: raw.maxCharges ?? null,
        chargeOnUse: raw.chargeOnUse ?? null,
        aggroPoints: raw.aggroPoints,
        overHit: raw.overHit,
        unlockDoorChance: raw.unlockDoorChance ?? null,
        castRange: raw.castRange ?? null,
        effectRange: raw.effectRange ?? null,
        staticReuse: raw.staticReuse,
        staticHitTime: raw.staticHitTime,
        hitTime: raw.hitTime ?? null,
        coolTime: raw.coolTime ?? null,
        reuseTime: raw.reuseTime ?? null,
        durationMs: raw.durationMs ?? null,
        power: raw.power ?? null,
        mpConsume: raw.mpConsume ?? null,
        hpConsume: raw.hpConsume ?? null,
        mpInitialConsume: raw.mpInitialConsume ?? null,
        toggleMpConsume: raw.toggleMpConsume ?? null,
        toggleHpConsume: raw.toggleHpConsume ?? null,
        toggleIntervalMs: raw.toggleIntervalMs ?? null,
        toggleMpPerLevel: raw.toggleMpPerLevel,
        stopAtFullHp: raw.stopAtFullHp,
        itemConsumeId: raw.itemConsumeId ?? null,
        itemConsumeCount: raw.itemConsumeCount ?? null,
        createItemId: raw.createItemId ?? null,
        createItemCount: raw.createItemCount ?? null,
        seedDurationMs: raw.seedDurationMs ?? null,
        npcId: raw.npcId ?? null,
        teleportWhereType: raw.teleportWhereType ?? null,
        blessedSpiritshot: raw.blessedSpiritshot,
        element: raw.element ?? null,
        multiplier: raw.multiplier ?? null,
        isPotion: raw.isPotion,
        feed: raw.feed ?? null,
        cosmeticValue: raw.cosmeticValue ?? null,
        operateType: raw.operateType ?? null,
        negateStats: raw.negateStats ?? null,
        negateId: raw.negateId ?? null,
        negatePower: raw.negatePower ?? null,
        notUsedInC4: raw.notUsedInC4,
        dispellable: raw.dispellable,
        nextActionAttack: raw.nextActionAttack,
        isDance: raw.isDance,
        nextDanceCost: raw.nextDanceCost,
        turnBack: raw.turnBack,
        removeTarget: raw.removeTarget,
        spoilOnHit: raw.spoilOnHit,
        maxLevel: raw.maxLevel ?? null,
        mobOnly: raw.mobOnly,
        confusionMobOnly: raw.confusionMobOnly,
        undeadOnly: raw.undeadOnly,
        maxCancelled: raw.maxCancelled,
        stackFamily: raw.stackFamily ?? null,
        stackOrder: raw.stackOrder ?? null,
        baneStackFamilies: raw.baneStackFamilies ?? null,
        stats: statsObj(raw.stats),
        conditionalStats: (raw.conditionalStats || []).map((c) => {
            const cond = {};
            if (c.condition.actorHpPercentAtMost !== undefined) cond.actorHpPercentAtMost = c.condition.actorHpPercentAtMost;
            if (c.condition.moving !== undefined) cond.moving = c.condition.moving;
            if (c.condition.seated !== undefined) cond.seated = c.condition.seated;
            if (c.condition.walking !== undefined) cond.walking = c.condition.walking;
            let req = null;
            if (c.requires) {
                req = {};
                if (c.requires.armorKind !== undefined) req.armorKind = c.requires.armorKind;
                if (c.requires.armorKinds && c.requires.armorKinds.length) req.armorKinds = c.requires.armorKinds;
                if (c.requires.excludedArmorKinds && c.requires.excludedArmorKinds.length) req.excludedArmorKinds = c.requires.excludedArmorKinds;
            }
            return { condition: cond, requires: req, stats: statsObj(c.stats) };
        }),
        situationalStats: (raw.situationalStats || []).map((st) => ({
            position: st.position,
            requires: st.weaponKinds && st.weaponKinds.length ? { weaponKinds: st.weaponKinds } : null,
            stats: statsObj(st.stats)
        }))
    };
}

const RESOLVED_LIMIT = 20000;
const resolved = new Map();
const resolvedByField = new Map();
let resolvedFields = 0;

function shotBoostsHeal(skillType) {
    return requireSkillsAddon().skillsShotBoostsHeal(String(skillType || ''));
}

function hitsArea(semantic = {}) {
    return requireSkillsAddon().skillsHitsArea(semantic?.sourceTarget == null ? undefined : String(semantic.sourceTarget));
}

function provokesNpc(semantic) {
    return requireSkillsAddon().skillsProvokesNpc(
        String(semantic?.target || ''),
        semantic?.sourceTarget == null ? undefined : String(semantic.sourceTarget),
        String(semantic?.skillType || '')
    );
}

function resolveCached(skill = {}) {
    const { selfId, level, name, power, buff, distance } = skill, spell = skill.spell === true;
    const entries = resolvedByField.get(selfId)?.get(level);
    if (entries) {
        for (const entry of entries) {
            if (entry.name === name && entry.power === power && entry.buff === buff && entry.spell === spell
                && entry.distance === distance) return entry.semantic;
        }
    }
    const semantic = resolveKeyed(skill, `${selfId}|${level}|${name}|${power}|${buff}|${spell}|${distance}`);
    if (resolvedFields >= RESOLVED_LIMIT) {
        resolvedByField.clear();
        resolvedFields = 0;
        require('../Bot/Economy/EconomyDiagnostics').count('skill_rules', 'field_index', 'clear');
    }
    let levels = resolvedByField.get(selfId);
    if (!levels) resolvedByField.set(selfId, levels = new Map());
    let list = levels.get(level);
    if (!list) levels.set(level, list = []);
    list.push({ name, power, buff, spell, distance, semantic });
    resolvedFields += 1;
    return semantic;
}

function resolveKeyed(skill, key) {
    let semantic = resolved.get(key);
    if (!semantic) {
        if (resolved.size >= RESOLVED_LIMIT) {
            resolved.clear();
            resolvedByField.clear();
            resolvedFields = 0;
            require('../Bot/Economy/EconomyDiagnostics').count('skill_rules', 'cache', 'clear');
        }
        resolved.set(key, semantic = module.exports.resolve(skill));
    }
    return semantic;
}

function sourcedMaxLevel(skillId) {
    return requireSkillsAddon().skillsSourcedMaxLevel(Number(skillId) || 0);
}

function materializeSourcedLevel(skillId, entry, level) {
    const p = requireSkillsAddon().skillsMaterializeSourcedLevel(Number(skillId) || 0, Number(level) || 1);
    return {
        ...entry,
        level,
        ...(p.power !== undefined ? { power: p.power } : {}),
        ...(p.mp !== undefined ? { mp: p.mp } : {}),
        ...(p.hp !== undefined ? { hp: p.hp } : {})
    };
}

function expandSourcedLevels(skills = []) {
    return skills.map((skill) => {
        const maxLevel = sourcedMaxLevel(skill.selfId);
        if (maxLevel <= 0 || !Array.isArray(skill.levels) || skill.levels.length === 0) return skill;

        const levels = [...skill.levels].sort((a, b) => Number(a.level) - Number(b.level));
        const defined = new Set(levels.map((entry) => Number(entry.level)));
        let previous = levels[0];
        for (let level = 1; level <= maxLevel; level++) {
            const exact = levels.find((entry) => Number(entry.level) === level);
            if (exact) {
                previous = exact;
                continue;
            }
            if (!defined.has(level) && previous) {
                const expanded = materializeSourcedLevel(skill.selfId, previous, level);
                levels.push(expanded);
                defined.add(level);
                previous = expanded;
            }
        }
        levels.sort((a, b) => Number(a.level) - Number(b.level));
        return { ...skill, levels };
    });
}

function normalizeKey(name) {
    return requireSkillsAddon().skillsNormalizeKey(String(name || ''));
}

module.exports = {
    DAMAGE, DAMAGE_EFFECT, DEATH_LINK, FATAL, DRAIN, HEAL, HEAL_PERCENT, BALANCE_LIFE,
    HEAL_HOT, HEAL_STATIC, HOT, EFFECT, PASSIVE, BLOW, CLEANSE, HEAL_CLEANSE, MANA_RECHARGE,
    MANA_HEAL, MANA_HOT, COMBAT_POINT_HEAL, COMBAT_POINT_DAMAGE, CREATE_ITEM, GIVE_SP,
    RESURRECT, RECALL, SOULSHOT, SPIRITSHOT, SUMMON, GET_PLAYER, SUMMON_PET, FEED_PET,
    BEAST_FEED, ENCHANT_WEAPON, ENCHANT_ARMOR, COSMETIC_FACE_LIFT, COSMETIC_HAIR_COLOR,
    COSMETIC_HAIR_STYLE, DUMMY, NOT_DONE, AGGRO_DAMAGE, AGGRO_REMOVE, AGGRO_REDUCE,
    AGGRO_REDUCE_CHAR, CANCEL, BANE, CHARGE, UNLOCK, SWEEP, SPOIL, SEED, DRAIN_SOUL,
    SOW, HARVEST, TAKE_CASTLE, SIEGE_FLAG,
    resolve, resolveCached, shotBoostsHeal, hitsArea, provokesNpc, sourcedMaxLevel, expandSourcedLevels,
    normalizeKey
};
