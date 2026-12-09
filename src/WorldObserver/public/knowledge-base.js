/* global WorldObserverFormat */
const Router = window.WorldObserverSpaRouter;

const state = {
    meta: null,
    kind: 'items',
    selectedId: null,
    query: '',
    page: 1,
    category: 'all',
    grade: 'all',
    minLevel: 1,
    maxLevel: 99,
    raid: 'all',
    weaknesses: [],
    hpMultipliers: [],
    request: 0,
    searchTimer: null
};

const els = {
    rateBadge: document.querySelector('#rateBadge'),
    databaseCounts: document.querySelector('#databaseCounts'),
    itemsTab: document.querySelector('#itemsTab'),
    npcsTab: document.querySelector('#npcsTab'),
    catalogView: document.querySelector('#catalogView'),
    detailView: document.querySelector('#detailView'),
    catalogSearch: document.querySelector('#catalogSearch'),
    npcFilters: document.querySelector('#npcFilters'),
    itemDirectory: document.querySelector('#itemDirectory'),
    itemDirectoryList: document.querySelector('#itemDirectoryList'),
    itemDirectoryReturn: document.querySelector('#itemDirectoryReturn'),
    catalogList: document.querySelector('#catalogList'),
    npcMinLevel: document.querySelector('#npcMinLevel'),
    npcMaxLevel: document.querySelector('#npcMaxLevel'),
    npcRaid: document.querySelector('#npcRaid'),
    npcWeaknessOptions: document.querySelector('#npcWeaknessOptions'),
    npcWeaknessSummary: document.querySelector('#npcWeaknessSummary'),
    npcHpMultiplierOptions: document.querySelector('#npcHpMultiplierOptions'),
    npcHpMultiplierSummary: document.querySelector('#npcHpMultiplierSummary'),
    resultCount: document.querySelector('#resultCount'),
    resultContext: document.querySelector('#resultContext'),
    catalogResults: document.querySelector('#catalogResults'),
    pagination: document.querySelector('#pagination'),
    loadingTemplate: document.querySelector('#loadingTemplate')
};

function escapeHtml(value) {
    return WorldObserverFormat.escapeHtml(value);
}

function text(value, fallback = '—') {
    return escapeHtml(value === null || value === undefined || value === '' ? fallback : value);
}

function number(value, fallback = '—') {
    const parsed = Number(value);
    return Number.isFinite(parsed) ? parsed.toLocaleString(globalThis.WorldObserverI18n?.locale) : fallback;
}

function wholeNumber(value, fallback = '—') {
    const parsed = Number(value);
    return Number.isFinite(parsed) ? Math.round(parsed).toLocaleString(globalThis.WorldObserverI18n?.locale) : fallback;
}

function compactNumber(value) {
    const parsed = Number(value || 0);
    if (parsed < 1000) return number(parsed);
    return new Intl.NumberFormat(globalThis.WorldObserverI18n?.locale || 'en', { notation: 'compact', maximumFractionDigits: 1 }).format(parsed);
}

function readable(value) {
    return observerText(String(value || '')
        .replaceAll(/([a-z])([A-Z])/g, '$1 $2')
        .replaceAll(/[._-]+/g, ' ')
        .replaceAll(/\b\w/g, (letter) => letter.toUpperCase()));
}

function npcHpMultiplierLabel(value) {
    const multiplier = Number(value || 1);
    return (state.meta?.npcFilters?.hpMultipliers || [])
        .find((entry) => Number(entry.value) === multiplier)?.label
        || (multiplier === 0.5 ? 'x½' : `x${number(multiplier)}`);
}

function npcFilterLabel(entry) {
    return observerText(entry?.key === 'dark' ? 'Dark element' : entry?.label);
}

function npcWeaknessLabel(key) {
    return npcFilterLabel(state.meta?.npcFilters?.weaknesses?.find(entry => entry.key === key)) || readable(key);
}

function npcCombatTraitMarkup(npc) {
    const multiplier = Number(npc.hpMultiplier || 1);
    const traits = [];
    if (multiplier !== 1) traits.push(`<span class="kb-trait hp">${observerText('{0} HP', text(npcHpMultiplierLabel(multiplier)))}</span>`);
    (npc.weaknesses || []).forEach((key) => traits.push(`<span class="kb-trait weakness">${observerText('Weak to {0}', text(npcWeaknessLabel(key)))}</span>`));
    return traits.length ? `<div class="kb-traits" aria-label="${observerText('Combat traits')}">${traits.join('')}</div>` : '';
}

