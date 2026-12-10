const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const espree = require('espree');
require('./helpers/databaseIsolation');
require('../src/Global');

const config = invoke('GameServer/Bot/Population/PopulationConfig');
const Language = invoke('GameServer/Bot/AI/BotSpeechLanguage');
const Speech = invoke('GameServer/Bot/AI/BotSpeechTemplates');
const dialogueStyle = invoke('GameServer/Bot/AI/BotDialogueStyle');
const Remote = invoke('GameServer/Bot/AI/BotRemoteChat');
const Arbiter = invoke('GameServer/Bot/AI/BotDialogueArbiter');
const Takeover = invoke('GameServer/Bot/AI/PlayerPartyTakeover');
const Party = invoke('GameServer/Bot/AI/BotDialogueParty');
const Voice = invoke('GameServer/Bot/AI/BotChatVoice');

const authored = new Set();
for (const variants of Object.values(Speech.catalog)) {
    for (const variant of variants) {
        if (typeof variant === 'string') authored.add(variant);
        else { authored.add(variant.yes); authored.add(variant.no); }
    }
}
for (const variants of Object.values(Speech.voices)) {
    for (const [, template] of variants) authored.add(template);
}

function collect(node) {
    if (node.type === 'CallExpression' && node.callee?.name === 'botText' && node.arguments[0]?.type === 'Literal') {
        authored.add(node.arguments[0].value);
    }
    for (const child of Object.values(node).flat()) {
        if (child?.type) collect(child);
    }
}
const root = path.resolve(__dirname, '../src/GameServer');
for (const filename of fs.readdirSync(root, { recursive: true }).filter(name => name.endsWith('.js'))) {
    const source = fs.readFileSync(path.join(root, filename), 'utf8');
    if (source.includes('speech: botText')) collect(espree.parse(source, { ecmaVersion: 'latest' }));
}

const state = { characterId: 7, name: 'Bot_Meriel', activity: 'hunting', currentRegion: 'Cruma Tower' };
const key = "{0} here. I'm {1} near {2}.";
const item = 'Sword of Revolution';
const npc = 'Cave Servant Archer';
const merchant = 'Trader $&';
const fixtures = {
    pt: ['Onde você está?', 'Posso entrar no seu grupo?', 'me siga', 'não me siga', 'caçando'],
    fr: ['Où es-tu ?', 'Puis-je rejoindre ton groupe ?', 'suis-moi', 'ne me suis pas', 'à la chasse'],
    es: ['¿Dónde estás?', '¿Puedo unirme a tu grupo?', 'sígueme', 'no me sigas', 'cazando']
};
const tokens = text => (text.match(/\{\w+\}/g) || []).sort();
const initial = config.speechLanguage;
try {
    for (const [locale, [where, join, follow, negative, activity]] of Object.entries(fixtures)) {
        config.speechLanguage = locale;
        const language = { pt: 'Brazilian Portuguese', fr: 'French', es: 'Spanish' }[locale];
        assert.ok(dialogueStyle().includes('in natural ' + language + ','));
        const translations = require('../src/GameServer/Bot/AI/speech/' + locale + '.json');
        for (const english of authored) assert.ok(translations[english]?.trim(), locale + ' missing ' + english);
        for (const [english, translated] of Object.entries(translations)) {
            assert.deepEqual(tokens(translated), tokens(english), locale + ': ' + english);
            for (const name of ['Newbie Guide', 'Blood of Eva', 'Symbol of Loyalty', 'Athrea', 'Adena', '.buff', '%']) {
                if (english.includes(name)) assert.ok(translated.includes(name), locale + ': ' + name);
            }
        }
        const response = Remote.fallbackReply(state, {}, where);
        assert.equal(response, Language.speech(key, state.name, activity, state.currentRegion));
        assert.ok(Arbiter.fallbackText({ plan: 'hunting' }, 'not_started').includes(activity));
        assert.ok(Takeover.isJoinRequest(join));
        assert.ok(Party.isRequest(join));
        assert.equal(Language.formatAlternatives(['Meriel', 'Luna']),
            { pt: 'Meriel ou Luna', fr: 'Meriel ou Luna', es: 'Meriel o Luna' }[locale]);
        assert.equal(Language.intentText('Meriel, ' + follow, state.name), 'follow');
        assert.equal(Language.intentText(negative, state.name), negative);
        const lines = Speech.lines('town.equipment-market-selected', { seller: merchant, item });
        assert.ok(lines.length && lines.every(line => line.includes(item) && line.includes(merchant)));
        assert.ok(Speech.line('combat.foundTarget', { target: npc }).includes(npc));
        assert.ok(Voice.line('trade.sell', {}, { goods: item, town: 'Giran' }).includes(item));
        assert.ok(Language.speech('{0} is up on {1}.', 'Wind Walk', 'Meriel').includes('Wind Walk'));
    }
    for (const value of ['en', 'unsupported']) {
        config.speechLanguage = value;
        assert.ok(dialogueStyle().includes('in natural English,'));
        assert.equal(Remote.fallbackReply(state, {}, 'where?'), "Bot_Meriel here. I'm hunting near Cruma Tower.");
    }
} finally { config.speechLanguage = initial; }
console.log('Bot speech languages passed for ' + authored.size + ' authored lines and all four server settings.');
