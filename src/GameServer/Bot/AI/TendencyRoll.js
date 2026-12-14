'use strict';
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiSpotTendencyChance', 'botAiSpotTendencySeed', 'botAiSpotTendencyMulberry', 'botAiSpotTendencyRoll'
])();
const MIN = 0.02;
const MAX = 0.98;
const chance = (p) => addon.botAiSpotTendencyChance(Number(p));
function seeded(seed) {
    let h = addon.botAiSpotTendencySeed(typeof seed === 'string' ? seed : Array.from(seed, (c) => c.charCodeAt(0)));
    return () => addon.botAiSpotTendencyMulberry(h = (h + 0x6D2B79F5) >>> 0);
}
const roll = (...parts) => addon.botAiSpotTendencyRoll(parts);
module.exports = { MIN, MAX, chance, seeded, roll };
