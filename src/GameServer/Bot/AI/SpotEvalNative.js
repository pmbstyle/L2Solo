'use strict';

// Worker-safe thin facade over the Rust `l2-spot-eval-core` spot evaluator.
// Zero Database / World / BotManager / Network / Global dependencies.

const NativeAddon = require('../../../NativeAddon');

const SHOT_NONE = 0;
const SHOT_PLAIN = 1;
const SHOT_BLESSED = 2;

const REQUIRED_EXPORTS = Object.freeze([
    'NativeSpotEvalEngine'
]);

const loadAddon = NativeAddon.createRequiredLoader(REQUIRED_EXPORTS);

function finiteOr(value, fallback) {
    const num = Number(value);
    return Number.isFinite(num) ? num : fallback;
}

function writeView(buf, offset, view = {}) {
    buf[offset] = Number(view.pAtk) || 0;
    buf[offset + 1] = Number(view.pAtkRnd) || 0;
    buf[offset + 2] = Number(view.mAtk) || 0;
    buf[offset + 3] = Number(view.critRate) || 0;
    buf[offset + 4] = finiteOr(view.critDamageMul, 1);
    buf[offset + 5] = Number(view.critDamageAdd) || 0;
    buf[offset + 6] = Number(view.mCritRate) || 0;
    buf[offset + 7] = Number(view.pDef) || 1;
    buf[offset + 8] = Number(view.mDef) || 1;
    buf[offset + 9] = Number(view.shieldPDef) || 0;
    buf[offset + 10] = Number(view.shieldRate) || 0;
    buf[offset + 11] = Number(view.dex) || 0;
}

function packBotSpec(bot = {}) {
    const out = new Float64Array(47);
    writeView(out, 0, bot.attacker || bot);
    writeView(out, 12, bot.defender || bot);
    out[24] = Number(bot.level) || 1;
    out[25] = Number(bot.maxHp) || 1;
    out[26] = Number(bot.maxMp) || 0;
    out[27] = Number(bot.accuracy) || 0;
    out[28] = Number(bot.evasion) || 0;
    out[29] = Number(bot.normalSwingMs) || 1000;
    out[30] = Number(bot.normalMpPerSwing) || 0;
    out[31] = Number(bot.hpRegenStandPerS) || 0;
    out[32] = Number(bot.mpRegenStandPerS) || 0;
    out[33] = Number(bot.hpRegenSitPerS) || 0;
    out[34] = Number(bot.mpRegenSitPerS) || 0;
    const shotMode = bot.shotMode === 2 ? 2 : bot.shotMode ? 1 : 0;
    const hasExplicitShots = bot.useSoulshot !== undefined
        || bot.useSpiritshot !== undefined
        || bot.useBlessed !== undefined;
    out[35] = (bot.sitsForMana ? 1 : 0)
        | (bot.isBow ? 2 : 0)
        | (bot.isMage ? 4 : 0)
        | (shotMode << 3)
        | (hasExplicitShots ? 32 : 0)
        | (bot.useSoulshot ? 64 : 0)
        | (bot.useSpiritshot ? 128 : 0)
        | (bot.useBlessed ? 256 : 0);
    out[36] = Number(bot.shotsPerHit) || 0;
    out[37] = Number(bot.weaponVulnIdx) || 0;
    out[38] = Number(bot.reflectDam) || 0;
    out[39] = finiteOr(bot.undeadDamageMul, 1);
    out[40] = Number(bot.potionHeal) || 0;
    out[41] = finiteOr(bot.potionThresholdRatio, 0.55);
    out[42] = Number(bot.potionCooldownS) || 15;
    out[43] = Number(bot.buffMpPerHour) || 0;
    out[44] = Number(bot.buffTimeSPerHour) || 0;
    out[45] = finiteOr(bot.reach, 40);
    out[46] = Number(bot.absorbDam) || 0;
    return out;
}

function packSkills(skills = []) {
    if (!Array.isArray(skills) || skills.length === 0) return new Float64Array(0);
    const out = new Float64Array(skills.length * 12);
    for (let i = 0; i < skills.length; i++) {
        const s = skills[i] || {};
        const o = i * 12;
        out[o] = (s.magic ? 1 : 0)
            | (s.blow ? 2 : 0)
            | (s.area ? 4 : 0)
            | (s.undeadOnly ? 8 : 0)
            | (s.rollsMagicLevel ? 16 : 0);
        out[o + 1] = Number(s.vulnIdx) || 0;
        out[o + 2] = Number(s.power) || 0;
        out[o + 3] = Number(s.mpCost) || 0;
        out[o + 4] = Number(s.castMs) || 1000;
        out[o + 5] = Number(s.reuseMs) || 0;
        out[o + 6] = Number(s.skillCritRate) || 0;
        out[o + 7] = finiteOr(s.blowLandChance, 1);
        out[o + 8] = Number(s.magicLevel) || 0;
        out[o + 9] = Number(s.levelDepend) || 0;
        out[o + 10] = Number(s.drainRatio) || 0;
        out[o + 11] = Number(s.shotsPerCast) || 0;
    }
    return out;
}