function chance(value) {
    const parsed = Math.max(0, Number(value || 0));
    if (parsed === 0) return '0%';
    if (parsed < 0.0001) return '<0.0001%';
    if (parsed < 0.01) return `${parsed.toFixed(4).replace(/0+$/, '')}%`;
    if (parsed < 1) return `${parsed.toFixed(3).replace(/0+$/, '').replace(/\.$/, '')}%`;
    return `${parsed.toFixed(2).replace(/0+$/, '').replace(/\.$/, '')}%`;
}

function icon(url, name, className = 'kb-icon') {
    return url
        ? `<img class="${className}" src="${text(url)}" alt="" loading="lazy">`
        : `<span class="${className} kb-icon-placeholder" aria-hidden="true">◇</span>`;
}

function rateLabel(profile) {
    if (!profile) return observerText('Server rates');
    const values = [profile.drop, profile.spoil, profile.adena];
    const same = values.every((value) => Number(value) === Number(values[0]));
    return same
        ? observerText('{0} server rates', profile.preset || `x${values[0]}`)
        : observerText('Drop x{0} · Spoil x{1} · Adena x{2}', profile.drop, profile.spoil, profile.adena);
}

function routeFor(kind = state.kind, id = null) {
    return { name: kind === 'npcs' ? 'knowledge-npcs' : 'knowledge-items', id };
}

function commitRoute(route, { replace = false } = {}) {
    const href = Router.href(route);
    if (`${window.location.pathname}${window.location.search}` === href) return;
    window.history[replace ? 'replaceState' : 'pushState']({}, '', href);
}

function showLoading(target) {
    target.replaceChildren(els.loadingTemplate.content.cloneNode(true));
}

async function requestJson(url) {
    const response = await fetch(url, { cache: 'no-store' });
    const data = await response.json();
    if (!response.ok) throw new Error(observerText(data.error) || observerText('Request failed ({0})', response.status));
    return data;
}

function renderMeta() {
    if (!state.meta) return;
    const counts = state.meta.counts || {};
    els.rateBadge.textContent = rateLabel(state.meta.rateProfile);
    els.databaseCounts.innerHTML = `
        <span><b>${compactNumber(counts.items)}</b><small>${observerText('Items')}</small></span>
        <span><b>${compactNumber(counts.mobs)}</b><small>${observerText('NPCs')}</small></span>
        <span><b>${compactNumber(counts.spawnDefinitions)}</b><small>${observerText('Spawns')}</small></span>`;
    els.itemDirectoryList.innerHTML = (state.meta.itemDirectory || []).map(itemDirectoryRow).join('');
    renderNpcFilterOptions();
}

function npcFilterOption(entry, attribute, value) {
    return `<label><input type="checkbox" ${attribute}="${text(value)}"><span>${text(npcFilterLabel(entry))}</span><small>${number(entry.count)}</small></label>`;
}

function renderNpcFilterOptions() {
    const filters = state.meta?.npcFilters || {};
    els.npcWeaknessOptions.innerHTML = (filters.weaknesses || [])
        .map((entry) => npcFilterOption(entry, 'data-npc-weakness', entry.key)).join('');
    els.npcHpMultiplierOptions.innerHTML = (filters.hpMultipliers || [])
        .map((entry) => npcFilterOption(entry, 'data-npc-hp-multiplier', entry.value)).join('');
    syncNpcFilterControls();
}

function selectedFilterSummary(selected, entries, key) {
    if (!selected.length) return observerText('Any');
    if (selected.length === 1) return npcFilterLabel(entries.find(entry => String(entry[key]) === String(selected[0]))) || selected[0];
    return observerText('{0} selected', selected.length);
}

function syncNpcFilterControls() {
    const filters = state.meta?.npcFilters || {};
    const weaknesses = new Set(state.weaknesses.map(String));
    const hpMultipliers = new Set(state.hpMultipliers.map(String));
    els.npcWeaknessOptions.querySelectorAll('[data-npc-weakness]').forEach((input) => {
        input.checked = weaknesses.has(input.dataset.npcWeakness);
    });
    els.npcHpMultiplierOptions.querySelectorAll('[data-npc-hp-multiplier]').forEach((input) => {
        input.checked = hpMultipliers.has(input.dataset.npcHpMultiplier);
    });
    els.npcWeaknessSummary.textContent = selectedFilterSummary(state.weaknesses, filters.weaknesses || [], 'key');
    els.npcHpMultiplierSummary.textContent = selectedFilterSummary(state.hpMultipliers, filters.hpMultipliers || [], 'value');
}

