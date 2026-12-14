'use strict';
const Formulas = invoke('GameServer/Formulas');
const { coldRestRegenPerTick, restRegenPerTick } = require('./ColdRest');
const ColdSummonProfile = require('./ColdSummonProfile');

const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botColdClockStep',
    'botColdClockPetHealHp',
    'botColdClockSeatRise'
]);
const addon = loadNative();
const FIRST_STEP_MS = 60000;

function own(state) {
    return Math.max(Number(state?.timing?.lastResolvedAt) || 0, Number(state?.stats?.huntedThrough) || 0);
}

function doneAt(result) {
    return Number(result?.doneAt) > 0 ? Math.ceil(Number(result.doneAt)) : null;
}

function since(state, timestamp) {
    if (state?.stats?.eventWait) return timestamp;
    return own(state) || timestamp - FIRST_STEP_MS;
}

function step(state, now) {
    return addon.botColdClockStep(
        Boolean(state?.stats?.eventWait),
        Number(state?.timing?.lastResolvedAt),
        Number(state?.stats?.huntedThrough),
        Number(now)
    );
}

function handedAt(state, at) {
    return Math.max(at, Number(state?.timing?.lastResolvedAt) || 0);
}

function rates(state, profile, at) {
    return {
        profile,
        standing: coldRestRegenPerTick(state, { profile, standing: true, timestamp: at }),
        moving: coldRestRegenPerTick(state, { profile, moving: true, timestamp: at })
    };
}

function petHealed(stats, ms, profile) {
    const saved = stats?.coldCombat?.summon;
    if (!saved?.active || !(Number(saved.hp) > 0)) return stats;
    const summon = ColdSummonProfile.fullSummon(profile, saved);
    if (!(Number(summon.hp) < Number(summon.maxHp))) return stats;
    const hp = addon.botColdClockPetHealHp(Number(summon.hp), Number(summon.maxHp), Number(summon.revHp || 0), Number(ms), Number(Formulas.REGEN_TICK_MS));
    return { ...stats, coldCombat: { ...stats.coldCombat, summon: { ...summon, hp } } };
}

function filled(vitals, ms, rate) {
    const ticks = Math.max(0, Number(ms) || 0) / Formulas.REGEN_TICK_MS;
    return { ...vitals, hp: Math.min(vitals.maxHp, vitals.hp + rate.hp * ticks), mp: Math.min(vitals.maxMp, vitals.mp + rate.mp * ticks) };
}

function regen(body, ms, rate, profile) {
    if (!(Number(ms) > 0)) return body;
    return { vitals: filled(body.vitals, ms, rate), stats: petHealed(body.stats, ms, profile) };
}

function seated(state, body, ms, at, profile, options = {}) {
    const vitals = body.vitals;
    const rate = restRegenPerTick({ ...state, vitals, stats: body.stats }, vitals.maxHp - vitals.hp, vitals.maxMp - vitals.mp,
        { profile, timestamp: at, ...options });
    return { vitals: filled(vitals, ms, rate), stats: petHealed(body.stats, ms, profile), regen: rate };
}

function open(from) {
    return { at: from, activeMs: 0, seatedMs: 0 };
}

function advance(clock, body, ms, posture, roundRates) {
    clock.at += ms;
    clock.activeMs += ms;
    return regen(body, ms, posture === 'moving' ? roundRates.moving : roundRates.standing, roundRates.profile);
}

function advanceAll(clock, members, ms, posture, ratesById) {
    clock.at += ms;
    clock.activeMs += ms;
    return members.map((member) => {
        const memberRates = ratesById.get(member.characterId);
        if (!memberRates || !(Number(member.vitals?.hp) > 0)) return member;
        return { ...member, ...regen({ vitals: member.vitals, stats: member.stats }, ms,
            posture === 'moving' ? memberRates.moving : memberRates.standing, memberRates.profile) };
    });
}

function applyRise(clock, r) {
    clock.at = r.newAt;
    clock.seatedMs = r.newSeatedMs;
    return r.up ? { up: true } : { up: false, restUntil: r.restUntil };
}

function sit(clock, body, needMs, bound, state, roundRates, options = {}) {
    const r = addon.botColdClockSeatRise(Number(clock.at), Number(clock.seatedMs), Number(needMs), Number(bound));
    const rested = seated(state, body, r.sat, clock.at, roundRates.profile, options);
    return { body: { vitals: rested.vitals, stats: rested.stats }, ...applyRise(clock, r) };
}

function sitAll(clock, members, needMs, bound, ratesById, options = {}) {
    const r = addon.botColdClockSeatRise(Number(clock.at), Number(clock.seatedMs), Number(needMs), Number(bound));
    const rested = members.map((member) => {
        const memberRates = ratesById.get(member.characterId);
        if (!memberRates || !(Number(member.vitals?.hp) > 0)) return member;
        const body = seated(member, { vitals: member.vitals, stats: member.stats }, r.sat, clock.at, memberRates.profile, options);
        return { ...member, vitals: body.vitals, stats: body.stats };
    });
    return { members: rested, ...applyRise(clock, r) };
}

function end(clock, bound) {
    return Math.max(bound, clock.at);
}

module.exports = { own, doneAt, since, step, handedAt, rates, regen, seated, open, advance, advanceAll, sit, sitAll, end };
