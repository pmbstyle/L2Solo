const assert = require('assert');

const UiLanguage = require('../src/WorldObserver/public/uiLanguage');

assert.strictEqual(UiLanguage.label('reason', 'clan_equipment_market'), 'Buying clan gear');
assert.strictEqual(UiLanguage.label('reason', 'party_not_ready'), 'Party not ready');
assert.strictEqual(UiLanguage.label('event', 'action_succeeded'), 'Action completed');
assert.strictEqual(UiLanguage.label('status', 'executing'), 'In progress');
assert.strictEqual(UiLanguage.label('plan', 'goal_plan'), 'Goal planning');
assert.strictEqual(UiLanguage.label('strategy', 'direct_drop'), 'Direct drop');
assert.strictEqual(UiLanguage.label('reason', 'future_runtime_code'), 'Future runtime code',
    'unknown runtime codes must still be readable');
assert.strictEqual(UiLanguage.humanize('partyWait'), 'Party wait');
assert.strictEqual(UiLanguage.humanize('Hound Dog of Hallate fields'), 'Hound Dog of Hallate fields',
    'already readable world names must preserve their casing');
assert.strictEqual(UiLanguage.humanize('EXP'), 'EXP');
assert.strictEqual(UiLanguage.label('reason', null), '—');

const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const publicDir = path.join(__dirname, '..', 'src', 'WorldObserver', 'public');
const source = name => fs.readFileSync(path.join(publicDir, name + '.js'), 'utf8');
const element = (tagName, ...childNodes) => ({ nodeType: 1, tagName, childNodes, hasAttribute: () => false });

for (const language of ['en', 'pt', 'fr', 'es', 'invalid']) {
    const preferences = new Map([['observer.language', language]]);
    const heading = { nodeType: 3, nodeValue: '  Characters\n' };
    const template = element('TEMPLATE');
    template.content = { childNodes: [heading] };
    const meta = Object.assign(element('META'), { content: 'width=device-width' });
    const documentElement = element('HTML', element('HEAD', meta), element('BODY', template));
    let reloads = 0;
    const context = vm.createContext({
        localStorage: { getItem: key => preferences.get(key), setItem: (key, value) => preferences.set(key, value) },
        location: { reload() { reloads += 1; } }, document: { documentElement }
    });
    for (const name of ['messages', 'i18n', 'uiLanguage', 'profileData']) vm.runInContext(source(name), context);
    const { WorldObserverI18n: i18n, WorldObserverMessages: catalogs, ProfileData } = context;
    const selected = language === 'invalid' ? 'en' : language;
    assert.strictEqual(i18n.language, selected);
    assert.strictEqual(i18n.locale, selected === 'pt' ? 'pt-BR' : selected);
    assert.strictEqual(i18n.text('Characters'), { en: 'Characters', pt: 'Personagens', fr: 'Personnages', es: 'Personajes' }[selected]);
    assert.strictEqual(heading.nodeValue, '  ' + i18n.text('Characters') + '\n');
    assert.strictEqual(documentElement.lang, i18n.locale);
    assert.strictEqual(i18n.serverMessage('Hunting Shield'), i18n.text('Hunting {0}', 'Shield'));
    assert.strictEqual(i18n.serverMessage('Casting Wind'), i18n.text('Casting {0}', 'Wind'));
    const blockedTrip = 'Warehouse unreachable. Weight limit reached. The drop is on the ground.';
    const tripParts = blockedTrip.match(/[^.]+\./g).map(part => part.trim());
    if (selected !== 'en') {
        for (const part of tripParts) assert.ok(Object.hasOwn(catalogs[selected], part));
        assert.notEqual(i18n.text('Deposit failed. Remaining loot is in the inventory.'),
            i18n.text('Warehouse full. Remaining loot is in the inventory.'));
    }
    assert.strictEqual(i18n.serverMessage(blockedTrip), tripParts.map(part => i18n.text(part)).join(' '));
    for (const section of ['inventory', 'skills']) {
        const html = ProfileData.renderCollection(section, { rows: [{ name: 'Shield', selfId: 1, amount: 1, level: 1 }], total: 1 });
        assert.ok(html.includes('>Shield<'), 'C4 names must survive collisions with translated UI labels');
        assert.ok(html.includes(i18n.text(section === 'skills' ? 'Skill' : 'Item')));
    }
    i18n.setLanguage(selected === 'es' ? 'fr' : 'es');
    assert.strictEqual(reloads, 1);
    assert.strictEqual(preferences.get('observer.language'), selected === 'es' ? 'fr' : 'es');

    if (language === 'en') {
        const keys = Object.keys(catalogs.pt).sort();
        for (const catalog of Object.values(catalogs)) {
            assert.deepStrictEqual(Object.keys(catalog).sort(), keys);
            for (const [message, translation] of Object.entries(catalog)) {
                assert.ok(translation.trim() && !/[▁<>]/u.test(translation), message);
                assert.deepStrictEqual(translation.match(/\{\d+\}/g)?.sort(), message.match(/\{\d+\}/g)?.sort(), message);
            }
        }
        for (const file of fs.readdirSync(publicDir).filter(file => file.endsWith('.html'))) {
            const html = fs.readFileSync(path.join(publicDir, file), 'utf8');
            assert.ok(html.indexOf('/observer/messages.js') > 0 && html.indexOf('/observer/messages.js') < html.indexOf('/observer/i18n.js'));
            assert.ok(html.indexOf('/observer/i18n.js') < html.indexOf('/observer/appShell.js'));
        }
    }
}

console.log('World observer UI language checks passed');
