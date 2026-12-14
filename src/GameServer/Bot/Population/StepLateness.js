'use strict';

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPopLatenessBoundsMs', 'botPopLatenessEmpty', 'botPopLatenessBucketOf',
    'botPopLatenessSince', 'botPopLatenessAdd', 'botPopLatenessPercentile', 'botPopLatenessSummary'
])();

const BOUNDS_MS = Object.freeze(addon.botPopLatenessBoundsMs());
const empty = () => addon.botPopLatenessEmpty();
const bucketOf = (lateMs) => addon.botPopLatenessBucketOf(Number(lateMs));
const since = (counts, earlier) => addon.botPopLatenessSince(
    Array.isArray(counts) ? counts.map(Number) : undefined,
    Array.isArray(earlier) ? earlier.map(Number) : undefined
);

function add(into, counts) {
    if (!Array.isArray(counts)) return into;
    const next = addon.botPopLatenessAdd(into.map((v) => Number(v || 0)), counts.map((v) => Number(v || 0)));
    for (let i = 0; i < next.length; i++) into[i] = next[i];
    return into;
}

const percentile = (counts, ratio) => addon.botPopLatenessPercentile(counts.map(Number), Number(ratio));
const summary = (counts, maxMs) => addon.botPopLatenessSummary(counts.map(Number), Number(maxMs));

module.exports = { BOUNDS_MS, empty, bucketOf, since, add, percentile, summary };
