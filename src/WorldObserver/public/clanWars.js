(function expose(root, factory) {
    const api = factory(typeof module === 'object' && module.exports ? require('./i18n').text : root.observerText);
    if (typeof module === 'object' && module.exports) module.exports = api;
    else root.WorldObserverClanWars = api;
}(typeof globalThis !== 'undefined' ? globalThis : this, function (observerText) {
    const escape = value => String(value ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
    const labels = { mutual: observerText('At war'), outgoing: observerText('Declared war'), incoming: observerText('Incoming declaration') };
    const phases = { assembling: observerText('Gathering the party'), traveling: observerText('Traveling to the target'), searching: observerText('Searching the area'),
        engaging: observerText('Engaging the enemy'), fighting: observerText('Fighting'), holding: observerText('Holding the spot'), returning: observerText('Returning home') };
    const reasons = { accept_war: observerText('Answering a war declaration'), repeated_clan_aggression: observerText('Repeated aggression against the clan'),
        conflict_cooled: observerText('The conflict has cooled'), war_losses: observerText('Repeated military losses'), war_casualties: observerText('Heavy clan casualties'), manual: observerText('Clan command'), clan_dissolved: observerText('Clan dissolved') };
    const outcomes = { assembled: observerText('War party formed'), spot_cleared: observerText('Enemy spot cleared'), losses: observerText('Retreat after losses'),
        time_limit: observerText('Expedition time elapsed'), war_ended: observerText('War ended; returning home'), roster_changed: observerText('Party changed; returning home') };
    const assemblyReasons = { waiting_slot: observerText('Waiting for a shared party slot'), party_capacity_wait: observerText('Waiting for a shared party slot'),
        waiting_budget: observerText('Waiting for server capacity'), forming: observerText('Forming the party'), member_busy: observerText('Member busy; retrying'),
        roster_changed: observerText('Rechecking the roster'), formation_retry: observerText('Retrying formation'), roster_not_ready: observerText('Waiting for a healer and two fighters'),
        no_fresh_intel: observerText('Waiting for a fresh enemy sighting'), operation_capacity: observerText('All military operation slots are occupied'),
        operation_cooldown: observerText('Resting before another expedition'), ready: observerText('Roster ready; waiting in the military queue') };
    function relations(snapshot, clanId) {
        const rows = snapshot?.declarations || [], own = Number(clanId), targets = new Set();
        for (const row of rows) if (row.active === 1) {
            if (row.fromClanId === own) targets.add(row.toClanId);
            if (row.toClanId === own) targets.add(row.fromClanId);
        }
        return [...targets].map(id => {
            const outgoing = rows.find(r => r.fromClanId === own && r.toClanId === id && r.active === 1);
            const incoming = rows.find(r => r.toClanId === own && r.fromClanId === id && r.active === 1);
            return { id, status: outgoing && incoming ? 'mutual' : outgoing ? 'outgoing' : 'incoming',
                since: Math.max(outgoing?.declaredAt || 0, incoming?.declaredAt || 0) };
        }).sort((a, b) => (b.status === 'mutual') - (a.status === 'mutual') || a.id - b.id);
    }
    function summary(snapshot, clanId) {
        if (!snapshot) return null;
        const rows = relations(snapshot, clanId), mutual = rows.filter(r => r.status === 'mutual').length;
        return { mutual, pending: rows.length - mutual, total: rows.length,
            label: mutual ? observerText('At war · {0}', mutual) : rows.length ? observerText('Declarations · {0}', rows.length) : observerText('At peace'),
            tone: mutual ? 'mutual' : rows.length ? 'pending' : 'peace' };
    }
    function render(snapshot, clanId, { clans = [], error = null, relative = () => '', time = () => '', now = Date.now() } = {}) {
        if (!snapshot) return `<p class="clan-war-note" role="status">${error ? observerText('War data is unavailable. The next update will retry.') : observerText('Loading diplomacy and expeditions…')}</p>`;
        const own = Number(clanId), names = new Map([...clans, ...(snapshot.clans || [])].map(c => [Number(c.id), c.name]));
        const name = id => names.get(Number(id)) || observerText('Clan {0}', Number(id));
        const link = id => `<a href="/observer/clans/${Number(id)}" data-war-clan-id="${Number(id)}">${escape(name(id))}</a>`;
        const rows = relations(snapshot, own), brief = summary(snapshot, own);
        const operations = (snapshot.campaigns?.operations || []).filter(op => op.clanId === own || op.enemyClanId === own);
        const plan = snapshot.campaigns?.plans?.find(p => p.clanId === own), decision = plan?.lastDecision;
        const queued = snapshot.campaigns?.assembly?.queue?.find(r => r.clanId === own);
        const readiness = snapshot.campaigns?.assembly?.readiness?.find(r => r.clanId === own);
        const age = at => `<time title="${escape(time(at))}">${escape(relative(at))}</time>`;
        const until = at => { const seconds = Math.max(1, Math.ceil((at - now) / 1000));
            return seconds < 60 ? observerText('in {0}s', seconds) : observerText('in {0}m', Math.ceil(seconds / 60)); };
        const recent = (snapshot.events || []).filter(e => e.fromClanId === own || e.toClanId === own).slice(0, 6);
        return `<div class="clan-war-heading"><div><span class="section-kicker">${observerText('Diplomacy &amp; expeditions')}</span><h4>${observerText('Clan wars')}</h4></div><span class="clan-war-badge ${brief.tone}">${brief.label}</span></div>
            ${error ? `<p class="clan-war-note is-stale" role="status">${observerText('Update failed. Showing the last received war state.')}</p>` : ''}
            ${snapshot.enabled === false || snapshot.campaigns?.active !== true ? `<p class="clan-war-note">${observerText('Autonomous military planning is paused. Formal declarations remain in effect.')}</p>` : ''}
            <div class="clan-war-relations">${rows.length ? rows.map(r => `<article class="clan-war-relation ${r.status}"><div>${link(r.id)}<span class="clan-war-badge ${r.status}">${labels[r.status]}</span></div><p>${r.status === 'mutual' ? observerText('Both clans have declared war.') : r.status === 'outgoing' ? observerText('The other clan has not declared back.') : observerText('This clan has not declared back.')}</p>${r.since ? age(r.since) : ''}</article>`).join('') : `<p class="clan-war-note">${observerText('No active war declarations.')}</p>`}</div>
            ${decision ? `<p class="clan-war-decision"><strong>${decision.accepted ? decision.action === 'withdraw' ? observerText('Withdrew war') : decision.reason === 'accept_war' ? observerText('Accepted war') : observerText('Declared war') : observerText('Decision deferred')}</strong> · ${link(decision.targetClanId)}<span>${escape(reasons[decision.reason] || observerText('Clan diplomatic review'))} · ${escape(relative(decision.at))}</span></p>` : ''}
            ${Object.entries(plan?.ceasefires || {}).filter(([, pause]) => pause.until > now).map(([id, pause]) => `<p class="clan-war-note">${observerText('Cooling off against {0} · {1}', link(id), escape(time(pause.until)))}<br>${observerText('New declarations can still be answered.')}</p>`).join('')}
            ${(plan?.warPressure || []).map(p => `<p class="clan-war-note">${observerText('Last hour against {0}: {1} deaths across {2} members · {3} enemy kills', link(p.enemyClanId), Number(p.losses), Number(p.victims), Number(p.kills))}</p>`).join('')}
            ${plan?.lossResponse?.until > now ? `<p class="clan-war-note"><strong>${plan.lossResponse.action === 'counterattack' ? observerText('Preparing a counterattack') : observerText('Seeking to end the war')}</strong> · ${link(plan.lossResponse.enemyClanId)}${plan.lossResponse.action === 'counterattack' ? `<br>${observerText('Expedition cooldown reduced; a fresh sighting and a ready roster are still required.')}` : ''}</p>` : ''}
            <div class="clan-war-operation-heading"><strong>${observerText('Expeditions')}</strong><span>${observerText('{0} active', operations.length)}</span></div>
            ${queued ? `<p class="clan-war-note"><strong>${observerText('Roster ready · {0} members', Number(queued.members))}</strong> → ${link(queued.enemyClanId)}<br>${observerText('{0} · Priority held since {1}', escape(assemblyReasons[queued.reason] || observerText('Waiting for formation')), escape(time(queued.queuedAt)))}</p>`
                : readiness && readiness.reason !== 'operation_active' ? `<p class="clan-war-note">${escape(assemblyReasons[readiness.reason] || observerText('Military readiness is being checked'))}</p>` : ''}
            <div class="clan-war-operations">${operations.length ? operations.map(op => `<article class="clan-war-operation${op.clanId !== own ? ' is-incoming' : ''}"><div class="clan-war-operation-title"><strong>${link(op.clanId)} → ${link(op.enemyClanId)}</strong><span>${escape(phases[op.phase || op.status] || observerText('On expedition'))}</span></div><p>${op.clanId !== own ? observerText('Incoming raid') : op.kind === 'defend_spot' ? observerText('Defend a farm spot') : observerText('Raid an enemy farm')} · ${Number.isInteger(op.livingMembers) ? observerText('{0}/{1} members alive', op.livingMembers, (op.memberIds || []).length) : observerText('{0} members', (op.memberIds || []).length)}</p><div class="clan-war-destination"><span>${escape(op.phase === 'returning' ? op.homeName || observerText('Home farm spot') : op.targetName || observerText('Witnessed enemy location'))}</span><small>${op.arrivalAt > now ? observerText('Arrival {0}', until(op.arrivalAt)) : op.expiresAt > now ? observerText('Order ends {0}', until(op.expiresAt)) : observerText('Returning order pending')}</small></div><a class="clan-war-map-link" href="/observer/world?clanId=${Number(op.clanId)}" data-clan-map-id="${Number(op.clanId)}" data-clan-map-name="${escape(name(op.clanId))}">${observerText('Show expedition clan on map')}</a></article>`).join('') : `<p class="clan-war-note">${observerText('No military parties deployed.')}</p>`}</div>
            ${plan?.lastOperation ? `<p class="clan-war-note">${observerText('Latest expedition: {0} · {1}', escape(outcomes[plan.lastOperation.outcome] || observerText('Expedition updated')), escape(relative(plan.lastOperation.at)))}</p>` : ''}
            ${recent.length ? `<details class="clan-war-history"><summary>${observerText('War history')} <span>${observerText('{0} recent events', recent.length)}</span></summary>${recent.map(e => `<div class="clan-war-event"><div>${link(e.fromClanId)} ${e.action === 'declare' ? observerText('declared war on') : observerText('withdrew war against')} ${link(e.toClanId)}<small>${escape(reasons[e.reason] || observerText('Clan diplomatic command'))}</small></div>${age(e.createdAt)}</div>`).join('')}</details>` : ''}`;
    }
    return { relations, summary, render };
}));
