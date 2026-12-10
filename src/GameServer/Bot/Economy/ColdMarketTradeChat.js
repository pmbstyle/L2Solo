const Config = invoke('GameServer/Bot/Population/PopulationConfig');
const { speech: botText } = require('../AI/BotSpeechLanguage');
const TradeChat = invoke('GameServer/Bot/Economy/BotTradeChat');
const ChatterItems = require('../AI/BotChatterItems');

function offerText(store) { return TradeChat.offerText(store); }

function wantedText(state, goal) {
    if (ChatterItems.isRoutineSupply(goal?.target?.itemId, goal?.target?.itemName)) return '';
    if (!goal?.target?.itemId) return '';
    const item = goal.target.itemName || botText('Item {0}', goal.target.itemId);
    return botText('WTB {0} — {1}.', item, state.currentRegion || 'Giran').slice(0, 120);
}

function maybeAnnounceWanted(state, goal, timestamp = Date.now()) {
    const wanted = state?.stats?.marketWanted || {};
    if (Config.marketTradeChatEnabled === false || state?.activity !== 'shopping' || !goal?.target?.itemId) return { state, announced: false, reason: 'not_waiting_for_gear' };
    if (Number(wanted.lastTradeAdAt || 0) + Config.marketTradeChatIntervalMs > timestamp) return { state, announced: false, reason: 'cooldown' };
    if (!TradeChat.ready(state, timestamp)) return { state, announced: false, reason: 'global_cooldown' };
    const text = wantedText(state, goal);
    if (!TradeChat.deliver(state, text, timestamp)) return { state, announced: false, reason: 'no_audience' };
    return { state: { ...state, stats: { ...(state.stats || {}), marketWanted: { ...(Number(wanted.itemId) === Number(goal.target.itemId) ? wanted : {}),
        itemId: goal.target.itemId, itemName: goal.target.itemName, lastTradeAdAt: timestamp } } }, announced: true, text };
}

function reset() {
    TradeChat.reset();
}

module.exports = { maybeAnnounceWanted, offerText, wantedText, reset };