function packPetSpec(pet) {
    if (!pet) return new Float64Array(0);
    const out = new Float64Array(33);
    writeView(out, 0, pet.attacker || pet);
    writeView(out, 12, pet.defender || pet);
    out[24] = Number(pet.maxHp) || 0;
    out[25] = Number(pet.accuracy) || 0;
    out[26] = Number(pet.evasion) || 0;
    out[27] = Number(pet.swingMs) || 1000;
    out[28] = Number(pet.healAmount) || 0;
    out[29] = Number(pet.healMp) || 0;
    out[30] = Number(pet.healCastMs) || 1500;
    out[31] = Number(pet.healReuseMs) || 3000;
    out[32] = pet.tanksPull ? 1 : 0;
    return out;
}

function packMobSpec(mob = {}) {
    const out = new Float64Array(53);
    writeView(out, 0, mob.attacker || mob);
    writeView(out, 12, mob.defender || mob);
    const vuln = Array.isArray(mob.vuln) ? mob.vuln : [];
    for (let i = 0; i < 9; i++) {
        out[24 + i] = finiteOr(vuln[i], 1);
    }
    out[33] = Number(mob.npcId) || 0;
    out[34] = Number(mob.level) || 1;
    out[35] = Number(mob.maxHp) || 0;
    out[36] = Number(mob.accuracy) || 0;
    out[37] = Number(mob.evasion) || 0;
    out[38] = Number(mob.meleeMs) || 1400;
    out[39] = (mob.isBow ? 1 : 0) | (mob.undead ? 2 : 0) | (mob.meleeOnly ? 4 : 0);
    out[40] = Number(mob.spellShare) || 0;
    out[41] = Number(mob.spellPower) || 0;
    out[42] = Number(mob.spellCastMs) || 2000;
    out[43] = Number(mob.spellMagicLevel) || Number(mob.level) || 1;
    out[44] = Number(mob.spellLevelDepend) || 0;
    out[45] = Number(mob.exp) || 0;
    out[46] = Number(mob.sp) || 0;
    out[47] = Number(mob.adenaAvg) || 0;
    out[48] = Number(mob.lootAvg) || 0;
    out[49] = Number(mob.spawnCapKph) || 0;
    out[50] = finiteOr(mob.pullSize, 1);
    out[51] = finiteOr(mob.atkRadius, 40);
    out[52] = Number(mob.runSpd) || 0;
    return out;
}

function packDropStreams(streams = []) {
    if (!Array.isArray(streams) || streams.length === 0) return new Float64Array(0);
    const out = new Float64Array(streams.length * 3);
    for (let i = 0; i < streams.length; i++) {
        const s = streams[i] || {};
        const o = i * 3;
        out[o] = Number(s.chancePerKill) || 0;
        out[o + 1] = s.stackable === false ? 0 : 1;
        out[o + 2] = s.isSpoil ? 1 : 0;
    }
    return out;
}

function decodeFightResult(arr) {
    return {
        kph: arr[0],
        busyShare: arr[1],
        deathsPerHour: arr[2],
        fightS: arr[3],
        restS: arr[4],
        takenPerKill: arr[5],
        spellTakenPerKill: arr[6],
        hpLostPerKill: arr[7],
        mpLostPerKill: arr[8],
        shotsPerKill: arr[9],
        potionsPerKill: arr[10],
        expPerHour: arr[11],
        spPerHour: arr[12],
        adenaPerHour: arr[13],
        lootPerHour: arr[14],
        survived: arr[15] !== 0
    };
}

function decodeSpotRow(arr) {
    return {
        kph: arr[0],
        deathsPerHour: arr[1],
        expPerHour: arr[2],
        spPerHour: arr[3],
        adenaPerHour: arr[4],
        lootPerHour: arr[5],
        shotsPerHour: arr[6],
        potionsPerHour: arr[7],
        stacksPerHour: arr[8],
        busyShare: arr[9],
        fightSPerKill: arr[10],
        restSPerKill: arr[11],
        takenPerKill: arr[12],
        spellTakenPerKill: arr[13]
    };
}

function createSpotEvalEngine(maxCacheEntries = 32768) {
    const Addon = loadAddon();
    return new Addon.NativeSpotEvalEngine(maxCacheEntries);
}

module.exports = {
    SHOT_NONE,
    SHOT_PLAIN,
    SHOT_BLESSED,
    createSpotEvalEngine,
    packBotSpec,
    packSkills,
    packPetSpec,
    packMobSpec,
    packDropStreams,
    decodeFightResult,
    decodeSpotRow
};
