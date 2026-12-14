'use strict';

const addon = require('../../../NativeAddon').createRequiredLoader(['botAiCombatRebuffDecide'])();
const NONE = 'none';

function decide(view, at) {
    const d = addon.botAiCombatRebuffDecide(Boolean(view?.grouped), Boolean(view?.guide), Boolean(view?.hall),
        Boolean(view?.provider), typeof view?.provider === 'number', Number(view?.provider || 0));
    return { via: d.via, providerId: d.providerId ?? null, at };
}

const pending = (stats, via) => { const answer = stats?.rebuff; return answer && !answer.done && answer.via === via ? answer : null; };
const done = (answer) => ({ ...answer, done: true });

module.exports = { NONE, decide, pending, done };