function gradeLabel(grade, { short = false } = {}) {
    if (grade === 'no-grade') return short ? 'NG' : observerText('No grade');
    return String(grade || '').toUpperCase();
}

function itemCatalogHref(category = 'all', grade = 'all', query = '') {
    const params = new URLSearchParams();
    if (category !== 'all') params.set('category', category);
    if (grade !== 'all') params.set('grade', grade);
    if (query) params.set('q', query);
    const suffix = params.toString();
    return `${Router.href(routeFor('items'))}${suffix ? `?${suffix}` : ''}`;
}

function npcCatalogHref() {
    const params = new URLSearchParams();
    if (state.query) params.set('q', state.query);
    if (Number(state.minLevel) !== 1) params.set('minLevel', state.minLevel);
    if (Number(state.maxLevel) !== 99) params.set('maxLevel', state.maxLevel);
    if (state.raid !== 'all') params.set('raid', state.raid);
    if (state.weaknesses.length) params.set('weakness', state.weaknesses.join(','));
    if (state.hpMultipliers.length) params.set('hpMultiplier', state.hpMultipliers.join(','));
    const suffix = params.toString();
    return `${Router.href(routeFor('npcs'))}${suffix ? `?${suffix}` : ''}`;
}

function itemDirectoryRow(entry, index) {
    const isEquipment = ['weapons', 'armor', 'jewelry'].includes(entry.key);
    const grades = isEquipment ? (entry.grades || []) : [];
    const allHref = itemCatalogHref(entry.key);
    return `<section class="kb-directory-row">
        <span class="kb-directory-index">${String(index + 1).padStart(2, '0')}</span>
        <div class="kb-directory-name"><h3>${text(observerText(entry.label))}</h3><p>${text(observerText(entry.description))}</p></div>
        <span class="kb-directory-total"><b>${number(entry.total)}</b><small>${observerText('items')}</small></span>
        <nav class="kb-grade-nav" aria-label="${observerText('{0} grades', text(observerText(entry.label)))}">
            <a href="${text(allHref)}" data-item-category="${text(entry.key)}" data-item-grade="all"><span>${observerText('All')}</span><small>${number(entry.total)}</small></a>
            ${grades.map((grade) => `<a href="${itemCatalogHref(entry.key, grade.key)}" data-item-category="${text(entry.key)}" data-item-grade="${text(grade.key)}" title="${text(`${observerText(entry.label)} · ${gradeLabel(grade.key)}`)}"><span>${text(gradeLabel(grade.key, { short: true }))}</span><small>${number(grade.count)}</small></a>`).join('')}
        </nav>
    </section>`;
}

function setActiveKind(kind) {
    state.kind = kind === 'npcs' ? 'npcs' : 'items';
    els.itemsTab.classList.toggle('is-active', state.kind === 'items');
    els.npcsTab.classList.toggle('is-active', state.kind === 'npcs');
    els.npcFilters.hidden = state.kind !== 'npcs';
    els.resultContext.textContent = state.kind === 'items' ? observerText('Sorted alphabetically') : observerText('Grouped by level');
}

function itemRow(item) {
    return `<a class="kb-item-row" href="${Router.href(routeFor('items', item.id))}" data-detail-kind="items" data-detail-id="${item.id}">
        ${icon(item.iconUrl, item.name)}
        <span class="kb-primary"><strong>${text(item.name)}</strong><small>${observerText('ID {0} · {1}', number(item.id), text(readable(item.category)))}${item.event === 'christmas'
            ? ` · ${observerText('Christmas event')}` : ''}</small></span>
        <span class="kb-cell kb-kind"><b>${text(readable(item.kind))}</b><small>${text(String(item.grade).toUpperCase())}</small></span>
        <span class="kb-cell kb-price"><b>${item.price ? `${number(item.price)} A` : '—'}</b><small>${observerText('Base price')}</small></span>
        <span class="kb-cell kb-sources"><b>${number(item.sourceCount)}</b><small>${observerText('Sources')}</small></span>
        <span class="kb-chevron">›</span>
    </a>`;
}

