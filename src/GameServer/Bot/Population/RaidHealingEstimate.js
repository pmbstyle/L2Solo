'use strict';

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPopRaidHealEfficiency', 'botPopRaidHealCapacity'
])();
const Rules = invoke('GameServer/Skills/C4SkillRules');
const Capabilities = require('../../Clan/ClanCandidateCapabilities');
const Combat = invoke('GameServer/Bot/Population/ColdCombatProfile');

function packSpell(skill, maxHp, s) {
    return {
        selfId: String(skill.selfId), mp: Number(skill.mp),
        isHot: Boolean(s.skillType === Rules.HOT), isHealPercent: Boolean(s.skillType === Rules.HEAL_PERCENT),
        power: Number(s.healPower ?? skill.power), maxHp: Number(maxHp), hasHot: Boolean(s.hot),
        hotHeal: Number(s.hot?.heal || 0), hotCount: Number(s.hot?.count || 0), hotIntervalMs: Number(s.hot?.intervalMs || 0),
        stackFamily: s.stackFamily ? String(s.stackFamily) : undefined, effect: s.effect ? String(s.effect) : undefined
    };
}

// Ordering only: one native cast on one recipient, without multiplying an
// aura by nine. Admission below also limits its mana, uptime and recipients.
function efficiency(skill, maxHp) {
    if (!(skill?.mp > 0) || !Capabilities.healingSkill(skill)) return 0;
    return addon.botPopRaidHealEfficiency(packSpell(skill, maxHp, Rules.resolveCached(skill)));
}

// Keep the conservative single-spell strategy per healer. Merge equivalent
// native HoT families so a clan's extra supports never cause a Cartesian
// product of spell choices; one best total per occupied-family mask survives.
function capacity(healers, target, seconds, timestamp = Date.now()) {
    if (!healers?.length || !(seconds > 0) || !Number.isFinite(seconds) || !(target?.vitals?.maxHp > 0)) return 0;
    const targetMaxHp = target.vitals.maxHp || 0;
    const packed = healers.map(({ state, profile }) => {
        const sources = Combat.fightSources(profile, timestamp).sources;
        const skills = [];
        for (const skill of profile.skills || []) {
            if (!(skill?.mp > 0) || !Capabilities.healingSkill(skill)) continue;
            const s = Rules.resolveCached(skill), magic = skill.spell === true;
            const hpLimit = s.condition?.actorHpPercentAtMost;
            skills.push({
                spell: packSpell(skill, targetMaxHp, s),
                target: s.target ? String(s.target) : undefined,
                sourceTarget: s.sourceTarget ? String(s.sourceTarget) : undefined,
                actorHpPercentAtMost: hpLimit !== undefined ? Number(hpLimit) : undefined,
                hitTime: Number(s.hitTime ?? skill.hitTime ?? 1000), staticHitTime: Boolean(s.staticHitTime),
                isSpell: magic, reuseTime: Number(s.reuseTime ?? skill.reuse) || 0, staticReuse: Boolean(s.staticReuse),
                reuseMul: s.staticReuse ? 1 : Number(Combat.statMultiplier(profile, magic ? 'mReuseMul' : 'pReuseMul', timestamp, sources)),
                reuseDiv: s.staticReuse ? 1 : Number(Combat.statMultiplier(profile, magic ? 'mReuseDiv' : 'pReuseDiv', timestamp, sources))
            });
        }
        return {
            sameCharId: Boolean(state.characterId === target.characterId),
            clanId: Number(state.clanId || state.stats?.clanId || 0),
            mp: Number(state.vitals?.mp) || 0, maxMp: Number(profile.maxMp) || 0,
            hp: Number(state.vitals?.hp), maxHp: Number(profile.maxHp),
            castSpd: Number(profile.castSpd), atkSpd: Number(profile.atkSpd), skills
        };
    });
    return addon.botPopRaidHealCapacity(packed, Number(target.vitals.maxHp), Number(target.clanId || target.stats?.clanId || 0), Number(seconds));
}

module.exports = { efficiency, capacity };
