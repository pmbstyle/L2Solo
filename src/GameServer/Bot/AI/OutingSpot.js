'use strict';
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiSpotOutingUnfit', 'botAiSpotOutingChoose', 'botAiSpotOutingMinMaxer'
])();
const MIN_MAX_AMBITION = 0.85;
const unfit = (candidate, members, bound) => addon.botAiSpotOutingUnfit(candidate, members, bound);
const minMaxer = (persona) => addon.botAiSpotOutingMinMaxer(persona);
const choose = ({ held = null, candidates, members, minMax = false, bound }) => {
    const res = addon.botAiSpotOutingChoose({ held, candidates, members, minMax, bound });
    return { spotId: res.spotId ?? null, reason: res.reason, refusedUnsafe: res.refusedUnsafe };
};
module.exports = { unfit, choose, minMaxer, MIN_MAX_AMBITION };