function npcRow(npc, previousLevel) {
    const divider = Number(previousLevel) === Number(npc.level) ? '' : `<div class="kb-level-divider"><span>${observerText('Level {0}', number(npc.level))}</span></div>`;
    return `${divider}<a class="kb-npc-row" href="${Router.href(routeFor('npcs', npc.id))}" data-detail-kind="npcs" data-detail-id="${npc.id}">
        <span class="kb-level">${number(npc.level)}</span>
        <span class="kb-primary"><strong>${text(npc.name)}</strong><small>${observerText('ID {0}{1}', number(npc.id), npc.raidBoss ? ' ' + observerText('· Raid boss') : '')}</small></span>
        <span class="kb-cell kb-kind">${npc.raidBoss ? `<i class="kb-tag raid">${observerText('Raid')}</i>` : `<b>${text(readable(npc.aiType || npc.kind))}</b>`}<small>${npc.knownReachable ? observerText('Known in world') : observerText('No known route')}</small></span>
        <span class="kb-cell kb-rewards"><b>${observerText('{0} drop · {1} spoil', number(npc.dropCount), number(npc.spoilCount))}</b><small>${observerText('Reward entries')}</small></span>
        <span class="kb-cell kb-spawns"><b>${number(npc.spawnCount)}</b><small>${observerText('Spawn groups')}</small></span>
        <span class="kb-chevron">›</span>
    </a>`;
}

function renderPagination(data) {
    if (data.pages <= 1) {
        els.pagination.innerHTML = '';
        return;
    }
    const page = Number(data.page);
    const pages = Number(data.pages);
    const visible = [...new Set([1, page - 1, page, page + 1, pages].filter((value) => value >= 1 && value <= pages))];
    let previous = 0;
    const buttons = [];
    buttons.push(`<button data-page="${page - 1}" ${page <= 1 ? 'disabled' : ''} aria-label="${observerText('Previous page')}">←</button>`);
    visible.forEach((value) => {
        if (previous && value - previous > 1) buttons.push('<button disabled aria-hidden="true">…</button>');
        buttons.push(`<button class="${value === page ? 'is-active' : ''}" data-page="${value}" aria-label="${observerText('Page {0}', value)}" ${value === page ? 'aria-current="page"' : ''}>${value}</button>`);
        previous = value;
    });
    buttons.push(`<button data-page="${page + 1}" ${page >= pages ? 'disabled' : ''} aria-label="${observerText('Next page')}">→</button>`);
    els.pagination.innerHTML = buttons.join('');
}

function catalogUrl() {
    const params = new URLSearchParams({ q: state.query, page: state.page, limit: 60 });
    if (state.kind === 'items') {
        params.set('category', state.category);
        params.set('grade', state.grade);
    } else {
        params.set('minLevel', state.minLevel);
        params.set('maxLevel', state.maxLevel);
        params.set('raid', state.raid);
        if (state.weaknesses.length) params.set('weakness', state.weaknesses.join(','));
        if (state.hpMultipliers.length) params.set('hpMultiplier', state.hpMultipliers.join(','));
    }
    return `/observer/api/knowledge/${state.kind}?${params}`;
}

function itemDirectoryEntry(category = state.category) {
    return (state.meta?.itemDirectory || []).find((entry) => entry.key === category) || null;
}

function itemResultContext() {
    if (state.query) return observerText('Search across every item · “{0}”', state.query);
    const category = itemDirectoryEntry();
    if (!category) return observerText('Sorted alphabetically');
    return `${observerText(category.label)}${state.grade === 'all' ? '' : ` · ${gradeLabel(state.grade)}`}`;
}

function showItemDirectory() {
    state.request += 1;
    els.catalogView.hidden = false;
    els.detailView.hidden = true;
    els.itemDirectory.hidden = false;
    els.catalogList.hidden = true;
    els.itemDirectoryReturn.hidden = true;
    document.title = observerText('Items · Server Database');
}

function shouldShowItemDirectory() {
    return state.kind === 'items' && !state.query && state.category === 'all' && state.grade === 'all';
}

function refreshCatalogView() {
    if (shouldShowItemDirectory()) showItemDirectory();
    else loadCatalog();
}

async function loadCatalog() {
    const request = ++state.request;
    els.catalogView.hidden = false;
    els.detailView.hidden = true;
    els.itemDirectory.hidden = true;
    els.catalogList.hidden = false;
    els.itemDirectoryReturn.hidden = state.kind !== 'items';
    showLoading(els.catalogResults);
    els.pagination.innerHTML = '';
    try {
        const data = await requestJson(catalogUrl());
        if (request !== state.request) return;
        els.rateBadge.textContent = rateLabel(data.rateProfile);
        const resultLabel = state.kind === 'items'
            ? (data.total === 1 ? 'item' : 'items')
            : (data.total === 1 ? 'NPC' : 'NPCs');
        els.resultCount.textContent = `${number(data.total)} ${observerText(resultLabel)}`;
        els.resultContext.textContent = state.kind === 'items' ? itemResultContext() : observerText('Grouped by level');
        if (!data.items.length) {
            els.catalogResults.innerHTML = `<div class="kb-empty">${observerText('Nothing matches these filters.')}</div>`;
        } else if (state.kind === 'items') {
            els.catalogResults.innerHTML = data.items.map(itemRow).join('');
        } else {
            let previousLevel = null;
            els.catalogResults.innerHTML = data.items.map((npc) => {
                const row = npcRow(npc, previousLevel);
                previousLevel = npc.level;
                return row;
            }).join('');
        }
        renderPagination(data);
    } catch (error) {
        if (request !== state.request) return;
        els.catalogResults.innerHTML = `<div class="kb-error">${observerText('Could not load the database: {0}', text(error.message))}</div>`;
        els.resultCount.textContent = observerText('Database unavailable');
    }
}

