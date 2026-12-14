'use strict';

// Cold kill reward batching backed by Rust `l2-cold-world-core` (`rollColdKills`).
const ProgressionRates = invoke('GameServer/ProgressionRates');
const Drops = invoke('GameServer/Bot/Population/BackgroundDropResolver');
const ColdCombatProfile = invoke('GameServer/Bot/Population/ColdCombatProfile');
const C4SkillRules = invoke('GameServer/Skills/C4SkillRules');
const Formulas = invoke('GameServer/Formulas');
const WorldDataNative = invoke('GameServer/WorldDataNative');

const SPOIL_SKILL_ID = 254;
const spotMetaBuf = new Float64Array(5);
const spoilerBuf = new Float64Array(2);

function spoilerFor(state, profile) {
    const skillLevel = Number((profile?.skills || []).find(s => Number(s.selfId) === SPOIL_SKILL_ID)?.level || 0);
    return skillLevel > 0 ? { level: Number(state.level || 1), skillLevel } : null;
}

function roll({ spot, kills, killerLevel, rng, spoiler = null, dropOwners = 0 }) {
    if (!Drops._isUnpatched()) {
        const Overhit = invoke('GameServer/Progression/OverhitReward'), MobExp = invoke('GameServer/Progression/MobExperience');
        const progression = kills.map(k => {
            const b = Drops.progressionForFight({ spot, npcSelfId: k.npcSelfId, rng });
            const p = MobExp.rewards(b.exp, b.sp, killerLevel, Drops.npcLevel(spot, k.npcSelfId));
            const oh = Overhit.resolveContext(k.overhitContext, p.exp);
            return { exp: oh.adjustedExp, sp: p.sp, overhit: oh };
        });
        const rolls = kills.map(k => Drops.rollRewardsForFight({ spot, killerLevel, npcSelfId: k.npcSelfId, rng }));
        const rates = ProgressionRates.profile();
        const adena = rolls.reduce((s, r) => s + (r === null
            ? Math.round((Math.floor(rng() * (spot.rewards.adenaMax - spot.rewards.adenaMin + 1)) + spot.rewards.adenaMin) * rates.adena)
            : r.adena), 0);
        const loot = kills.map((k, i) => {
            const drops = rolls[i]?.items || [];
            const owner = drops.length && dropOwners > 0 ? Math.min(dropOwners - 1, Math.floor(rng() * dropOwners)) : 0;
            const spoiled = spoiler !== null && Formulas.calcSpoilSuccess({
                skillId: SPOIL_SKILL_ID, skillLevel: spoiler.skillLevel, attackerLevel: spoiler.level,
                targetLevel: Drops.npcLevel(spot, k.npcSelfId)
            }, rng);
            return { drops, owner, spoil: spoiled ? Drops.rollSpoilForFight({ spot, killerLevel, npcSelfId: k.npcSelfId, rng }) : [] };
        });
        return { progression, adena, loot };
    }
    const ws = WorldDataNative.current(), packed = Drops._packSpot(spot), n = kills.length;
    const killNpcIds = new Uint32Array(n), killOverhit = new Float64Array(n * 3);
    for (let i = 0; i < n; i++) {
        const k = kills[i] || {}, oh = k.overhitContext, o = i * 3;
        killNpcIds[i] = Drops._toPosU32(k.npcSelfId);
        if (oh?.overHitEligible) { killOverhit[o] = 1; killOverhit[o + 1] = Number(oh.overhitDamage) || 0; killOverhit[o + 2] = Number(oh.targetMaxHp) || 0; }
    }
    Drops._ensureSpotColdNpcs(ws, packed, killNpcIds);
    spotMetaBuf[0] = Number(spot?.avgLevel || 0); spotMetaBuf[1] = Number(spot?.rewards?.exp || 0);
    spotMetaBuf[2] = Number(spot?.rewards?.sp || 0); spotMetaBuf[3] = Number(spot?.rewards?.adenaMin || 0);
    spotMetaBuf[4] = Number(spot?.rewards?.adenaMax || 0);
    let spArg = null;
    if (spoiler !== null) {
        spoilerBuf[0] = Number(spoiler.level) || 1;
        spoilerBuf[1] = Number(C4SkillRules.resolveCached({ selfId: SPOIL_SKILL_ID, level: Number(spoiler.skillLevel) || 1 })?.magicLevel) || 0;
        spArg = spoilerBuf;
    }
    return ws.coldWorld.rollColdKills(spotMetaBuf, packed.ids, packed.counts, packed.names, killNpcIds, killOverhit,
        Number(killerLevel || 0), Drops._packRates(), spArg, Math.max(0, Number(dropOwners) || 0) >>> 0, Drops._customRng(rng));
}

function scaledProgression({ exp, sp }, { rates, profile, timestamp }) {
    return {
        exp: Math.round(exp * rates.exp * ColdCombatProfile.statMultiplier(profile, 'expMul', timestamp)),
        sp: Math.round(sp * rates.sp)
    };
}

module.exports = { roll, scaledProgression, spoilerFor };
