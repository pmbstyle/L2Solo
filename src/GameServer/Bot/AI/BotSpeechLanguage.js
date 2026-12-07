'use strict';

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
    return values.length ? line.replace(/\{(\d+)\}/g, (_, i) => String(values[i])) : line;
}

// Only complete scripted requests are aliases. Keep the original text for chat,
// memory, item matching and any AI dialogue.
const requests = {
    pt: {
        hi: ['oi', 'olá', 'bom dia', 'boa tarde', 'boa noite'],
        follow: ['me siga', 'siga-me', 'vem comigo'], wait: ['espere', 'espere aqui', 'pare'],
        hunt: ['vá caçar', 'volte a caçar'], heal: ['me cure', 'cure-me'], buff: ['me dê buffs'],
        where: ['onde você está', 'onde está você'], 'come here': ['venha aqui', 'vem aqui'],
        'join my party': ['entre no meu grupo', 'quer entrar no meu grupo'],
        'can I join your party': ['posso entrar no seu grupo', 'posso me juntar ao seu grupo'],
        accept: ['aceito', 'fechado', 'sim'], decline: ['recuso', 'cancelar', 'não'],
        'update shop': ['mostre sua loja', 'atualize a loja']
    },
    fr: {
        hi: ['salut', 'bonjour', 'bonsoir', 'coucou'],
        follow: ['suis-moi', 'suis moi'], wait: ['attends', 'attends ici', 'arrête-toi'],
        hunt: ['va chasser', 'retourne chasser'], heal: ['soigne-moi', 'soigne moi'], buff: ['buffe-moi'],
        where: ['où es-tu', 'où es tu', 'tu es où'], 'come here': ['viens ici', 'viens me voir'],
        'join my party': ['rejoins mon groupe', 'veux-tu rejoindre mon groupe'],
        'can I join your party': ['puis-je rejoindre ton groupe', 'je peux rejoindre ton groupe'],
        accept: ["j’accepte", 'marché conclu', 'oui'], decline: ['je refuse', 'annuler', 'non'],
        'update shop': ['montre ta boutique', 'actualise ta boutique']
    },
    es: {
        hi: ['hola', 'buenos días', 'buenas tardes', 'buenas noches'],
        follow: ['sígueme', 'ven conmigo'], wait: ['espera', 'espera aquí', 'detente'],
        hunt: ['ve a cazar', 'vuelve a cazar'], heal: ['cúrame'], buff: ['dame buffs'],
        where: ['dónde estás'], 'come here': ['ven aquí', 'acércate'],
        'join my party': ['únete a mi grupo', 'quieres unirte a mi grupo'],
        'can I join your party': ['puedo unirme a tu grupo', 'puedo entrar en tu grupo'],
        accept: ['acepto', 'trato hecho', 'sí'], decline: ['rechazo', 'cancelar', 'no'],
        'update shop': ['muestra tu tienda', 'actualiza tu tienda']
    }
};

function normalized(text) {
    return text.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase()
        .replace(/[’']/g, "'").replace(/^[¿¡\s]+|[.!?\s]+$/g, '');
}

const aliases = {};
for (const [language, commands] of Object.entries(requests)) {
    aliases[language] = new Map();
    for (const [command, phrases] of Object.entries(commands)) {
        for (const phrase of phrases) aliases[language].set(normalized(phrase), command);
    }
}

function intentText(text, addressee = '') {
    const value = String(text || '');
    if (!Object.hasOwn(aliases, config.speechLanguage)) return value;
    const dictionary = aliases[config.speechLanguage];
    const phrase = normalized(value);
    if (dictionary.has(phrase)) return dictionary.get(phrase);
    if (!addressee) return value;
    const fullName = normalized(addressee);
    for (const name of [fullName, fullName.replace(/^bot_/, '')]) {
        if (name && phrase.startsWith(name) && /^[\s,:]/.test(phrase.slice(name.length))) {
            const request = phrase.slice(name.length).replace(/^[\s,:]+/, '');
            if (dictionary.has(request)) return dictionary.get(request);
        }
    }
    return value;
}

const formats = new Map();
for (const [language, locale] of Object.entries({ en: 'en-US', pt: 'pt-BR', fr: 'fr-FR', es: 'es-ES' })) {
    formats.set(language, {
        list: new Intl.ListFormat(locale),
        alternatives: new Intl.ListFormat(locale, { type: 'disjunction' }),
        number: new Intl.NumberFormat(locale)
    });
}

function formatList(values) {
    return (formats.get(config.speechLanguage) || formats.get('en')).list.format(values);
}

function formatNumber(value) {
    return (formats.get(config.speechLanguage) || formats.get('en')).number.format(value);
}

function formatAlternatives(values) {
    return (formats.get(config.speechLanguage) || formats.get('en')).alternatives.format(values);
}

module.exports = { template, speech, intentText, formatList, formatNumber, formatAlternatives };