function statGrid(entries, { whole = false } = {}) {
    const normalized = entries.filter(([, value]) => value !== null && value !== undefined && value !== '' && Number(value) !== 0);
    return normalized.length ? `<div class="kb-stat-grid">${normalized.map(([label, value]) => `
        <div class="kb-stat"><span>${text(label)}</span><strong>${typeof value === 'number' ? (whole ? wholeNumber(value) : number(value)) : text(value)}</strong></div>`).join('')}</div>` : `<div class="kb-empty">${observerText('No additional values.')}</div>`;
}

function rewardRows(groups) {
    const items = (groups || []).flatMap((group) => group.items || []);
    if (!items.length) return `<div class="kb-empty">${observerText('No entries in this table.')}</div>`;
    return `<div class="kb-reward-list">${items.map((item) => `
        <a class="kb-reward" href="${Router.href(routeFor('items', item.itemId))}" data-detail-kind="items" data-detail-id="${item.itemId}">
            ${icon(item.iconUrl, item.name)}
            <strong>${text(item.name)}</strong>
            <span class="amount">${number(item.minAmount)}${Number(item.maxAmount) !== Number(item.minAmount) ? `–${number(item.maxAmount)}` : ''}</span>
            <span class="chance">${chance(item.chancePercent)}</span>
        </a>`).join('')}</div>`;
}

function sourceRows(items) {
    if (!items?.length) return `<div class="kb-empty">${observerText('No known server sources.')}</div>`;
    return `<div class="kb-reward-list">${items.map((npc) => `
        <a class="kb-source" href="${Router.href(routeFor('npcs', npc.id))}" data-detail-kind="npcs" data-detail-id="${npc.id}">
            <span class="kb-level">${number(npc.level)}</span>
            <span class="kb-primary"><strong>${text(npc.name)}</strong><small>${observerText('ID {0} · {1}', number(npc.id), npc.spawnCount ? observerText('{0} spawn groups', number(npc.spawnCount)) : observerText('no direct spawn'))}</small></span>
            <span class="chance">${chance(npc.chancePercent)}</span>
            <span class="kb-cell"><b>${number(Math.round(Number(npc.expectedAmountPerKill || 0)))}</b><small>${observerText('Expected / kill')}</small></span>
            <span class="kb-chevron">›</span>
        </a>`).join('')}</div>`;
}

function renderItemDetail(item) {
    const stats = item.stats || {};
    const template = item.template || {};
    return `
        <a class="kb-detail-return" href="${Router.href(routeFor('items'))}" data-catalog-kind="items">${observerText('← All items')}</a>
        <header class="kb-detail-hero">
            ${icon(item.iconUrl, item.name, 'kb-detail-icon')}
            <div><span class="kb-detail-id">${observerText('ITEM · {0}', number(item.id))}</span><h2>${text(item.name)}</h2><p>${text(readable(item.kind))} · ${text(String(item.grade).toUpperCase())}</p>${item.event === 'christmas'
                ? `<span class="observer-item-event">${observerText('Christmas event')}</span>` : ''}</div>
        </header>
        <div class="kb-detail-layout">
            <div>
                <section class="kb-section"><h3>${observerText('Properties')}</h3>${statGrid([
                    [observerText('Grade'), String(item.grade).toUpperCase()], [observerText('Type'), readable(item.kind)], [observerText('Base price'), template.price ? `${number(template.price)} Adena` : '—'],
                    [observerText('Weight'), template.mass], [observerText('Crystals'), template.crystals], [observerText('Soulshots'), template.soulshot], [observerText('Spiritshots'), template.spiritshot]
                ])}</section>
                <section class="kb-section"><h3>${observerText('Combat stats')}</h3>${statGrid(Object.entries(stats).map(([key, value]) => [readable(key), value]))}</section>
            </div>
            <div>
                <section class="kb-section"><h3>${observerText('Dropped by · {0}', text(rateLabel(item.rateProfile)))}</h3>${sourceRows(item.sources?.drops)}</section>
                <section class="kb-section"><h3>${observerText('Spoiled from · {0}', text(rateLabel(item.rateProfile)))}</h3>${sourceRows(item.sources?.spoils)}</section>
            </div>
        </div>`;
}

