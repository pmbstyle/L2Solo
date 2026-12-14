'use strict';

const Limits = require('../PrivateStoreLimits');
const NativeAddon = require('../../NativeAddon');

const requireTradeAddon = NativeAddon.createRequiredLoader([
    'tradeBoardRulesIsKind',
    'tradeBoardRulesStoreTypeFor',
    'tradeBoardRulesIsBotAccount'
]);

const SELL = 1;
const BUY = 3;
const KINDS = ['shop', 'sell_ad', 'buy_ad', 'order'];
const BOT_RECORDS = { sell_ad: 5, buy_ad: 5, order: 1 };

function shopLines(state, storeType) {
    return Limits.forState(state, storeType);
}

function sellSlots(state) {
    return shopLines(state, SELL) + BOT_RECORDS.sell_ad;
}

function buyWants(state) {
    return shopLines(state, BUY) + BOT_RECORDS.buy_ad;
}

function isKind(kind) {
    return requireTradeAddon().tradeBoardRulesIsKind(String(kind));
}

function storeTypeFor(kind, storeType) {
    const resolved = requireTradeAddon().tradeBoardRulesStoreTypeFor(String(kind), Number(storeType) || 0);
    return kind === 'sell_ad' || kind === 'buy_ad' || kind === 'order' ? resolved : Number(storeType);
}

function isBotAccount(account) {
    return requireTradeAddon().tradeBoardRulesIsBotAccount(account == null ? null : String(account));
}

module.exports = { SELL, BUY, KINDS, BOT_RECORDS, shopLines, sellSlots, buyWants, isKind, storeTypeFor, isBotAccount };
