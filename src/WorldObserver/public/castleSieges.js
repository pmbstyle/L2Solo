(function exposeCastleSieges(root) {
    const { escapeHtml } = root.WorldObserverFormat;
    const Router = root.WorldObserverSpaRouter;
    const dateFormat = new Intl.DateTimeFormat('en', {
        month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit', timeZoneName: 'short'
    });
    const adenaFormat = new Intl.NumberFormat('en');
    const sides = [
        ['attacker', 'Attackers', 'Registered attackers'],
        ['defender', 'Defenders', 'Approved defenders'],
        ['pending', 'Unapproved defender requests']
    ];
    const refreshMs = 10000;
    const requestTimeoutMs = 8000;

    function countdown(remainingMs) {
        const seconds = Math.max(0, Math.ceil(remainingMs / 1000));
        const days = Math.floor(seconds / 86400);
        const hours = Math.floor(seconds / 3600) % 24;
        const minutes = Math.floor(seconds / 60) % 60;
        const pad = value => String(value).padStart(2, '0');
        return `${days ? `${days}d ` : ''}${pad(hours)}h ${pad(minutes)}m ${pad(seconds % 60)}s`;
    }

    function clanLink(clan) {
        if (!clan.name) return `Clan #${Number(clan.id)}`;
        return `<a href="${Router.href({ name: 'clans', id: clan.id })}">${escapeHtml(clan.name)}</a>`;
    }

    function registrations(entries, active) {
        if (!entries.length) return '<p class="castle-siege-empty">No clans registered.</p>';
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
        const status = castle.active ? 'In progress' : castle.registrationOpen ? 'Registration open' : 'Registration closed';
        return `<article class="overview-card castle-siege-card${castle.active ? ' is-active' : ''}">
            <header><h2>${escapeHtml(castle.name)} Castle</h2><span class="castle-siege-status">${status}</span></header>
            <div class="castle-siege-timing">
                ${castle.active ? siegeTimer('Siege ends in', castle.endsAt) : ''}
                ${siegeTimer('Next siege in', castle.nextSiegeAt)}
            </div>
            <dl class="castle-siege-facts">
                <div><dt>Castle owner</dt><dd>${castle.owner ? clanLink(castle.owner) : 'NPC garrison'}</dd></div>
                <div><dt>Tax rate</dt><dd>${Number(castle.taxRate)}%</dd></div>
                <div><dt>Treasury</dt><dd>${adenaFormat.format(castle.treasury)} Adena</dd></div>
                <div><dt>Tax income (24h)</dt><dd>${adenaFormat.format(castle.taxIncome24h)} Adena</dd></div>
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
                if (!response.ok) throw new Error('Siege data is unavailable');
                const { enabled, serverTime, castles } = await response.json();
                if (controller !== request) return;
                clockOffset = serverTime - performance.now();
                const nextSignature = JSON.stringify([enabled, castles]);
                if (signature !== nextSignature) {
                    list.innerHTML = castles.map(castleCard).join('');
                    signature = nextSignature;
                }
                message.textContent = enabled ? '' : 'Castle sieges are disabled.';
                updateCountdowns();
            } catch {
                if (controller === request) {
                    message.textContent = signature ? 'Live update unavailable. Retrying…' : 'Could not load siege data. Retrying…';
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
                if (!signature) message.textContent = 'Loading siege data…';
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
