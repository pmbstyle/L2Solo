'use strict';

const LastOperations = require('./LastOperations');
const SavedSkills = require('./SavedSkills');
function significant(value) { return Number.isFinite(value) ? Number(value.toPrecision(3)) : value; }
function compact(stats = {}) {
    const next = { ...stats };
    if (next.equipmentPlan) {
        next.equipmentPlan = { ...next.equipmentPlan };
        delete next.equipmentPlan.economyInputKey; delete next.equipmentPlan.inputKey;
    }
    delete next.marketTrades; delete next.priceBeliefs;
    if (next.coldCombat) next.coldCombat = SavedSkills.packKit(next.coldCombat);
    // ARCH-NOTE: existing worlds retain old operation lists (91 withdrawals,
    // 57 NPC sales in the saved-current fixture). Bound them on an ordinary
    // save too, so bots need no new withdrawal/liquidation or startup pass.
    if (next.lastWarehouseWithdrawal) next.lastWarehouseWithdrawal = LastOperations.normalize(next.lastWarehouseWithdrawal);
    if (next.lastNpcLiquidation) next.lastNpcLiquidation = LastOperations.normalize(next.lastNpcLiquidation, { field: 'sold' });
    if (Array.isArray(next.huntEfficiency)) next.huntEfficiency = next.huntEfficiency.map(row => {
        const rounded = { ...row };
        for (const key of ['exp', 'kills']) if (typeof rounded[key] === 'number') rounded[key] = significant(rounded[key]);
        for (const key of ['adena', 'loot']) if (Number.isFinite(rounded[key])) rounded[key] = Math.round(rounded[key]);
        // Played hours, timestamps and cycle duration retain their exact values.
        return rounded;
    });
    return next;
}

// The mind: what the background thread decided for the bot (its stats packet
// and published card). It is saved in its own column (bot_life_state.mindJson),
// so a refused body write never takes the decision with it.
// woken, waiting, situationSeq: the bot's woken decisions (Situations, their one owner); earning: the earning
// spot's held answer (EquipmentIncomeRoute.answerOf); spotMarks: the spots its situations ruled out for the
// outing (SpotRiskPolicy.withSpotMark, written and forgotten by Situations' raise); cleanupDue: the bag's
// town trip a build decided, held until it starts (PartyMarketBreak.cleanupDecision); rebuff: the rebuff
// decision's held answer (Bot/AI/Rebuff); huntSpot: the spot the bot goes to when sent to hunt, the
// worker route's one choice ({ spotId }, BotRoute.huntSpotHeld; an older row's extra fields are ignored);
// offerWake: the board offer that alone woke the build, read by that build (Situations.offerWoke);
// craftHold: the inputs of the crafts the bot still wishes for, kept from every sale
// (CraftInputReservations.nextHold, written by the build).
const MIND_KEYS = Object.freeze(['decisionSeq', 'activityLeaf', 'wishFocus', 'wishSections',
    'dormantWishes', 'craftHold', 'money', 'kitRates', 'dangerPrice', 'wishAdvisory', 'woken', 'waiting', 'situationSeq', 'earning',
    'spotMarks', 'gearMarks', 'cleanupDue', 'rebuff', 'huntSpot', 'offerWake']);
const MIND_KEY_SET = new Set(MIND_KEYS);

// A whole stats object (or a stats patch) as its two saved halves.
// Keys no owner keeps any more, dropped as an old row saves again: wishDirty (the build's
// sections, gone with the build on situations).
const RETIRED_KEYS = Object.freeze(['wishDirty', 'mammonRetryAt']);
const DROPPED_KEY_SET = new Set(['marketTrades', 'priceBeliefs', ...RETIRED_KEYS]);
function compactField(key, value) {
    if (key === 'equipmentPlan' && value) {
        const plan = {};
        for (const k in value) if (k !== 'economyInputKey' && k !== 'inputKey') plan[k] = value[k];
        return plan;
    }
    if (key === 'coldCombat' && value) return SavedSkills.packKit(value);
    if (key === 'lastWarehouseWithdrawal' && value) return LastOperations.normalize(value);
    if (key === 'lastNpcLiquidation' && value) return LastOperations.normalize(value, { field: 'sold' });
    if (key === 'huntEfficiency' && Array.isArray(value)) {
        const out = new Array(value.length);
        for (let i = 0; i < value.length; i++) {
            const row = value[i], rounded = { ...row };
            if (typeof rounded.exp === 'number') rounded.exp = significant(rounded.exp);
            if (typeof rounded.kills === 'number') rounded.kills = significant(rounded.kills);
            if (Number.isFinite(rounded.adena)) rounded.adena = Math.round(rounded.adena);
            if (Number.isFinite(rounded.loot)) rounded.loot = Math.round(rounded.loot);
            out[i] = rounded;
        }
        return out;
    }
    return value;
}
function split(stats = {}) {
    const body = {}, mind = {};
    if (!stats || typeof stats !== 'object') return { body, mind };
    for (const key in stats) {
        if (!Object.hasOwn(stats, key) || DROPPED_KEY_SET.has(key)) continue;
        const val = stats[key];
        if (val === undefined) continue;
        if (MIND_KEY_SET.has(key)) mind[key] = val;
        else body[key] = compactField(key, val);
    }
    return { body, mind };
}

function parsedObject(json) {
    if (!json) return {};
    if (typeof json === 'object') return { ...json };
    try {
        const value = JSON.parse(json);
        return value && typeof value === 'object' && !Array.isArray(value) ? value : {};
    } catch (_) {
        return {};
    }
}

// A saved body (text or its parse) as a stats object, its kit's skill records
// unpacked (SavedSkills): a copy, the given object is not changed.
function body(statsJson) {
    const stats = parsedObject(statsJson);
    if (SavedSkills.packed(stats.coldCombat?.skills)) stats.coldCombat = SavedSkills.unpackKit(stats.coldCombat);
    return stats;
}

// The one stats object of a saved row: the mind over the body. A row without
// a mind column (a transient row, an older fixture) is its body alone.
function merge(statsJson, mindJson) {
    const stats = body(statsJson);
    if (!mindJson || mindJson === '{}') return stats;
    return Object.assign(stats, parsedObject(mindJson));
}

// The two columns a whole-stats writer saves.
function statsColumns(stats) {
    const { body, mind } = split(stats || {});
    return { statsJson: JSON.stringify(body), mindJson: JSON.stringify(mind) };
}

function splitAndSerialize(stats) {
    const { body, mind } = split(stats || {});
    return { body, mind, statsJson: JSON.stringify(body), mindJson: JSON.stringify(mind) };
}

module.exports = { compact, MIND_KEYS, split, parsedObject, body, merge, statsColumns, splitAndSerialize };
