(function expose(root, factory) {
    const api = factory(typeof module === 'object' && module.exports ? require('./i18n').text : root.observerText);
    if (typeof module === 'object' && module.exports) module.exports = api;
    else root.WorldObserverRelationships = api;
}(typeof globalThis !== 'undefined' ? globalThis : this, function (observerText) {
    const labels = { friendly: observerText('Friendly'), familiar: observerText('Familiar'), wary: observerText('Wary'), hostile: observerText('Hostile'), unknown: observerText('Unfamiliar') };
    const reasons = { hunted_together: observerText('Hunted with me'), helped_in_combat: observerText('Helped me in combat'), healed: observerText('Healed me'),
        resurrected: observerText('Resurrected me'), resources_received: observerText('Shared resources with me'), mob_contested: observerText('Contested my mob'),
        attacked: observerText('Attacked me'), killed: observerText('Killed me'), aided_opponent: observerText('Helped my opponent') };
    const escape = value => String(value ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
    const number = value => Math.abs(Number(value) || 0) < 0.05 ? '0' : Number(value).toFixed(1).replace(/\.0$/, '');
    const signed = value => (value >= 0.05 ? '+' : '') + number(value);
    function category(row) {
        return ['hostile', 'wary'].includes(row.disposition) || row.personal.fear >= 0.5 ? 'tension'
            : row.disposition === 'friendly' ? 'friendly' : 'familiar';
    }
    function strength(row) {
        const p = row.personal;
        return Math.max(Math.abs(p.affinity), Math.abs(p.trust), p.hostility, p.fear);
    }
    function render(view, { ownerName = observerText('This bot'), filter = 'all', expanded = false, relative = () => '' } = {}) {
        if (!view?.ready) return `<p class="relationship-note">${observerText('Relationship memory is not available yet.')}</p>`;
        const rows = [...view.relations].sort((a, b) =>
            (category(b) === 'tension') - (category(a) === 'tension') || strength(b) - strength(a) || a.targetId - b.targetId);
        const selected = rows.filter(r => filter === 'all' || category(r) === filter);
        const filters = [['all', observerText('All')], ['friendly', observerText('Friendly')], ['tension', observerText('Tension')]].map(([key, label]) => {
            const count = rows.filter(r => key === 'all' || category(r) === key).length;
            return `<button type="button" data-relationship-filter="${key}" aria-pressed="${filter === key}">${label} <span>${count}</span></button>`;
        }).join('');
        const cards = (expanded ? selected : selected.slice(0, 6)).map(row => {
            const name = escape(row.name), kind = ['bot', 'player'].includes(row.actorKind) ? row.actorKind : null;
            const identity = kind ? `<a class="inspector-link" href="/observer/actors/${kind}/${Number(row.targetId)}" data-relationship-id="${Number(row.targetId)}" data-relationship-kind="${kind}">${name}</a>` : `<span>${name}</span>`;
            const personal = row.personal, clan = row.clan;
            const influence = !clan?.id ? observerText('No clan affiliation') : !clan.ready ? observerText('Clan memory unavailable')
                : observerText('Clan influence: trust {0} · hostility {1}', signed((clan.effective?.trust || 0) - personal.trust), signed((clan.effective?.hostility || 0) - personal.hostility));
            return `<article class="relationship-row ${category(row)}">
                <div class="relationship-heading">${identity}<span class="relationship-stance ${escape(row.disposition)}">${escape(labels[row.disposition] || observerText('Familiar'))}</span></div>
                <div class="relationship-scores">${observerText('Warmth {0} · Trust {1} · Hostility {2}{3}', number(personal.affinity), number(personal.trust), number(personal.hostility), personal.fear >= 0.05 ? (' ' + observerText('· Fear {0}', number(personal.fear))) : '')}</div>
                <div class="relationship-clan">${row.sameClan ? observerText('Same clan ·') + ' ' : ''}${influence}</div>
                <ul class="relationship-reasons">${row.reasons.map(r => `<li><span>${escape(reasons[r.type] || observerText('Remembered interaction'))}</span><time title="${escape(new Date(r.at).toISOString())}">${escape(relative(r.at))}</time></li>`).join('')}</ul>
            </article>`;
        }).join('');
        return `<p class="relationship-note">${observerText('{0} → others. Feelings may not be mutual.', escape(ownerName))}</p>
            <div class="relationship-filters" aria-label="${observerText('Filter relationships')}">${filters}</div>
            ${rows.length ? `<div class="relationship-list">${cards || `<p class="relationship-note">${observerText('No remembered relationships in this group.')}</p>`}</div>` : `<p class="relationship-note">${observerText('No personal encounters remembered yet.')}</p>`}
            ${selected.length > 6 ? `<button type="button" class="relationship-more" data-relationship-expand>${expanded ? observerText('Show fewer') : observerText('Show all {0}', selected.length)}</button>` : ''}`;
    }
    return { render, category };
}));