function npcRelations(title, items) {
    if (!items?.length) return '';
    return `<section class="kb-section"><h3>${text(title)}</h3><div class="kb-level-links">${items.map((npc) => `
        <a href="${Router.href(routeFor('npcs', npc.id))}" data-detail-kind="npcs" data-detail-id="${npc.id}">${observerText('Lv {0} · {1}', number(npc.level), text(npc.name))}</a>`).join('')}</div></section>`;
}

function renderNpcDetail(npc) {
    const stats = npc.stats || {};
    const progression = npc.progression || {};
    const mapPoints = (npc.spawns || []).reduce((sum, spawn) => sum + Number(spawn.mapPoints?.length || 0), 0);
    return `
        <a class="kb-detail-return" href="${Router.href(routeFor('npcs'))}" data-catalog-kind="npcs">${observerText('← All NPCs')}</a>
        <header class="kb-detail-hero">
            <span class="kb-detail-icon kb-icon-placeholder kb-level">${number(npc.level)}</span>
            <div><span class="kb-detail-id">${observerText('NPC · {0}', number(npc.id))}</span><h2>${text(npc.name)}</h2><p>${observerText('{0} · Level {1}{2}', npc.raidBoss ? observerText('Raid boss') : text(readable(npc.kind)), wholeNumber(npc.level), npc.title ? ` · ${text(npc.title)}` : '')}</p>${npcCombatTraitMarkup(npc)}</div>
            ${mapPoints ? `<a class="kb-map-link" href="${Router.href({ name: 'world', npcId: npc.id })}"><svg aria-hidden="true"><use href="/observer/ui-icons.svg#map"></use></svg>${observerText('Show {0} locations on map', number(mapPoints))}</a>` : `<span class="kb-tag">${observerText('No mapped spawn')}</span>`}
        </header>
        <div class="kb-detail-layout">
            <div>
                <section class="kb-section"><h3>${observerText('Creature')}</h3>${statGrid([
                    [observerText('Level'), npc.level], [observerText('Race'), readable(npc.race)], [observerText('AI'), readable(npc.aiType)], [observerText('Hostile'), npc.hostile ? observerText('Yes') : observerText('No')],
                    [observerText('Undead'), npc.undead ? observerText('Yes') : observerText('No')], [observerText('EXP'), progression.baseExp], [observerText('SP'), progression.baseSp], [observerText('Spawn groups'), npc.spawnCount]
                ], { whole: true })}</section>
                <section class="kb-section"><h3>${observerText('Effective stats')}</h3>${statGrid([
                    ['HP', stats.maxHp], ['MP', stats.maxMp], [observerText('P. Atk'), stats.pAtk], [observerText('M. Atk'), stats.mAtk], [observerText('P. Def'), stats.pDef], [observerText('M. Def'), stats.mDef],
                    [observerText('Accuracy'), stats.accuracy], [observerText('Evasion'), stats.evasion], [observerText('Atk. Speed'), stats.attackSpeed], [observerText('Cast Speed'), stats.castSpeed], [observerText('Run Speed'), stats.runSpeed]
                ], { whole: true })}</section>
                ${npc.skills?.length ? `<section class="kb-section"><h3>${observerText('Skills')}</h3><div class="kb-level-links">${npc.skills.map((skill) => `<span class="kb-tag">${observerText('{0} · Lv {1}', text(skill.name), number(skill.level))}</span>`).join('')}</div></section>` : ''}
                ${npcRelations(observerText('Raid minions'), npc.minions)}
                ${npcRelations(observerText('Minion of'), npc.minionOf)}
            </div>
            <div>
                <section class="kb-section"><h3>${observerText('Drop · {0}', text(rateLabel(npc.rateProfile)))}</h3>${rewardRows(npc.drops)}</section>
                <section class="kb-section"><h3>${observerText('Spoil · {0}', text(rateLabel(npc.rateProfile)))}</h3>${rewardRows(npc.spoils)}</section>
            </div>
        </div>`;
}

