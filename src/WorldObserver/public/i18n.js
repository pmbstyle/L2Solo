(function installObserverLanguage(root) {
    'use strict';

    const languages = { en: 'English', pt: 'Português', fr: 'Français', es: 'Español' };
    const locales = { en: 'en', pt: 'pt-BR', fr: 'fr', es: 'es' };
    const storageKey = 'observer.language';
    const messages = root.WorldObserverMessages || {};
    const commonJS = typeof module === 'object' && module.exports;
    let language;
    if (!commonJS) {
        try { language = root.localStorage?.getItem(storageKey); } catch (_) { /* Storage can be disabled. */ }
    }
    if (!Object.hasOwn(languages, language)) language = 'en';

    function text(message, ...values) {
        if (typeof message !== 'string') return message;
        const translated = messages[language]?.[message];
        const pattern = typeof translated === 'string' ? translated : message;
        return values.length ? pattern.replace(/\{(\d+)\}/g, (_, i) => String(values[i])) : pattern;
    }

    // These server messages contain an entity name or a count. Translate only their fixed wording.
    const activities = ['Hunting ', 'Travelling to ', 'In party with ', 'Visiting buffer ', 'Casting ',
        'Following a town route to ', 'Buying from ', 'Selling to ', 'Visiting the Newbie Guide in '];
    function serverMessage(message) {
        if (!message || language === 'en') return message;
        if (Object.hasOwn(messages[language] || {}, message)) return text(message);
        const prefix = activities.find(start => message.startsWith(start));
        if (prefix) return text(prefix + '{0}', message.slice(prefix.length));
        const level = /^Reach clan level (\d+)$/.exec(message);
        if (level) return text('Reach clan level {0}', level[1]);
        const upgrades = /^Complete (\d+) member upgrades$/.exec(message);
        if (upgrades) return text('Complete {0} member upgrades', upgrades[1]);
        const members = /^Build a (\d+) member core(?:; needed: (.+))?$/.exec(message);
        if (members) return members[2] ? text('Build a {0} member core; needed: {1}', members[1],
            members[2].split(', ').map(role => text(role[0].toUpperCase() + role.slice(1))).join(', '))
            : text('Build a {0} member core', members[1]);
        const treasury = /^Save ([\d,]+) Adena before discretionary purchases$/.exec(message);
        if (treasury) return text('Save {0} Adena before discretionary purchases',
            Number(treasury[1].replaceAll(',', '')).toLocaleString(locales[language]));
        return message.split(/(?<=\.) +/).map(sentence => text(sentence)).join(' ');
    }

    function setLanguage(code) {
        if (!Object.hasOwn(languages, code) || code === language) return;
        try { root.localStorage.setItem(storageKey, code); }
        catch (_) { return; }
        root.location.reload();
    }

    // This runs before any live data is rendered, including content inside HTML templates.
    function translateDocument(element) {
        if (element.nodeType === 3) {
            const original = element.nodeValue;
            const key = original.trim().replace(/\s+/g, ' ');
            const localized = text(key);
            if (localized !== key) element.nodeValue = original.replace(/\S[\s\S]*\S|\S/, () => localized);
            return;
        }
        if (element.nodeType !== 1 || ['SCRIPT', 'STYLE'].includes(element.tagName)) return;
        if (element.tagName === 'OPTION' && !element.hasAttribute('value')) element.value = element.textContent;
        for (const attribute of ['aria-label', 'title', 'alt', 'placeholder']) {
            if (element.hasAttribute(attribute)) element.setAttribute(attribute, text(element.getAttribute(attribute)));
        }
        const container = element.tagName === 'TEMPLATE' ? element.content : element;
        for (const child of container.childNodes) translateDocument(child);
    }

    const api = { language, languages, locale: locales[language], text, serverMessage, setLanguage };
    if (commonJS) { module.exports = api; return; }
    root.WorldObserverI18n = api;
    root.observerText = text;
    if (root.document) {
        root.document.documentElement.lang = api.locale;
        if (language !== 'en') translateDocument(root.document.documentElement);
    }
}(globalThis));
