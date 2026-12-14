'use strict';

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botGearMarksConstants',
    'botGearMarksErrandKey',
    'botGearMarksQuoteOf',
    'botGearMarksSellerRefused',
    'botGearMarksQuoteRefused',
    'botGearMarksBuyRefusal',
    'botGearMarksWithMark',
    'botGearMarksMarked',
    'botGearMarksRefused',
    'botGearMarksForget',
    'botGearMarksForgetQuotes',
    'botGearMarksKeys',
    'botGearMarksQuotes'
])();

const META = addon.botGearMarksConstants();
const MAX_MARKS = META.maxMarks, MAX_QUOTES = META.maxQuotes;
const LIFETIME = Object.freeze(META.lifetime);
const QUOTE_LIFETIME = Object.freeze(META.quoteLifetime);

const numOpt = (v) => (v === null || v === undefined ? undefined : Number(v));
const strOpt = (v) => (typeof v === 'string' ? v : undefined);
const rawMarks = (stats) => Array.isArray(stats?.gearMarks)
    ? stats.gearMarks.map((row) => ({
        key: Number(row?.key),
        town: row?.town == null ? undefined : String(row.town),
        price: row?.price == null ? undefined : Number(row.price)
    }))
    : [];

const sellerRefused = (reason) => addon.botGearMarksSellerRefused(strOpt(reason));
const quoteRefused = (reason) => addon.botGearMarksQuoteRefused(strOpt(reason));
const buyRefusal = (error, writerRefused = false) => addon.botGearMarksBuyRefusal(strOpt(error?.message), Boolean(writerRefused));
const errandKey = (errand) => addon.botGearMarksErrandKey(numOpt(errand?.itemId), numOpt(errand?.productId), numOpt(errand?.recipeId)) ?? null;
const quoteOf = (payload) => addon.botGearMarksQuoteOf(strOpt(payload?.town), numOpt(payload?.price)) ?? null;

function withMark(stats, key, dropped = null, quote = null) {
    const q = quote ? {
        town: quote.town == null ? undefined : String(quote.town),
        price: quote.price == null ? undefined : Number(quote.price)
    } : undefined;
    const out = addon.botGearMarksWithMark(rawMarks(stats), numOpt(key), q);
    if (!out) return undefined;
    for (const owner of out.droppedEvents) dropped?.(owner);
    return out.quote ? { gearMarks: out.gearMarks, quote: true } : { gearMarks: out.gearMarks };
}

function marked(stats, key) {
    if (!Array.isArray(stats?.gearMarks) || !stats.gearMarks.length) return false;
    return addon.botGearMarksMarked(rawMarks(stats), numOpt(key));
}
function refused(stats, offer) {
    if (!Array.isArray(stats?.gearMarks) || !stats.gearMarks.length) return false;
    return addon.botGearMarksRefused(
        rawMarks(stats),
        offer?.selfId == null ? NaN : Number(offer.selfId),
        strOpt(offer?.town),
        offer?.price == null ? NaN : Number(offer.price)
    );
}
const forget = (stats) => (!Array.isArray(stats?.gearMarks) || !stats.gearMarks.length ? {} : addon.botGearMarksForget(rawMarks(stats)));
const forgetQuotes = (stats) => (!Array.isArray(stats?.gearMarks) || !stats.gearMarks.length ? {} : addon.botGearMarksForgetQuotes(rawMarks(stats)));
const keys = (stats) => (!Array.isArray(stats?.gearMarks) || !stats.gearMarks.length ? [] : addon.botGearMarksKeys(rawMarks(stats)));
const quotes = (stats) => (!Array.isArray(stats?.gearMarks) || !stats.gearMarks.length
    ? []
    : addon.botGearMarksQuotes(rawMarks(stats)).map((q) => [q.key, q.town, q.price]));

module.exports = { MAX_MARKS, MAX_QUOTES, LIFETIME, QUOTE_LIFETIME, errandKey, withMark, quoteOf, sellerRefused, quoteRefused, buyRefusal, marked, refused, forget, forgetQuotes, keys, quotes };
