'use strict';

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanSocialSpeechIntentText',
    'botAiPlanSocialSpeechFormatTemplate'
])();
const config = require('../Population/PopulationConfig');
const catalogs = {
    pt: require('./speech/pt.json'),
    fr: require('./speech/fr.json'),
    es: require('./speech/es.json')
};

// Look up authored wording before inserting any C4 names, player names or numbers.
function template(english) {
    const catalog = Object.hasOwn(catalogs, config.speechLanguage) && catalogs[config.speechLanguage];
    return catalog && Object.hasOwn(catalog, english) ? catalog[english] : english;
}

function speech(english, ...values) {
    const line = template(english);
    return values.length ? addon.botAiPlanSocialSpeechFormatTemplate(line, values.map(String)) : line;
}

function intentText(text, addressee = '') {
    return addon.botAiPlanSocialSpeechIntentText(
        String(config.speechLanguage || ''),
        String(text || ''),
        addressee ? String(addressee) : undefined
    );
}

const formats = new Map();
for (const [language, locale] of Object.entries({ en: 'en-US', pt: 'pt-BR', fr: 'fr-FR', es: 'es-ES' })) {
    formats.set(language, {
        list: new Intl.ListFormat(locale),
        alternatives: new Intl.ListFormat(locale, { type: 'disjunction' }),
        number: new Intl.NumberFormat(locale)
    });
}
const fmt = () => formats.get(config.speechLanguage) || formats.get('en');

module.exports = {
    template, speech, intentText,
    formatList: (values) => fmt().list.format(values),
    formatNumber: (value) => fmt().number.format(value),
    formatAlternatives: (values) => fmt().alternatives.format(values)
};
