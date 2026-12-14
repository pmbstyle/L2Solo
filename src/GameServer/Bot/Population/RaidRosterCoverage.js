'use strict';

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPopRaidCovChoose', 'botPopRaidCovCombination', 'botPopRaidCovStep'
])();
// Enumerate pairs of role combinations diagonally: neither a different
// healer pair nor a different DD group waits for the other's whole space.
const choose = (n, k) => addon.botPopRaidCovChoose(Number(n), Number(k));
const combination = (n, k, rank) => addon.botPopRaidCovCombination(Number(n), Number(k), BigInt(rank));
const WINDOWS = [0, 3, 7, 1, 2, 4, 5, 6];

class RaidRosterCoverage {
    constructor() { this.tanks = new Map(); this.passes = 0; this.priorityCursor = 0; }
    clear() { this.tanks.clear(); this.passes = 0; this.priorityCursor = 0; }
    tank(id) {
        let entry = this.tanks.get(id);
        if (!entry) {
            entry = { window: 0, combinations: new Map() };
            this.tanks.set(id, entry);
            if (this.tanks.size > 2048) this.tanks.delete(this.tanks.keys().next().value);
        }
        return entry;
    }
    window(id, possible) {
        const entry = this.tank(id);
        for (let i = 0; i < WINDOWS.length; i++) {
            const index = (entry.window + i) % WINDOWS.length, upper = WINDOWS[index];
            if (!possible(upper)) continue;
            entry.window = (index + 1) % WINDOWS.length;
            return upper;
        }
        return null;
    }
    members(id, upper, healers, damage) {
        const entry = this.tank(id);
        if (healers.length < 2 || damage.length < 6) return null;
        const cursor = entry.combinations.get(upper) || { diagonal: 0n, within: 0n, turn: 0, sample: 1 };
        entry.combinations.delete(upper); entry.combinations.set(upper, cursor);
        if (entry.combinations.size > 16) entry.combinations.delete(entry.combinations.keys().next().value);
        // Alternate systematic combinations with full-pool rotating groups.
        // A low-ranked bot is visited in a population-sized number of turns,
        // rather than after billions of combinations of the stronger bots.
        const step = addon.botPopRaidCovStep(BigInt(cursor.diagonal), BigInt(cursor.within),
            Number(cursor.turn), Number(cursor.sample), healers.length, damage.length);
        if (step == null) return null;
        cursor.diagonal = step.diagonal; cursor.within = step.within;
        cursor.turn = step.turn; cursor.sample = step.sample;
        return [...step.healerIndices.map(i => healers[i]), ...step.damageIndices.map(i => damage[i])];
    }
}

module.exports = { RaidRosterCoverage, choose, combination, WINDOWS };
