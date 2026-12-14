'use strict';

// Worker-safe thin facade over the Rust `l2-c4-rules-core` / `l2-c4-rules-verified` crates.
// Zero Database / World / BotManager / Network dependencies.

const NativeAddon = require('../NativeAddon');

const STAT_STR = 0;
const STAT_DEX = 1;
const STAT_CON = 2;
const STAT_INT = 3;
const STAT_WIT = 4;
const STAT_MEN = 5;
const STAT_NONE = 255;

const WEAPON_KIND_IDS = Object.freeze({
    'weapon.sword': 1,
    'weapon.blunt': 2,
    'weapon.knife': 3,
    'weapon.bow': 4,
    'weapon.greatsword': 5,
    'weapon.dual': 6,
    'weapon.fist': 7,
    'weapon.dualfist': 8,
    'weapon.pole': 9,
    'weapon.etc': 10
});

const GRADE_IDS = Object.freeze({
    NONE: 0,
    D: 1,
    C: 2,
    B: 3,
    A: 4,
    S: 5
});

const DEBUFF_STAT_BY_TOKEN = Object.freeze({
    shock: STAT_CON,
    stun: STAT_CON,
    bleed: STAT_CON,
    poison: STAT_MEN,
    mental: STAT_MEN,
    derangement: STAT_MEN,
    silence: STAT_MEN,
    mute: STAT_MEN,
    fear: STAT_MEN,
    cancel: STAT_MEN,
    warrior_bane: STAT_MEN,
    mage_bane: STAT_MEN,
    curse: STAT_MEN,
    sleep: STAT_WIT,
    hold: STAT_WIT,
    root: STAT_WIT,
    paralyze: STAT_WIT,
    petrify: STAT_WIT
});

const RESIST_STAT_IDS = Object.freeze({
    CON: STAT_CON,
    MEN: STAT_MEN,
    WIT: STAT_WIT
});

const REQUIRED_EXPORTS = Object.freeze([
    'c4BaseStatMod',
    'c4ClampCritRate',
    'c4ClampPatkSpd',
    'c4ClampCastSpd',
    'c4ClampRunSpd',
    'c4IsMagicWeapon',
    'c4EnchantStatBonus',
    'c4DefaultWeaponEnchantChance',
    'c4DeathExpLossBps',
    'c4CalcResurrectRestorePct',
    'c4CalcSkillEffectSuccessRate',
    'c4MagicResistOutcome',
    'c4WeightPenaltyGrade',
    'c4ServitorExpPenaltyPct',
    'c4HennaSlots',
    'c4HennaCancelFee',
    'c4RaidCurseApplies',
    'c4NpcBuyPrice'
]);

const loadAddon = NativeAddon.createRequiredLoader(REQUIRED_EXPORTS);
const effectParamsBuf = new Float64Array(8);

function weaponKindId(kind) {
    const key = String(kind || '').trim().toLowerCase();
    return WEAPON_KIND_IDS[key] ?? (key.includes('bow') ? 4 : 0);
}

function gradeId(rank) {
    const key = String(rank || 'NONE').trim().toUpperCase();
    return GRADE_IDS[key] ?? 0;
}

function itemSelfId(item) {
    const raw = Number(item?.fetchSelfId?.() ?? item?.model?.selfId ?? item?.selfId ?? 0);
    return Number.isFinite(raw) && raw > 0 ? Math.trunc(raw) : 0;
}

function itemSlot(item) {
    const raw = Number(item?.fetchSlot?.() ?? item?.model?.slot ?? item?.etc?.slot ?? item?.slot ?? 0);
    return Number.isFinite(raw) && raw > 0 ? Math.trunc(raw) : 0;
}

function itemPAtk(item) {
    return Number(item?.fetchPAtk?.() ?? item?.model?.pAtk ?? item?.stats?.pAtk ?? item?.pAtk ?? 0) || 0;
}

function itemMAtk(item) {
    return Number(item?.fetchMAtk?.() ?? item?.model?.mAtk ?? item?.stats?.mAtk ?? item?.mAtk ?? 0) || 0;
}

function itemKind(item) {
    return String(item?.fetchKind?.() ?? item?.model?.kind ?? item?.template?.kind ?? item?.kind ?? '');
}

function itemRank(item) {
    return String(item?.fetchRank?.() ?? item?.model?.rank ?? item?.etc?.rank ?? item?.rank ?? 'NONE');
}

function baseStatMod(statKind, value) {
    const num = Number(value);
    return loadAddon().c4BaseStatMod(statKind, Number.isFinite(num) ? num : 1);
}

function clampCritRate(value) {
    return loadAddon().c4ClampCritRate(Number(value));
}

function clampPatkSpd(value) {
    return loadAddon().c4ClampPatkSpd(Number(value));
}

function clampCastSpd(value) {
    return loadAddon().c4ClampCastSpd(Number(value));
}

function clampRunSpd(value) {
    return loadAddon().c4ClampRunSpd(Number(value));
}

function isMagicWeapon(item) {
    if (!item) return false;
    if (item.isMagicWeapon === true || item.model?.isMagicWeapon === true || item.template?.isMagicWeapon === true) {
        return true;
    }
    if (item.isMagicWeapon === false || item.model?.isMagicWeapon === false || item.template?.isMagicWeapon === false) {
        return false;
    }
    return loadAddon().c4IsMagicWeapon(
        itemSelfId(item),
        weaponKindId(itemKind(item)),
        itemPAtk(item),
        itemMAtk(item)
    );
}

