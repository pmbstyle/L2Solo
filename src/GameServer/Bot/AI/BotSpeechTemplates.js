'use strict';

const config = require('../Population/PopulationConfig');
const Language = require('./BotSpeechLanguage');
const { createRequiredLoader } = require('../../../NativeAddon');

const loadAddon = createRequiredLoader([
    'botSpeechCatalog', 'botSpeechVoices', 'botSpeechSelectTemplates',
    'botSpeechRenderTemplates', 'botSpeechLines', 'botSpeechLine'
]);

let cachedCatalog = null;
let cachedVoices = null;

function toValues(values) {
    if (!values || typeof values !== 'object') return undefined;
    const out = {};
    for (const k of Object.keys(values)) {
        const v = values[k];
        if (v !== undefined && v !== null && v !== '') out[k] = String(v);
    }
    return out;
}

function toFlags(flags) {
    if (!flags || typeof flags !== 'object') return undefined;
    const out = {};
    for (const k of Object.keys(flags)) out[k] = Boolean(flags[k]);
    return out;
}

function lines(key, values = {}, flags = {}) {
    const addon = loadAddon(), k = String(key), v = toValues(values), f = toFlags(flags);
    if (config.speechLanguage === 'en') return addon.botSpeechLines(k, v, f);
    const templates = addon.botSpeechSelectTemplates(k, f);
    return templates.length ? addon.botSpeechRenderTemplates(templates.map(Language.template), v) : [];
}

function line(key, values, flags) {
    if (config.speechLanguage === 'en') {
        return loadAddon().botSpeechLine(String(key), toValues(values), toFlags(flags), Math.random());
    }
    const variants = lines(key, values, flags);
    return variants[Math.floor(Math.random() * variants.length)] || '';
}

module.exports = {
    get catalog() { return cachedCatalog || (cachedCatalog = loadAddon().botSpeechCatalog()); },
    get voices() { return cachedVoices || (cachedVoices = loadAddon().botSpeechVoices()); },
    lines,
    line
};
