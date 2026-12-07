'use strict';

let language = 'en';
let logTimeFormat = new Intl.DateTimeFormat(language, { timeStyle: 'medium', hour12: false });
let catalog = { messages: {}, fields: {} };
function t(source, values) {
    const text = Object.hasOwn(catalog.messages, source) ? catalog.messages[source] : source;
    if (!values) return text;
    return text.replace(/\{(\w+)\}/g, (match, key) => values[key] ?? match);
}

// Retain the original template text nodes so translating a label preserves its
// icons and form controls. Live values and externally supplied content are rendered separately.
const staticText = [];
const walker = document.createTreeWalker(document.documentElement, NodeFilter.SHOW_TEXT);
while (walker.nextNode()) {
    const node = walker.currentNode;
    if (node.textContent.trim() && !node.parentElement.closest('script, style, svg, #language')) {
        staticText.push([node, node.textContent]);
    }
}
const staticAttributes = [];
for (const attribute of ['aria-label', 'placeholder', 'alt']) {
    for (const node of document.querySelectorAll(`[${attribute}]`)) {
        staticAttributes.push([node, attribute, node.getAttribute(attribute)]);
    }
}
// Older servers and helpers return formatted English messages over IPC.
let messagePatterns = [];
function applyPreferences(preferences) {
    language = preferences.language;
    logTimeFormat = new Intl.DateTimeFormat(language, { timeStyle: 'medium', hour12: false });
    catalog = preferences.catalog;
    messagePatterns = Object.entries(catalog.formatted || {}).map(([template, translation]) => {
        const parts = template.split(/(\{\w+\})/);
        const pattern = parts.map((part, index) => index % 2 ? `(?<${part.slice(1, -1)}>.+?)` : RegExp.escape(part)).join('');
        return [new RegExp('^' + pattern + '$'), translation];
    });
    document.documentElement.lang = language;
    document.getElementById('theme').value = preferences.theme;
    document.getElementById('language').value = language;
    for (const [node, original] of staticText) {
        if (node.isConnected) node.textContent = original.replace(original.trim(), () => t(original.trim()));
    }
    for (const [node, attribute, original] of staticAttributes) node.setAttribute(attribute, t(original));
}