async function loadDetail(kind, id) {
    const request = ++state.request;
    state.selectedId = Number(id);
    els.catalogView.hidden = true;
    els.detailView.hidden = false;
    showLoading(els.detailView);
    try {
        const detail = await requestJson(`/observer/api/knowledge/${kind}/${Number(id)}`);
        if (request !== state.request) return;
        els.rateBadge.textContent = rateLabel(detail.rateProfile);
        els.detailView.innerHTML = kind === 'items' ? renderItemDetail(detail) : renderNpcDetail(detail);
        document.title = observerText('{0} · Server Database', detail.name);
        window.scrollTo({ top: 0, behavior: 'smooth' });
    } catch (error) {
        if (request !== state.request) return;
        els.detailView.innerHTML = `<a class="kb-detail-return" href="${Router.href(routeFor(kind))}" data-catalog-kind="${kind}">${observerText('← Back to catalog')}</a><div class="kb-error">${observerText('Could not load this entry: {0}', text(error.message))}</div>`;
    }
}

function applyRoute(route = Router.parse(`${window.location.pathname}${window.location.search}`)) {
    if (!['knowledge-items', 'knowledge-npcs'].includes(route.name)) {
        window.location.assign('/observer/database/items');
        return;
    }
    const kind = route.name === 'knowledge-npcs' ? 'npcs' : 'items';
    setActiveKind(kind);
    if (route.id) {
        loadDetail(kind, route.id);
        return;
    }
    state.selectedId = null;
    if (kind === 'items') {
        const params = new URLSearchParams(window.location.search);
        const requestedCategory = params.get('category') || 'all';
        const directoryEntry = itemDirectoryEntry(requestedCategory);
        const requestedGrade = params.get('grade') || 'all';
        const validGrade = requestedGrade === 'all' || directoryEntry?.grades?.some((grade) => grade.key === requestedGrade);
        state.query = String(params.get('q') || '').trim();
        state.category = state.query ? 'all' : (directoryEntry ? requestedCategory : 'all');
        state.grade = state.query ? 'all' : (validGrade ? requestedGrade : 'all');
        state.page = 1;
        els.catalogSearch.value = state.query;
    } else {
        const params = new URLSearchParams(window.location.search);
        const availableWeaknesses = new Set((state.meta?.npcFilters?.weaknesses || []).map((entry) => String(entry.key)));
        const availableHpMultipliers = new Set((state.meta?.npcFilters?.hpMultipliers || []).map((entry) => String(entry.value)));
        state.query = String(params.get('q') || '').trim();
        state.minLevel = Math.max(1, Number(params.get('minLevel')) || 1);
        state.maxLevel = Math.max(state.minLevel, Number(params.get('maxLevel')) || 99);
        state.raid = ['raid', 'normal'].includes(params.get('raid')) ? params.get('raid') : 'all';
        state.weaknesses = String(params.get('weakness') || '').split(',').filter((key) => availableWeaknesses.has(key));
        state.hpMultipliers = String(params.get('hpMultiplier') || '').split(',').filter((value) => availableHpMultipliers.has(value));
        state.page = 1;
        els.catalogSearch.value = state.query;
        els.npcMinLevel.value = state.minLevel;
        els.npcMaxLevel.value = state.maxLevel;
        els.npcRaid.value = state.raid;
        syncNpcFilterControls();
    }
    document.title = observerText('{0} · Server Database', kind === 'items' ? observerText('Items') : observerText('NPCs'));
    refreshCatalogView();
}

function openCatalog(kind, { updateRoute = true } = {}) {
    setActiveKind(kind);
    state.selectedId = null;
    state.page = 1;
    if (kind === 'items') {
        state.query = '';
        state.category = 'all';
        state.grade = 'all';
        els.catalogSearch.value = '';
    } else {
        state.query = '';
        state.minLevel = 1;
        state.maxLevel = 99;
        state.raid = 'all';
        state.weaknesses = [];
        state.hpMultipliers = [];
        els.catalogSearch.value = '';
        els.npcMinLevel.value = 1;
        els.npcMaxLevel.value = 99;
        els.npcRaid.value = 'all';
        syncNpcFilterControls();
    }
    if (updateRoute) commitRoute(routeFor(kind));
    document.title = observerText('{0} · Server Database', kind === 'items' ? observerText('Items') : observerText('NPCs'));
    refreshCatalogView();
}

function scheduleCatalogReload({ syncRoute = false } = {}) {
    clearTimeout(state.searchTimer);
    state.searchTimer = setTimeout(() => {
        state.page = 1;
        if (syncRoute) {
            const href = state.kind === 'items'
                ? itemCatalogHref(state.category, state.grade, state.query)
                : npcCatalogHref();
            if (`${window.location.pathname}${window.location.search}` !== href) {
                window.history.replaceState({}, '', href);
            }
        }
        refreshCatalogView();
    }, 180);
}

