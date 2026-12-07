(function exposeCastleSieges(root) {
    const { escapeHtml } = root.WorldObserverFormat;
    const Router = root.WorldObserverSpaRouter;
    const dateFormat = new Intl.DateTimeFormat(globalThis.WorldObserverI18n?.locale || 'en', {
        month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit', timeZoneName: 'short'
    });
    const adenaFormat = new Intl.NumberFormat(globalThis.WorldObserverI18n?.locale || 'en');
    const sides = [
        ['attacker', observerText('Attackers'), observerText('Registered attackers')],
        ['defender', observerText('Defenders'), observerText('Approved defenders')],
        ['pending', observerText('Unapproved defender requests')]
    ];
    const refreshMs = 10000;
    const requestTimeoutMs = 8000;

    function countdown(remainingMs) {
        const seconds = Math.max(0, Math.ceil(remainingMs / 1000));
        const days = Math.floor(seconds / 86400);
        const hours = Math.floor(seconds / 3600) % 24;
        const minutes = Math.floor(seconds / 60) % 60;
        const pad = value => String(value).padStart(2, '0');
        return observerText('{0}{1}h {2}m {3}s', days ? (observerText('{0}d', days) + ' ') : '', pad(hours), pad(minutes), pad(seconds % 60));
    }

    function clanLink(clan) {
        if (!clan.name) return observerText('Clan #{0}', Number(clan.id));
        return `<a href="${Router.href({ name: 'clans', id: clan.id })}">${escapeHtml(clan.name)}</a>`;
    }

    function registrations(entries, active) {
        if (!entries.length) return `<p class="castle-siege-empty">${observerText('No clans registered.')}</p>`;
        return sides.map(([side, activeLabel, scheduledLabel = activeLabel]) => {
            const names = entries.filter(clan => clan.side === side);
            if (!names.length) return '';
            const label = active ? activeLabel : scheduledLabel;
            return `<div class="castle-siege-registrations"><h3>${label}</h3><ul>${names.map(clan => `<li>${clanLink(clan)}</li>`).join('')}</ul></div>`;
        }).join('');
    }

    function siegeTimer(label, timestamp) {
        const deadline = new Date(timestamp);
        return `<div>
            <span>${label}</span>
            <strong data-siege-deadline="${timestamp}" role="timer"></strong>
            <time datetime="${deadline.toISOString()}">${escapeHtml(dateFormat.format(deadline))}</time>
        </div>`;
    }

    function castleCard(castle) {
        const status = castle.active ? observerText('In progress') : castle.registrationOpen ? observerText('Registration open') : observerText('Registration closed');
        return `<article class="overview-card castle-siege-card${castle.active ? ' is-active' : ''}">
            <header><h2>${observerText('{0} Castle', escapeHtml(castle.name))}</h2><span class="castle-siege-status">${status}</span></header>
            <div class="castle-siege-timing">
                ${castle.active ? siegeTimer(observerText('Siege ends in'), castle.endsAt) : ''}
                ${siegeTimer(observerText('Next siege in'), castle.nextSiegeAt)}
            </div>
            <dl class="castle-siege-facts">
                <div><dt>${observerText('Castle owner')}</dt><dd>${castle.owner ? clanLink(castle.owner) : observerText('NPC garrison')}</dd></div>
                <div><dt>${observerText('Tax rate')}</dt><dd>${Number(castle.taxRate)}%</dd></div>
                <div><dt>${observerText('Treasury')}</dt><dd>${observerText('{0} Adena', adenaFormat.format(castle.treasury))}</dd></div>
                <div><dt>${observerText('Tax income (24h)')}</dt><dd>${observerText('{0} Adena', adenaFormat.format(castle.taxIncome24h))}</dd></div>
            </dl>
            ${registrations(castle.registrations, castle.active)}
        </article>`;
    }

    function create(host) {
        const message = host.querySelector('[data-siege-message]');
        const list = host.querySelector('[data-siege-list]');
        let timer;
        let controller;
        let lastRequestAt = -Infinity;
        let clockOffset = 0;
        let signature = '';

        function updateCountdowns() {
            const now = performance.now() + clockOffset;
            for (const target of list.querySelectorAll('[data-siege-deadline]')) {
                const value = countdown(Number(target.dataset.siegeDeadline) - now);
                if (target.textContent !== value) target.textContent = value;
            }
        }

        async function refresh() {
            const request = new AbortController();
            const timeout = setTimeout(() => request.abort(), requestTimeoutMs);
            controller = request;
            lastRequestAt = performance.now();
            try {
                const response = await fetch('/observer/api/sieges', { signal: request.signal });
                if (!response.ok) throw new Error(observerText('Siege data is unavailable'));
                const { enabled, serverTime, castles } = await response.json();
                if (controller !== request) return;
                clockOffset = serverTime - performance.now();
                const nextSignature = JSON.stringify([enabled, castles]);
                if (signature !== nextSignature) {
                    list.innerHTML = castles.map(castleCard).join('');
                    signature = nextSignature;
                }
                message.textContent = enabled ? '' : observerText('Castle sieges are disabled.');
                updateCountdowns();
            } catch {
                if (controller === request) {
                    message.textContent = signature ? observerText('Live update unavailable. Retrying…') : observerText('Could not load siege data. Retrying…');
                }
            } finally {
                clearTimeout(timeout);
                if (controller === request) controller = null;
            }
        }

        function tick() {
            if (document.hidden) return;
            updateCountdowns();
            if (!controller && performance.now() - lastRequestAt >= refreshMs) refresh();
        }

        function show(visible) {
            if (host.hidden === !visible) return;
            host.hidden = !visible;
            if (visible) {
                if (!signature) message.textContent = observerText('Loading siege data…');
                lastRequestAt = -Infinity;
                tick();
                timer = setInterval(tick, 1000);
            } else {
                clearInterval(timer);
                controller?.abort();
                controller = null;
            }
        }

        return { show };
    }

    root.WorldObserverCastleSieges = { create };
}(window));