function enchantStatBonus(item, category, stat, level) {
    const isWeapon = category === 'weapon';
    if (!isWeapon && stat !== 'pDef' && stat !== 'mDef') return 0;
    if (isWeapon && stat !== 'pAtk' && stat !== 'mAtk') return 0;
    return loadAddon().c4EnchantStatBonus(
        isWeapon,
        stat === 'pAtk',
        itemSelfId(item),
        weaponKindId(itemKind(item)),
        itemSlot(item),
        gradeId(itemRank(item)),
        Math.trunc(Number(level) || 0),
        itemPAtk(item),
        itemMAtk(item)
    );
}

function defaultWeaponEnchantChance(isMagic) {
    return loadAddon().c4DefaultWeaponEnchantChance(isMagic === true);
}

function deathExpLossBps(level, quarterPenalty = false) {
    const lv = Math.max(1, Math.trunc(Number(level) || 1));
    return loadAddon().c4DeathExpLossBps(lv, quarterPenalty === true);
}

function calcResurrectRestorePct(basePower, casterWit) {
    return loadAddon().c4CalcResurrectRestorePct(
        Number(basePower) || 0,
        Math.round(Number(casterWit) || 20)
    );
}

function debuffResistStatName(trait, effect) {
    const t = String(trait || '').trim().toLowerCase();
    const e = String(effect || '').trim().toLowerCase();
    const id = DEBUFF_STAT_BY_TOKEN[t] ?? DEBUFF_STAT_BY_TOKEN[e] ?? STAT_NONE;
    return id === STAT_CON ? 'CON' : id === STAT_MEN ? 'MEN' : id === STAT_WIT ? 'WIT' : null;
}

function resolveResistStatId(resistStat) {
    if (typeof resistStat === 'number') return resistStat;
    if (!resistStat) return STAT_NONE;
    return RESIST_STAT_IDS[String(resistStat).toUpperCase()] ?? STAT_NONE;
}

function calcSkillEffectSuccessRate({
    baseChance = 80,
    magic = false,
    mAtk = 0,
    mDef = 1,
    soulshot = false,
    spiritshot = false,
    blessedSpiritshot = false,
    attackerLevel = 1,
    targetLevel = 1,
    magicLevel = 0,
    levelDepend = 0,
    resistModifier = 1,
    resistStat = null,
    targetBaseStat = 20
} = {}) {
    effectParamsBuf[0] = Number(baseChance) || 0;
    effectParamsBuf[1] = Number(mAtk) || 0;
    effectParamsBuf[2] = Number(mDef) || 1;
    effectParamsBuf[3] = Number(attackerLevel) || 1;
    effectParamsBuf[4] = Number(targetLevel) || 1;
    effectParamsBuf[5] = Number(magicLevel) || 0;
    effectParamsBuf[6] = Number(levelDepend) || 0;
    effectParamsBuf[7] = Number(resistModifier);
    const flags = (magic ? 1 : 0) | (soulshot ? 2 : 0) | (spiritshot ? 4 : 0) | (blessedSpiritshot ? 8 : 0);
    const statId = resolveResistStatId(resistStat);
    const baseVal = Number.isFinite(Number(targetBaseStat)) ? Math.round(Number(targetBaseStat)) : 20;
    return loadAddon().c4CalcSkillEffectSuccessRate(effectParamsBuf, flags, statId, baseVal);
}

function magicResistOutcome(attackerLevel, targetLevel, magicLevel, levelDepend, roll1, roll2) {
    const code = loadAddon().c4MagicResistOutcome(
        Number(attackerLevel) || 1,
        Number(targetLevel) || 1,
        Number(magicLevel) || 0,
        Number(levelDepend) || 0,
        Number(roll1),
        Number(roll2)
    );
    return code === 0 ? 'full' : code === 1 ? 'half' : 'resisted';
}

function weightPenaltyGrade(load, maxLoad) {
    return loadAddon().c4WeightPenaltyGrade(Number(load) || 0, Number(maxLoad) || 0);
}

function servitorExpPenaltyPct(skillId) {
    const id = Math.trunc(Number(skillId) || 0);
    return id > 0 ? loadAddon().c4ServitorExpPenaltyPct(id) : 0;
}

function hennaSlots(lineageLen) {
    const len = Math.max(0, Math.trunc(Number(lineageLen) || 0));
    return loadAddon().c4HennaSlots(len);
}

function hennaCancelFee(wearFee) {
    return loadAddon().c4HennaCancelFee(Number(wearFee) || 0);
}

function raidCurseApplies(attackerLevel, bossLevel) {
    return loadAddon().c4RaidCurseApplies(
        Math.trunc(Number(attackerLevel) || 0),
        Math.trunc(Number(bossLevel) || 0)
    );
}

function npcBuyPrice(basePrice) {
    return loadAddon().c4NpcBuyPrice(Number(basePrice) || 0);
}

module.exports = {
    STAT_STR,
    STAT_DEX,
    STAT_CON,
    STAT_INT,
    STAT_WIT,
    STAT_MEN,
    STAT_NONE,
    baseStatMod,
    clampCritRate,
    clampPatkSpd,
    clampCastSpd,
    clampRunSpd,
    isMagicWeapon,
    enchantStatBonus,
    defaultWeaponEnchantChance,
    deathExpLossBps,
    calcResurrectRestorePct,
    debuffResistStatName,
    calcSkillEffectSuccessRate,
    magicResistOutcome,
    weightPenaltyGrade,
    servitorExpPenaltyPct,
    hennaSlots,
    hennaCancelFee,
    raidCurseApplies,
    npcBuyPrice
};
