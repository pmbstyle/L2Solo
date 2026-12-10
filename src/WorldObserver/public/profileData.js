(function (root, factory) {
    const view = factory(typeof module === 'object' && module.exports ? require('./i18n').text : root.observerText);
    if (typeof module === 'object' && module.exports) module.exports = view;
    else root.ProfileData = view;
}(typeof globalThis !== 'undefined' ? globalThis : this, function (observerText) {
    const escape = value => String(value ?? '').replace(/[&<>"']/g, char => ({
        '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#039;'
    })[char]);
    const number = value => value == null || !Number.isFinite(Number(value)) ? '—' : Number(value).toLocaleString(globalThis.WorldObserverI18n?.locale);
    const label = value => observerText(String(value || observerText('Unknown')).replaceAll('_', ' '));
    const source = value => ({ liquidate: observerText('Sell surplus items'), money: observerText('Hunt for income'), drop: observerText('Monster drops'), spoil: observerText('Spoil monsters'),
        market: observerText('Player market'), npc: observerText('NPC shop'), craft: observerText('Craft item'), warehouse: observerText('Withdraw from warehouse') })[value] || label(value);
    const item = row => row ? `<a class="inspector-link" href="/observer/database/items/${Number(row.selfId)}" data-app-route>${escape(row.name)}</a>` : observerText('Unknown');
    const tableItem = row => `<span class="observer-table-item">${row.iconUrl?.startsWith('/observer/item-icons/')
        ? `<img src="${escape(row.iconUrl)}" width="24" height="24" alt="" loading="lazy" decoding="async">` : ''}${item(row)}${row.event === 'christmas'
        ? `<span class="observer-item-event">${observerText('Christmas event')}</span>` : ''}</span>`;
    const wish = row => {
        if (row?.kind === 'enchant') {
            const level = row.qualifier == null || row.qualifier === '' ? NaN : Number(row.qualifier);
            return observerText('Enchant {0}', row.item ? item(row.item) : 'equipment')
                + (Number.isSafeInteger(level) && level > 0 ? (' ' + observerText('to +{0}', level)) : '');
        }
        const action = ({ stock: observerText('Restock'), henna: observerText('Install henna'), sa: observerText('Install special ability'),
            book: observerText('Learn skill'), level: observerText('Reach level'), care: observerText('Help character'), scores: observerText('Settle score') })[row?.kind];
        if (row?.item) return (action ? `${escape(action)} · ` : '') + item(row.item);
        return escape(action || label(row?.kind))
            + (row?.name || row?.reference ? `${row?.kind === 'stock' ? ' ' : ' · '}${escape(row.name || row.reference)}` : '');
    };
    const wholeNumber = new Intl.NumberFormat(globalThis.WorldObserverI18n?.locale || 'en-US', { maximumFractionDigits: 0 });
    const adena = value => value == null || !Number.isFinite(Number(value)) ? '—' : `${wholeNumber.format(Number(value))} <span class="economy-unit">A</span>`;
    const reason = value => ({ superseded: observerText('Replaced by a newer wish'), source_unavailable: observerText('No source available'),
        wish_focus: observerText('Waiting for the priority wish'), no_missing_craftable_upgrade: observerText('No craftable upgrades available'),
        insufficient_funds: observerText('Needs more adena') })[value] || null;
    const activityName = action => ({ hunting: action.funding ? observerText('Hunting for income') : observerText('Hunting for items'),
        shopping: observerText('Buying items'), selling: observerText('Selling surplus items'), crafting: observerText('Crafting an item'),
        improving: observerText('Improving equipment'), learning: observerText('Learning a skill'), restocking: observerText('Restocking supplies'),
        trading: observerText('Trading'), travelling: observerText('Travelling'), resting: observerText('Recovering') })[action.activity] || observerText('Preparing the next step');
    const wishIcon = row => `<span class="economy-wish-icon" aria-hidden="true">${row?.item?.iconUrl?.startsWith('/observer/item-icons/')
        ? `<img src="${escape(row.item.iconUrl)}" alt="" loading="lazy">` : '✦'}</span>`;
    const fact = (name, value) => `<div><dt>${escape(name)}</dt><dd>${value}</dd></div>`;
    const status = value => ({ complete: observerText('Checked'), active: observerText('In progress'), deferred: observerText('On hold') })[value] || observerText('Saved');
    function renderEconomy(economy, { spot = null } = {}) {
        if (!economy) return `<p class="muted-copy">${observerText('No economic plan available yet.')}</p>`;
        const focus = economy.focus, action = economy.selectedAction, money = economy.money;
        const target = economy.acquisitionGoal, equipment = economy.equipmentPlan;
        const spotName = spot && String(spot.id) === String(action?.spotId) && spot.name !== spot.id ? spot.name : null;
        const methodAddsDetail = action && ({ hunting: 'money', selling: 'liquidate', crafting: 'craft' })[action.activity] !== action.source;
        const actionFacts = action ? [
            methodAddsDetail ? fact(observerText('Method'), escape(source(action.source))) : '',
            action.item ? fact(observerText('Item needed'), item(action.item)) : '',
            action.amount > 0 ? fact(observerText('Quantity'), wholeNumber.format(action.amount)) : '',
            action.npcId ? fact('NPC', `<a href="/observer/database/npcs/${Number(action.npcId)}" data-app-route>${escape(target?.next?.npcId === action.npcId && target.next.npcName || `NPC #${Number(action.npcId)}`)}</a>`) : '',
            action.town ? fact(observerText('Town'), escape(action.town)) : '',
            spotName ? fact(observerText('Hunting area'), escape(spotName)) : '',
            action.recipeId ? fact(observerText('Recipe'), `#${Number(action.recipeId)}`) : '',
            action.estimatedPrice > 0 ? fact(observerText('Estimated cost'), adena(action.estimatedPrice)) : '',
            action.effortHours != null ? fact(observerText('Estimated time'), observerText('{0} h', Number(action.effortHours).toFixed(1))) : '',
            action.funding && action.shortfall != null ? fact(observerText('Still needed'), adena(action.shortfall)) : ''
        ].join('') : '';
        return `<section class="economy-profile" aria-label="${observerText('Economic plans')}">
            <header class="economy-heading"><h3>${observerText('Wishes & plans')}</h3><p>${observerText('What matters next, and how the bot plans to get it.')}</p></header>
            <div class="economy-plan-grid">
                <article class="economy-card economy-card--wish">
                    <span class="economy-eyebrow">${observerText('Priority wish')}</span>
                    <div class="economy-wish-heading">${wishIcon(focus)}<h4>${focus ? wish(focus) : observerText('No priority chosen yet')}</h4></div>
                    ${focus?.estimatedPrice != null ? `<div class="economy-price"><span>${observerText('Estimated cost')}</span><strong>${adena(focus.estimatedPrice)}</strong></div>` : ''}
                </article>
                <article class="economy-card">
                    <span class="economy-eyebrow">${observerText('Selected action')}</span>
                    <h4 class="economy-action-title">${action ? escape(activityName(action)) : observerText('Waiting for the next decision')}</h4>
                    ${action?.root ? `<p class="economy-action-target">${observerText('Working toward {0}', wish(action.root))}</p>` : ''}
                    ${actionFacts ? `<dl class="economy-facts">${actionFacts}</dl>` : !action ? `<p class="economy-note">${observerText('A chosen action will appear when the bot reviews its plan.')}</p>` : ''}
                    ${action?.spotId && !spotName ? `<details class="economy-location"><summary>${observerText('Hunting location')}</summary><p>${observerText('World cell')} <code>${escape(action.spotId)}</code></p></details>` : ''}
                </article>
            </div>
            ${target ? `<article class="economy-card economy-goal"><div><span class="economy-eyebrow">${observerText('Equipment goal')}</span><h4>${item(target.target)}</h4>
                ${target.next ? `<p class="economy-note">${escape(target.next.raidBoss ? observerText('Raid drop') : source(target.next.kind))}${target.next.npcName ? ` · ${escape(target.next.npcName)}` : ''}</p>` : ''}</div>
                <span class="economy-status">${escape(status(target.status))}</span></article>` : ''}
            ${equipment ? `<div class="economy-equipment"><span>${observerText('Equipment review')}</span><strong>${escape(status(equipment.status))}</strong>${reason(equipment.reason) ? `<span>${escape(reason(equipment.reason))}</span>` : ''}</div>` : ''}
            ${money ? `<article class="economy-card economy-money">
                <header class="economy-section-heading"><h4>${observerText('Adena & spending')}</h4><span>${observerText('Latest budget')}</span></header>
                <dl class="economy-money-metrics">${fact(observerText('Wallet'), adena(money.wallet))}${fact(observerText('Refill reserve'), adena(money.refillReserve))}
                    ${fact('Estimated income / hour', adena(money.adenaPerHour))}${money.firstUnfundedPrice > 0 ? fact(observerText('Next unfunded wish'), adena(money.firstUnfundedPrice)) : ''}</dl>
                ${money.funded.length ? `<div class="economy-budget"><div class="economy-budget-heading"><h5>${observerText('Planned purchases')}</h5><span>${observerText('Amounts are priorities only')}</span></div>
                    ${money.funded.map(row => `<div class="economy-budget-row"><span>${row.item ? item(row.item) : observerText('Other planned purchases')}</span><strong>${adena(row.cost)}</strong></div>`).join('')}</div>` : `<p class="economy-note">${observerText('No purchases budgeted yet.')}</p>`}
            </article>` : ''}
            ${economy.dormant.length ? `<article class="economy-card economy-deferred"><header class="economy-section-heading"><h4>${observerText('Deferred wishes')}</h4><span>${observerText('{0} waiting', economy.dormant.length)}</span></header>
                ${economy.dormant.map(row => `<div class="economy-deferred-row"><div><strong>${wish(row)}</strong><span>${escape(reason(row.reason) || observerText('Deferred'))}</span></div><span>${adena(row.estimatedPrice)}</span></div>`).join('')}</article>` : ''}
        </section>`;
    }
    const dateFormat = new Intl.DateTimeFormat(globalThis.WorldObserverI18n?.locale || 'en-US', { month: 'short', day: 'numeric', year: 'numeric', hour: 'numeric', minute: '2-digit' });
    const relativeFormat = new Intl.RelativeTimeFormat(globalThis.WorldObserverI18n?.locale || 'en-US', { numeric: 'auto' });
    const validTime = value => Number.isFinite(Number(value)) && Number(value) > 0 && !Number.isNaN(new Date(Number(value)).getTime());
    function timestamp(value) {
        if (!validTime(value)) return '—';
        const date = new Date(Number(value));
        return `<time datetime="${date.toISOString()}" title="${escape(date.toLocaleString(globalThis.WorldObserverI18n?.locale))}">${escape(dateFormat.format(date))}</time>`;
    }
    function age(value, reference) {
        if (!validTime(value) || !validTime(reference)) return '';
        const seconds = (Number(value) - Number(reference)) / 1000;
        const [unit, scale] = Math.abs(seconds) >= 86400 ? ['day', 86400] : Math.abs(seconds) >= 3600 ? ['hour', 3600] : ['minute', 60];
        return escape(relativeFormat.format(Math.trunc(seconds / scale), unit));
    }
    function renderPvp(data, { loading, ownerName }) {
        const totals = data.totals || {}, encounter = data.lastEncounter;
        // Background outcomes describe both sides; they do not identify who retreated or died.
        const result = ({ retreated: [observerText('Retreat'), observerText('A side withdrew from the encounter.')],
            killed: [observerText('Kill recorded'), observerText('The encounter ended with a casualty.')], defeated: [observerText('Side defeated'), observerText('One side had no fighters left.')],
            disengaged: [observerText('Disengaged'), observerText('Combat ended without a casualty.')], fighting: [observerText('Fighting'), observerText('The saved encounter was still in progress.')],
            pvp_expired: [observerText('Ended'), observerText('The encounter reached its time limit.')], pvp_interrupted: [observerText('Interrupted'), observerText('The encounter was interrupted.')] })[encounter?.outcome]
            || [label(encounter?.outcome), observerText('Saved background combat result.')];
        const enemies = data.enemies || [], incidents = data.incidents || [];
        const owner = escape(ownerName || observerText('this character'));
        return `<div class="pvp-profile">
            <header class="pvp-heading"><div><h3>${observerText('PvP & rivals')}</h3><p>${observerText('Combat totals and the opponents this character remembers.')}</p></div>
                <span class="pvp-updated" title="${data.source === 'live_actor' ? observerText('Live character state') : observerText('Saved character state')}">${loading ? observerText('Refreshing…') : observerText('Updated')} ${timestamp(data.generatedAt)}</span></header>
            <dl class="pvp-totals">${fact(observerText('PvP kills'), number(totals.pvp))}${fact(observerText('PK kills'), number(totals.pk))}${fact(observerText('Karma'), number(totals.karma))}</dl>
            <div class="pvp-detail-grid">
                <article class="pvp-card pvp-encounter"><h4>${observerText('Last background encounter')}</h4>
                    ${encounter ? `<strong class="pvp-outcome">${escape(result[0])}</strong><p>${escape(result[1])}</p>
                        <div class="pvp-encounter-date">${timestamp(encounter.at)}<span>${age(encounter.at, data.generatedAt)}</span></div>`
                    : `<p class="pvp-empty">${observerText('No background encounter recorded yet.')}</p>`}
                </article>
                <article class="pvp-card pvp-enemies"><header><h4>${observerText('Remembered enemies')}</h4><p>${observerText('Opponents who attacked or killed {0}.', owner)}</p></header>
                    ${enemies.length ? `<ul class="pvp-enemy-list">${enemies.map(row => `<li><div class="pvp-enemy-identity"><strong>${escape(row.name || observerText('Character #{0}', row.id))}</strong>
                        ${validTime(row.lastSeenAt) ? `<span>${observerText('Last incident {0}', timestamp(row.lastSeenAt))}</span>` : ''}</div>
                        <dl class="pvp-enemy-metrics">${fact(observerText('Deaths caused'), number(row.kills))}${fact(observerText('Attack records'), number(row.attacks))}</dl></li>`).join('')}</ul>
                        <p class="pvp-memory-note">${observerText('Up to 3 enemies remembered · attack records capped at 3 per enemy.')}</p>` : `<p class="pvp-empty">${observerText('No remembered enemies.')}</p>`}
                </article>
            </div>
            ${incidents.length ? `<article class="pvp-card"><h4>${observerText('Recent combat roles')}</h4><ul class="pvp-incident-list">${incidents.map(row => `<li><div><strong>${escape(({ aggression: observerText('Aggressor'), provoked: observerText('Provoked aggressor'), defense: observerText('Defender') })[row.responsibility] || label(row.responsibility))}</strong>
                ${row.opponentId ? `<span>${observerText('Against character #{0}', Number(row.opponentId))}</span>` : ''}</div>${timestamp(row.at)}</li>`).join('')}</ul></article>` : ''}
        </div>`;
    }
    function renderCollection(section, data, { loading = false, error = null, ownerName = '' } = {}) {
        const names = { inventory: observerText('Inventory'), warehouse: observerText('Personal warehouse'), skills: observerText('Learned skills'), pvp: 'PvP', board: observerText('Board listings') };
        let html = `<section class="inspector-block profile-data">${section === 'pvp' && data ? '' : `<h3>${names[section]}</h3>`}`;
        if (error) html += `<p class="detail-error">${observerText('Refresh failed: {0}', escape(error))}</p>`;
        if (!data) return html + `<p>${loading ? observerText('Loading…') : observerText('Open this tab to load data.')}</p>${error ? `<button type="button" data-profile-retry>${observerText('Retry')}</button>` : ''}</section>`;
        if (section === 'pvp') {
            html += renderPvp(data, { loading, ownerName });
        } else {
            html += `<p>${observerText('{0} · observed {1}{2}', escape(label(data.source)), escape(new Date(data.generatedAt).toLocaleTimeString(globalThis.WorldObserverI18n?.locale)), loading ? ' ' + observerText('· refreshing') : '')}</p>`;
            const columns = section === 'skills' ? [observerText('Skill'), observerText('Level'), observerText('Type')] : section === 'board' ? [observerText('Item'), observerText('Offer'), observerText('Town'), observerText('Units'), observerText('Price'), observerText('Execution')] : [observerText('Item'), observerText('Amount'), observerText('Enchant'), observerText('Equipped')];
            html += `<p>${number(data.total)} ${section === 'skills' ? observerText('learned skills') : 'entries'}</p><div class="profile-table-scroll"><table class="profile-data-table"><thead><tr>${columns.map(name => `<th>${name}</th>`).join('')}</tr></thead><tbody>`;
            html += data.rows.map(row => `<tr>${(section === 'skills' ? [escape(row.name || `#${row.selfId}`), number(row.level), row.passive ? observerText('Passive') : observerText('Active')]
                : section === 'board' ? [tableItem(row), `${escape(label(row.side))} · ${escape(label(row.kind))}`, escape(row.town), number(row.amount), `${number(row.price)} A`,
                    row.conditional ? observerText('Conditional · check at meeting') : row.custodyPolicy === 0 ? observerText('Reserved') : observerText('Check when trading')]
                : [tableItem(row), number(row.amount), row.enchant ? `+${number(row.enchant)}` : '—', row.equipped ? observerText('Yes') : '—']).map(value => `<td>${value}</td>`).join('')}</tr>`).join('') || `<tr><td colspan="${columns.length}">${observerText('No entries.')}</td></tr>`;
            html += '</tbody></table></div>';
            if (data.offset || data.hasMore) html += `<div class="profile-data-paging"><button type="button" data-profile-page="${Math.max(0, data.offset - data.limit)}" ${data.offset ? '' : 'disabled'}>${observerText('Previous')}</button><span>${number(data.offset + 1)}–${number(data.offset + data.rows.length)} / ${number(data.total)}</span><button type="button" data-profile-page="${data.offset + data.limit}" ${data.hasMore ? '' : 'disabled'}>${observerText('Next')}</button></div>`;
            if (section === 'board' && data.meetings?.length) html += `<h3>${observerText('Trade meetings')}</h3><ul>${data.meetings.map(row => `<li>#${Number(row.id)} · ${escape(label(row.state))} · ${escape(row.town)}${row.reason ? ` · ${escape(label(row.reason))}` : ''}</li>`).join('')}</ul>`;
        }
        return html + (error ? `<button type="button" data-profile-retry>${observerText('Retry')}</button>` : '') + '</section>';
    }
    return { renderEconomy, renderCollection };
}));