document.addEventListener('click', (event) => {
    const tab = event.target.closest('[data-kind]');
    if (tab) {
        event.preventDefault();
        openCatalog(tab.dataset.kind);
        return;
    }
    const resetNpcFilter = event.target.closest('[data-reset-npc-filter]');
    if (resetNpcFilter) {
        event.preventDefault();
        if (resetNpcFilter.dataset.resetNpcFilter === 'weakness') state.weaknesses = [];
        else state.hpMultipliers = [];
        syncNpcFilterControls();
        scheduleCatalogReload({ syncRoute: true });
        return;
    }
    const itemBranch = event.target.closest('[data-item-category]');
    if (itemBranch) {
        event.preventDefault();
        state.kind = 'items';
        state.query = '';
        state.category = itemBranch.dataset.itemCategory || 'all';
        state.grade = itemBranch.dataset.itemGrade || 'all';
        state.page = 1;
        els.catalogSearch.value = '';
        const href = itemCatalogHref(state.category, state.grade);
        if (`${window.location.pathname}${window.location.search}` !== href) {
            window.history.pushState({}, '', href);
        }
        loadCatalog();
        return;
    }
    const itemDirectory = event.target.closest('[data-item-directory]');
    if (itemDirectory) {
        event.preventDefault();
        openCatalog('items');
        return;
    }
    const detail = event.target.closest('[data-detail-kind]');
    if (detail) {
        event.preventDefault();
        const kind = detail.dataset.detailKind;
        const id = Number(detail.dataset.detailId);
        setActiveKind(kind);
        commitRoute(routeFor(kind, id));
        loadDetail(kind, id);
        return;
    }
    const catalog = event.target.closest('[data-catalog-kind]');
    if (catalog) {
        event.preventDefault();
        openCatalog(catalog.dataset.catalogKind);
    }
});

els.catalogSearch.addEventListener('input', (event) => {
    state.query = String(event.target.value || '').trim();
    if (state.kind === 'items' && state.query) {
        state.category = 'all';
        state.grade = 'all';
    }
    scheduleCatalogReload({ syncRoute: true });
});
els.npcMinLevel.addEventListener('input', (event) => { state.minLevel = Number(event.target.value || 1); scheduleCatalogReload({ syncRoute: true }); });
els.npcMaxLevel.addEventListener('input', (event) => { state.maxLevel = Number(event.target.value || 99); scheduleCatalogReload({ syncRoute: true }); });
els.npcRaid.addEventListener('change', (event) => { state.raid = event.target.value; scheduleCatalogReload({ syncRoute: true }); });
els.npcWeaknessOptions.addEventListener('change', () => {
    state.weaknesses = [...els.npcWeaknessOptions.querySelectorAll('[data-npc-weakness]:checked')]
        .map((input) => input.dataset.npcWeakness);
    syncNpcFilterControls();
    scheduleCatalogReload({ syncRoute: true });
});
els.npcHpMultiplierOptions.addEventListener('change', () => {
    state.hpMultipliers = [...els.npcHpMultiplierOptions.querySelectorAll('[data-npc-hp-multiplier]:checked')]
        .map((input) => input.dataset.npcHpMultiplier);
    syncNpcFilterControls();
    scheduleCatalogReload({ syncRoute: true });
});
els.pagination.addEventListener('click', (event) => {
    const button = event.target.closest('[data-page]');
    if (!button || button.disabled) return;
    state.page = Number(button.dataset.page || 1);
    loadCatalog();
    window.scrollTo({ top: els.catalogView.offsetTop - 80, behavior: 'smooth' });
});

document.addEventListener('keydown', (event) => {
    if (event.key === '/' && !event.ctrlKey && !event.metaKey && !['INPUT', 'SELECT', 'TEXTAREA'].includes(document.activeElement?.tagName)) {
        event.preventDefault();
        if (!els.catalogView.hidden) els.catalogSearch.focus();
    }
});
window.addEventListener('popstate', () => applyRoute());

(async function init() {
    try {
        state.meta = await requestJson('/observer/api/knowledge/meta');
        renderMeta();
        applyRoute();
    } catch (error) {
        els.catalogResults.innerHTML = `<div class="kb-error">${observerText('Could not open the server database: {0}', text(error.message))}</div>`;
        els.resultCount.textContent = observerText('Database unavailable');
    }
}());
