/* global WorldObserverFormat */
const ActorFilters = window.WorldObserverActorFilters;
const Leaderboards = window.WorldObserverLeaderboards;
const WorldState = window.WorldObserverWorldState;
const MapClusters = window.WorldObserverMapClusters;
const MapViewport = window.WorldObserverMapViewport;
const Router = window.WorldObserverSpaRouter;
const UiLanguage = window.WorldObserverUiLanguage;
const Relationships = window.WorldObserverRelationships;
const ClanWars = window.WorldObserverClanWars;
const castleSiegesPage = window.WorldObserverCastleSieges.create(document.getElementById('castleSiegesPage'));

let playerPages = null;
let mapControls = null;
let activeMapMetrics = null;
const scheduleMapViewportRender = MapViewport.frameRenderer(() => {
    setViewBox();
    withMapMetrics(() => {
        renderLabels();
        renderPoints();
        mapControls?.renderMarker();
    });
    saveMapPreferences();
}, (render) => requestAnimationFrame(render));

const state = {
    snapshot: null,
    refreshing: false,
    worldRevision: 0,
    worldEpoch: null,
    worldStatusAt: 0,
    worldStatusLoading: false,
    selectedId: null,
    phase: 'all',
    search: '',
    minLevel: null,
    maxLevel: null,
    classKey: 'all',
    classOptionsSignature: null,
    live: true,
    fit: false,
    renderedTileKey: null,
    viewport: null,
    drag: null,
    detail: null,
    detailLoading: false,
    detailError: null,
    detailRequest: 0,
    profileCollections: {},
    profileCollectionRequest: null,
    relationships: null,
    relationshipOwner: null,
    relationshipRequest: null,
    relationshipAt: 0,
    relationshipError: null,
    relationshipFilter: 'all',
    relationshipExpanded: false,
    clusterScope: null,
    clanMapScope: null,
    clanMapRequest: 0,
    rankingOpen: false,
    rankingMetric: 'level',
    rankingRaceKey: 'all',
    rankingClassKey: 'all',
    rankingFocusReturn: null,
    raidBossOpen: false,
    raidBossFilter: 'all',
    raidBossSearch: '',
    selectedRaidBossId: null,
    raidBossFocusReturn: null,
    clanOpen: false,
    clanSort: 'level',
    clanSearch: '',
    clanDirectory: null,
    selectedClanId: null,
    clanDetail: null,
    clanDetailSignature: null,
    clanDetailLoading: false,
    clanDetailDeferredRender: false,
    clanError: null,
    clanRequest: 0,
    clanLastLoadedAt: 0,
    clanWars: null,
    clanWarError: null,
    clanWarLoading: false,
    clanWarLoadedAt: 0,
    clanFocusReturn: null,
    clanManagerOpen: false,
    clanManagerTab: 'goal',
    clanCraftPreviewRequest: 0,
    clanCrestFit: 'cover',
    clanCrestSource: null,
    clanCrestDraft: null,
    clanCrestSaving: false,
    clanCrestMessage: null,
    clanCrestGeneration: { prompt: '', monogram: '', candidates: [] },
    clanOrderDraft: null,
    clanOrderItems: [],
    clanOrderSearchLoading: false,
    clanOrderSearchError: null,
    clanOrderSearchRequest: 0,
    clanOrderSearchTimer: null,
    clanOrderCancelPending: false,
    clanOrderConflict: false,
    clanOrderSaving: false,
    clanOrderMessage: null,
    knowledgeNpcFocus: null,
    knowledgeNpcLoading: false,
    knowledgeNpcRequest: 0,
    applyingRoute: false,
    pendingRoute: null,
    profileTab: 'overview',
    showMapLabels: true,
    showMapRaids: false,
    followCharacter: false,
    destinationSignature: null
};

function commitRoute(route, { replace = false } = {}) {
    if (state.applyingRoute) return;
    const href = Router.href(route);
    if (`${window.location.pathname}${window.location.search}` === href) return;
    window.history[replace ? 'replaceState' : 'pushState']({}, '', href);
    const mapSelection = document.body.dataset.view === 'world'
        && (route.name === 'actor' || (route.name === 'raid-bosses' && route.id));
    window.WorldObserverShell?.update(mapSelection ? { name: 'world' } : route);
}

function setApplicationView(route) {
    const key = Router.href(route);
    if (state.applicationRoute !== key) { state.applicationRoute = key; window.scrollTo(0, 0); }
    document.body.dataset.view = route.name === 'actor' ? 'profile' : route.name;
    playerPages?.show(route);
    castleSiegesPage.show(route.name === 'sieges');
    window.WorldObserverShell?.update(route);
    const names = { overview: observerText('Overview'), characters: observerText('Characters'), parties: observerText('Parties'), dungeon: observerText('Dungeon'), actor: observerText('Character'), world: observerText('World map'), clans: observerText('Clans'), sieges: observerText('Castle Sieges'), rankings: observerText('Rankings'), 'raid-bosses': observerText('Raid bosses') };
    document.title = observerText('{0} · World Observer', names[route.name] || observerText('World'));
    if (route.name === 'world' || route.name === 'actor') requestAnimationFrame(() => { renderSelected(); renderLabels(); renderPoints(); });
}

function updateProfileTabs({ forceCollection = false } = {}) {
    const profile = document.body.dataset.view === 'profile';
    els.selectedInspector.querySelectorAll('[data-profile-panel]').forEach((panel) => {
        const collection = ['inventory', 'warehouse', 'skills', 'pvp', 'board'].includes(panel.dataset.profilePanel);
        panel.hidden = collection ? !profile || panel.dataset.profilePanel !== state.profileTab : profile && panel.dataset.profilePanel !== state.profileTab;
        if (!profile) { panel.removeAttribute('role'); panel.removeAttribute('aria-labelledby'); }
    });
    els.selectedInspector.querySelectorAll('[data-profile-tab]').forEach((tab) => {
        const selected = tab.dataset.profileTab === state.profileTab;
        tab.setAttribute('aria-selected', String(selected));
        tab.tabIndex = selected ? 0 : -1;
    });
    if (profile) loadProfileCollection({ force: forceCollection });
}

function saveMapPreferences() { mapControls?.save(); }
function renderMapDestinations() { mapControls?.renderDestinations(); }
function focusMapDestination(value) { return mapControls?.focus(value); }
function focusSelectedCharacter() { mapControls?.focusSelected(); }

function clearActorSelection() {
    resetProfileCollections();
    resetRelationships();
    state.selectedId = null;
    state.selectedRaidBossId = null;
    state.detail = null;
    state.detailError = null;
    state.detailLoading = false;
    state.detailRequest += 1;
}

function applyRoute(route = Router.parse(`${window.location.pathname}${window.location.search}`)) {
    if (route.name === 'not-found') {
        window.history.replaceState({}, '', Router.href({ name: 'world' }));
        route = { name: 'world' };
    }
    setApplicationView(route);
    state.applyingRoute = true;
    state.pendingRoute = null;
    try {
        if (['overview', 'characters', 'parties', 'dungeon', 'sieges'].includes(route.name)) {
            closeRankings({ updateRoute: false });
            closeRaidBosses({ updateRoute: false });
            closeClans({ updateRoute: false });
            return;
        }
        if (route.name === 'world') {
            document.title = 'World Observer';
            const clanId = Number(route.clanId) || null;
            const npcId = Number(route.npcId) || null;
            const scopeChanged = Number(state.clanMapScope?.id || 0) !== Number(clanId || 0);
            setClanMapScope(clanId, route.clanName || null, { resetFilters: Boolean(clanId && scopeChanged) });
            if (clanId && (scopeChanged || !state.clanMapScope?.actorKeys)) loadClanMapMembers(clanId);
            if (!npcId) clearKnowledgeNpcFocus({ render: false });
            closeRankings({ updateRoute: false });
            closeRaidBosses({ updateRoute: false });
            closeClans({ updateRoute: false });
            clearActorSelection();
            if (state.snapshot) {
                renderClassFilter();
                renderFilterCounts();
                renderPoints();
                renderRoster();
                renderSelected();
                if (clanId) focusClanMap();
            } else if (clanId) {
                state.pendingRoute = route;
            }
            if (npcId) loadKnowledgeNpcFocus(npcId);
            if (route.areaId) {
                if (state.snapshot) focusMapDestination(`area:${route.areaId}`);
                else state.pendingRoute = route;
            }
            return;
        }
        if (route.name === 'rankings') {
            openRankings({ updateRoute: false });
            return;
        }
        if (route.name === 'clans') {
            openClans(route.id, { updateRoute: false });
            return;
        }
        if (route.name === 'raid-bosses') {
            if (route.id) {
                if (!state.snapshot) state.pendingRoute = route;
                else focusRaidBoss(route.id, false);
            } else openRaidBosses({ updateRoute: false });
            return;
        }
        if (route.name === 'actor') {
            if (!state.snapshot) state.pendingRoute = route;
            else {
                closeRankings({ updateRoute: false }); closeRaidBosses({ updateRoute: false }); closeClans({ updateRoute: false });
                selectActor(route.id, route.kind, false, false);
            }
        }
    } finally {
        state.applyingRoute = false;
    }
}

function worldEpochChanged(epoch) {
    return Boolean(epoch && state.worldEpoch && String(epoch) !== String(state.worldEpoch));
}

function restartWorldBootstrap(epoch = null) {
    state.snapshot = null;
    state.worldRevision = 0;
    state.worldEpoch = epoch || null;
    state.worldStatusAt = 0;
    setTimeout(refresh, 0);
}

const COLORS = {
    hot: '#63d37b',
    warm: '#e2a84f',
    cold: '#7aa7ff',
    player: '#57c7e8',
    merchant: '#d8b96d',
    dead: '#e66d61',
    pk: '#ff3b30',
    mixed: '#d8b96d'
};

const PHASE_LABELS = Object.freeze({
    hot: observerText('Active'),
    warm: observerText('Elsewhere'),
    cold: observerText('Elsewhere'),
    player: observerText('Player'),
    players: observerText('Players'),
    raidbosses: observerText('Raid bosses')
});

const ROLE_LABELS = Object.freeze({
    dps: observerText('Damage'),
    tank: observerText('Tank'),
    healer: observerText('Healer'),
    buffer: observerText('Buffer'),
    mage: observerText('Mage'),
    archer: observerText('Archer'),
    dagger: observerText('Dagger'),
    crafter: observerText('Crafter'),
    player: observerText('Player'),
    member: observerText('Member')
});

const ACTIVITY_LABELS = Object.freeze({
    background_active: observerText('Adventuring'),
    background_resolve: observerText('Adventuring'),
    buy: observerText('Buying'),
    complete_errand: observerText('Finishing an errand'),
    crafting: observerText('Crafting'),
    clan_hall: observerText('Visiting clan hall'),
    craft: observerText('Crafting'),
    dead: observerText('Dead'),
    find_party: observerText('Looking for party'),
    focused: observerText('Focused'),
    grouped: observerText('In a party'),
    hunting: observerText('Hunting'),
    idle: observerText('Idle'),
    merchant: observerText('Trading'),
    neutral: observerText('Neutral'),
    offline: observerText('Offline'),
    online: observerText('Online'),
    party_wait: observerText('Looking for party'),
    pk_hunting: observerText('PK hunting'),
    progress_gear: observerText('Improving gear'),
    recover: observerText('Recovering'),
    resting: observerText('Resting'),
    sell: observerText('Selling'),
    shopping: observerText('Shopping'),
    store: observerText('Store'),
    trade: observerText('Trading'),
    traveling: observerText('Traveling')
});

const RANKING_DISPLAY_LIMIT = 250;

const els = {
    observerShell: document.querySelector('.observer-shell'),
    serverLine: document.querySelector('#serverLine'),
    liveToggle: document.querySelector('#liveToggle'),
    liveLabel: document.querySelector('.live-label'),
    fitButton: document.querySelector('#fitButton'),
    zoomInButton: document.querySelector('#zoomInButton'),
    zoomOutButton: document.querySelector('#zoomOutButton'),
    filterStrip: document.querySelector('#filterStrip'),
    mapScope: document.querySelector('#mapScope'),
    mapScopeName: document.querySelector('#mapScopeName'),
    clearMapScope: document.querySelector('#clearMapScope'),
    npcMapScope: document.querySelector('#npcMapScope'),
    npcMapScopeName: document.querySelector('#npcMapScopeName'),
    clearNpcMapScope: document.querySelector('#clearNpcMapScope'),
    actorSearch: document.querySelector('#actorSearch'),
    minLevelFilter: document.querySelector('#minLevelFilter'),
    maxLevelFilter: document.querySelector('#maxLevelFilter'),
    classFilter: document.querySelector('#classFilter'),
    clearActorFilters: document.querySelector('#clearActorFilters'),
    worldMap: document.querySelector('#worldMap'),
    tileLayer: document.querySelector('#tileLayer'),
    gridLines: document.querySelector('#gridLines'),
    regionLabels: document.querySelector('#regionLabels'),
    pointsLayer: document.querySelector('#pointsLayer'),
    raidBossLayer: document.querySelector('#raidBossLayer'),
    mammonLayer: document.querySelector('#mammonLayer'),
    npcSpawnLayer: document.querySelector('#npcSpawnLayer'),
    selectedCard: document.querySelector('#selectedCard'),
    selectedInspector: document.querySelector('#selectedInspector'),
    botsTotal: document.querySelector('#botsTotal'),
    playersTotal: document.querySelector('#playersTotal'),
    populationSubline: document.querySelector('#populationSubline'),
    phaseBars: document.querySelector('#phaseBars'),
    marketScope: document.querySelector('#marketScope'),
    marketWts: document.querySelector('#marketWts'),
    marketWtb: document.querySelector('#marketWtb'),
    marketTrades: document.querySelector('#marketTrades'),
    marketAdena: document.querySelector('#marketAdena'),
    marketTowns: document.querySelector('#marketTowns'),
    marketTopItem: document.querySelector('#marketTopItem'),
    marketRecentTrades: document.querySelector('#marketRecentTrades'),
    marketTradeTop: document.querySelector('#marketTradeTop'),
    actorList: document.querySelector('#actorList'),
    lastRefresh: document.querySelector('#lastRefresh'),
    visibleCount: document.querySelector('#visibleCount'),
    inspectorFreshness: document.querySelector('#inspectorFreshness'),
    openRankings: document.querySelector('#openRankings'),
    rankingsModal: document.querySelector('#rankingsModal'),
    closeRankings: document.querySelector('#closeRankings'),
    rankingTabs: document.querySelector('#rankingTabs'),
    rankingRace: document.querySelector('#rankingRace'),
    rankingClass: document.querySelector('#rankingClass'),
    rankingPodium: document.querySelector('#rankingPodium'),
    rankingScope: document.querySelector('#rankingScope'),
    rankingList: document.querySelector('#rankingList'),
    openRaidBosses: document.querySelector('#openRaidBosses'),
    closeRaidBosses: document.querySelector('#closeRaidBosses'),
    raidBossesModal: document.querySelector('#raidBossesModal'),
    raidBossFilters: document.querySelector('#raidBossFilters'),
    raidBossMinLevel: document.querySelector('#raidBossMinLevel'),
    raidBossMaxLevel: document.querySelector('#raidBossMaxLevel'),
    raidBossSearch: document.querySelector('#raidBossSearch'),
    raidBossSummary: document.querySelector('#raidBossSummary'),
    raidBossScope: document.querySelector('#raidBossScope'),
    raidBossList: document.querySelector('#raidBossList'),
    raidBossAliveCount: document.querySelector('#raidBossAliveCount'),
    openClans: document.querySelector('#openClans'),
    closeClans: document.querySelector('#closeClans'),
    clansModal: document.querySelector('#clansModal'),
    clanCount: document.querySelector('#clanCount'),
    clanSummary: document.querySelector('#clanSummary'),
    clanSortTabs: document.querySelector('#clanSortTabs'),
    clanSearch: document.querySelector('#clanSearch'),
    clanScope: document.querySelector('#clanScope'),
    clanList: document.querySelector('#clanList'),
    clanManagerDialog: document.querySelector('#clanManagerDialog'),
    clanManagerContent: document.querySelector('#clanManagerContent'),
    clanDetail: document.querySelector('#clanDetail')
};

const DEFAULT_TILES = window.WorldObserverMapAtlas.metadata;

const RAID_BOSS_STATUS_LABELS = Object.freeze({
    alive: observerText('In world'),
    respawning: observerText('Respawning'),
    missing: observerText('Not in world')
});

function svgEl(name, attrs = {}) {
    const node = document.createElementNS('http://www.w3.org/2000/svg', name);
    Object.entries(attrs).forEach(([key, value]) => node.setAttribute(key, value));
    return node;
}

function escapeHtml(value) {
    return WorldObserverFormat.escapeHtml(value);
}

function text(value, fallback = '—') {
    return escapeHtml(value === null || value === undefined || value === '' ? fallback : value);
}

function number(value, fallback = '—') {
    if (value === null || value === undefined || value === '') return fallback;
    const parsed = Number(value);
    return Number.isFinite(parsed) ? parsed.toLocaleString(globalThis.WorldObserverI18n?.locale) : fallback;
}

function formatDuration(ms) {
    const totalSeconds = Math.max(0, Math.floor(Number(ms || 0) / 1000));
    const hours = Math.floor(totalSeconds / 3600);
    const minutes = Math.floor((totalSeconds % 3600) / 60);
    const seconds = totalSeconds % 60;
    if (hours > 0) return observerText('{0}h {1}m', hours, minutes);
    if (minutes > 0) return observerText('{0}m {1}s', minutes, seconds);
    return `${seconds}s`;
}

function formatTime(timestamp) {
    if (!timestamp) return '—';
    return new Date(Number(timestamp)).toLocaleTimeString(globalThis.WorldObserverI18n?.locale || 'en', { hour: '2-digit', minute: '2-digit', second: '2-digit' });
}

function compactNumber(value) {
    return WorldObserverFormat.compactAmount(value);
}

function formatRelative(timestamp) {
    if (!timestamp) return observerText('no update');
    const seconds = Math.max(0, Math.round((Date.now() - Number(timestamp)) / 1000));
    if (seconds < 5) return observerText('just now');
    if (seconds < 60) return observerText('{0}s ago', seconds);
    const minutes = Math.floor(seconds / 60);
    if (minutes < 60) return observerText('{0}m ago', minutes);
    const hours = Math.floor(minutes / 60);
    if (hours < 24) return observerText('{0}h{1} ago', hours, minutes % 60 ? (' ' + observerText('{0}m', minutes % 60)) : '');
    const days = Math.floor(hours / 24);
    return observerText('{0}d{1} ago', days, hours % 24 ? (' ' + observerText('{0}h', hours % 24)) : '');
}

function clamp(value, min, max) {
    return Math.max(min, Math.min(max, value));
}

function mapMeta() {
    const tiles = DEFAULT_TILES;
    const width = (tiles.x.max - tiles.x.min + 1) * tiles.blockPx;
    const height = (tiles.y.max - tiles.y.min + 1) * tiles.blockPx;
    return { ...tiles, width, height };
}

function clampViewport(viewport) {
    const tiles = mapMeta();
    const minWidth = 240;
    const minHeight = 170;
    const width = clamp(viewport.width, minWidth, tiles.width);
    const height = clamp(viewport.height, minHeight, tiles.height);
    return {
        x: clamp(viewport.x, 0, Math.max(0, tiles.width - width)),
        y: clamp(viewport.y, 0, Math.max(0, tiles.height - height)),
        width,
        height
    };
}

function worldToMap(loc) {
    const tiles = mapMeta();
    const locX = Number(loc?.locX || 0);
    const locY = Number(loc?.locY || 0);
    const blockX = Math.floor(locX / tiles.blockSize) + tiles.x.mid;
    const blockY = Math.floor(locY / tiles.blockSize) + tiles.y.mid;
    let modX = (locX / tiles.blockSize) % 1;
    let modY = (locY / tiles.blockSize) % 1;
    if (modX < 0) modX += 1;
    if (modY < 0) modY += 1;

    return {
        x: ((blockX - tiles.x.min) * tiles.blockPx) + (modX * tiles.blockPx),
        y: ((blockY - tiles.y.min) * tiles.blockPx) + (modY * tiles.blockPx)
    };
}

function project(loc) {
    const point = worldToMap(loc);
    const tiles = mapMeta();
    return {
        x: clamp(point.x, 18, tiles.width - 18),
        y: clamp(point.y, 18, tiles.height - 18)
    };
}

function setViewBox() {
    const viewport = state.viewport || { x: 0, y: 0, width: mapMeta().width, height: mapMeta().height };
    els.worldMap.setAttribute('viewBox', `${viewport.x} ${viewport.y} ${viewport.width} ${viewport.height}`);
}

function setSvgViewBox() {
    const tiles = mapMeta();
    // Extend the ocean through the SVG's aspect-ratio gutters as well as the atlas.
    for (const backdrop of els.worldMap.querySelectorAll('.sea, .ocean-texture')) {
        backdrop.setAttribute('x', -tiles.width);
        backdrop.setAttribute('y', -tiles.height);
        backdrop.setAttribute('width', tiles.width * 3);
        backdrop.setAttribute('height', tiles.height * 3);
    }

    if (!state.viewport) {
        const rect = els.worldMap.getBoundingClientRect();
        const aspect = rect.width > 0 && rect.height > 0 ? rect.width / rect.height : 1.35;
        const center = worldToMap({ locX: 30000, locY: 90000 });
        const width = 8000, height = Math.min(tiles.height, width / aspect);
        state.viewport = clampViewport({ x: center.x - width / 2, y: center.y - height / 2, width, height });
    }

    if (!state.fit || !state.snapshot) {
        state.viewport = clampViewport(state.viewport);
        setViewBox();
        return;
    }

    const locs = filteredActors().filter(isSurfaceActor).map(mapLocation).filter(Boolean);
    if (!locs.length) {
        state.viewport = { x: 0, y: 0, width: tiles.width, height: tiles.height };
        setViewBox();
        return;
    }

    const points = locs.map(worldToMap);
    const xs = points.map((point) => point.x);
    const ys = points.map((point) => point.y);
    const pad = 900;
    const minX = clamp(Math.min(...xs) - pad, 0, tiles.width);
    const minY = clamp(Math.min(...ys) - pad, 0, tiles.height);
    const maxX = clamp(Math.max(...xs) + pad, 0, tiles.width);
    const maxY = clamp(Math.max(...ys) + pad, 0, tiles.height);
    state.viewport = clampViewport({
        x: minX,
        y: minY,
        width: Math.max(1800, maxX - minX),
        height: Math.max(1200, maxY - minY)
    });
    setViewBox();
}

function clientToMapPoint(clientX, clientY) {
    const viewport = state.viewport || { x: 0, y: 0, width: mapMeta().width, height: mapMeta().height };
    const metrics = mapViewportMetrics(viewport);
    return {
        x: viewport.x + ((clientX - metrics.left) / metrics.scale),
        y: viewport.y + ((clientY - metrics.top) / metrics.scale)
    };
}

function mapViewportMetrics(viewport = state.viewport || { x: 0, y: 0, width: mapMeta().width, height: mapMeta().height }) {
    return MapViewport.metrics(viewport, els.worldMap.getBoundingClientRect());
}

function withMapMetrics(render) {
    if (activeMapMetrics) return render();
    activeMapMetrics = mapViewportMetrics();
    try { return render(); }
    finally { activeMapMetrics = null; }
}

function visibleMapViewport() {
    return (activeMapMetrics || mapViewportMetrics()).visible;
}

function applyViewport(viewport) {
    state.fit = false;
    els.fitButton.classList.remove('is-live');
    state.viewport = clampViewport(viewport);
    scheduleMapViewportRender();
}

function phaseColor(item) {
    if (item.isPk) return COLORS.pk;
    if (item.kind === 'player') return COLORS.player;
    if (item.mode === 'merchant') return COLORS.merchant;
    if (item.blockers?.includes('dead')) return COLORS.dead;
    return COLORS[item.phase] || COLORS.cold;
}

// Each world delta replaces changed rows and retains the other row objects.
const mapActorRows = new WeakMap();
function asMapActor(row, kind) {
    let actor = mapActorRows.get(row);
    if (!actor) {
        actor = kind === 'bot' ? { ...row, kind } : {
            ...row, kind, phase: 'player', mode: 'player', role: 'player',
            intent: row.intent || (row.online ? 'online' : 'offline')
        };
        mapActorRows.set(row, actor);
    }
    return actor;
}

let actorList;
function actors() {
    const snap = state.snapshot;
    if (!snap) return [];
    if (!actorList || actorList.bots !== snap.bots || actorList.players !== snap.players) {
        actorList = { bots: snap.bots, players: snap.players, rows: [
            ...snap.bots.map(row => asMapActor(row, 'bot')),
            ...snap.players.map(row => asMapActor(row, 'player'))
        ] };
    }
    return actorList.rows;
}

function clanMapName(clanId) {
    const id = Number(clanId);
    return clanItems().find((clan) => Number(clan.id) === id)?.name
        || (Number(state.clanDetail?.clan?.id) === id ? state.clanDetail.clan.name : null)
        || observerText('Clan #{0}', id);
}

function resetClanMapFilters() {
    state.phase = 'all';
    state.search = '';
    state.minLevel = null;
    state.maxLevel = null;
    state.classKey = 'all';
    state.classOptionsSignature = null;
    state.clusterScope = null;
    state.selectedRaidBossId = null;
    if (els.actorSearch) els.actorSearch.value = '';
    if (els.minLevelFilter) els.minLevelFilter.value = '';
    if (els.maxLevelFilter) els.maxLevelFilter.value = '';
    els.filterStrip?.querySelectorAll('.filter').forEach((button) => {
        button.classList.toggle('is-active', button.dataset.phase === 'all');
    });
}

function setClanMapScope(clanId, clanName = null, { resetFilters = false } = {}) {
    const id = Number(clanId) || null;
    if (resetFilters) resetClanMapFilters();
    const existingKeys = Number(state.clanMapScope?.id) === id ? state.clanMapScope.actorKeys : null;
    if (!id) state.clanMapRequest += 1;
    state.clanMapScope = id ? {
        id,
        name: clanName || (Number(state.clanMapScope?.id) === id ? state.clanMapScope.name : null) || clanMapName(id),
        actorKeys: existingKeys
    } : null;
    renderMapScope();
}

function clanScopedActors() {
    const items = eligibleActors();
    const scope = state.clanMapScope;
    if (!scope) return items;
    if (!scope.actorKeys) return [];
    return items.filter((actor) => scope.actorKeys.has(actorKey(actor)));
}

async function loadClanMapMembers(clanId) {
    const id = Number(clanId);
    if (!id) return;
    const requestId = ++state.clanMapRequest;
    try {
        const response = await fetch(`/observer/api/clan/${encodeURIComponent(id)}`, { cache: 'no-store' });
        if (!response.ok) throw new Error(`HTTP ${response.status}`);
        const detail = await response.json();
        if (requestId !== state.clanMapRequest || Number(state.clanMapScope?.id) !== id) return;
        state.clanMapScope.name = detail.clan?.name || state.clanMapScope.name;
        state.clanMapScope.actorKeys = new Set((detail.members || [])
            .filter((member) => Number(member.id))
            .map((member) => `${member.kind === 'player' ? 'player' : 'bot'}:${Number(member.id)}`));
        state.classOptionsSignature = null;
        renderClassFilter();
        renderFilteredActorViews();
        renderSelected();
        focusClanMap();
    } catch (error) {
        if (requestId !== state.clanMapRequest || Number(state.clanMapScope?.id) !== id) return;
        state.clanMapScope.actorKeys = new Set();
        state.clanMapScope.error = error.message;
        renderMapScope();
        renderFilteredActorViews();
    }
}

function renderMapScope() {
    if (!els.mapScope || !els.mapScopeName) return;
    const scope = state.clanMapScope;
    els.mapScope.hidden = !scope;
    const raidBossFilter = els.filterStrip?.querySelector('[data-phase="raidbosses"]');
    if (raidBossFilter) raidBossFilter.hidden = Boolean(scope);
    if (!scope) return;
    const mapped = clanScopedActors().filter((actor) => isSurfaceActor(actor) && mapLocation(actor)).length;
    const suffix = scope.error ? observerText('unavailable') : scope.actorKeys ? observerText('{0} mapped', number(mapped)) : observerText('loading…');
    els.mapScopeName.textContent = `${scope.name || clanMapName(scope.id)} · ${suffix}`;
}

function focusClanMap() {
    if (!state.clanMapScope || !state.snapshot) return;
    const points = clanScopedActors()
        .filter((actor) => isSurfaceActor(actor) && mapLocation(actor))
        .map((actor) => worldToMap(mapLocation(actor)));
    if (points.length) focusMapPoints(points, 70);
}

function showClanOnMap(clanId, clanName = null) {
    const id = Number(clanId);
    if (!id) return;
    commitRoute({ name: 'world', clanId: id });
    applyRoute({ name: 'world', clanId: id, clanName });
}

function clearClanMapScope({ updateRoute = true, resetViewport = true } = {}) {
    setClanMapScope(null);
    state.classOptionsSignature = null;
    if (updateRoute) commitRoute({ name: 'world' });
    renderClassFilter();
    renderFilterCounts();
    if (resetViewport) {
        state.fit = true;
        els.fitButton.classList.add('is-live');
        setSvgViewBox();
        renderLabels();
    }
    renderPoints();
    renderRoster();
    renderSelected();
}

function raidBossItems() {
    return state.snapshot?.raidBosses?.bosses || [];
}

function raidBossStatusLabel(status) {
    return RAID_BOSS_STATUS_LABELS[status] || RAID_BOSS_STATUS_LABELS.missing;
}

function filteredRaidBosses() {
    const query = state.raidBossSearch.trim().toLowerCase();
    const minLevel = Number(els.raidBossMinLevel.value || -Infinity);
    const maxLevel = Number(els.raidBossMaxLevel.value || Infinity);
    return raidBossItems().filter((boss) => {
        if (state.raidBossFilter !== 'all' && boss.status !== state.raidBossFilter) return false;
        if (boss.level < minLevel || boss.level > maxLevel) return false;
        if (!query) return true;
        return [boss.name, boss.location?.name, boss.level, boss.id]
            .filter((value) => value !== null && value !== undefined)
            .join(' ')
            .toLowerCase()
            .includes(query);
    });
}

function renderRaidBosses() {
    const raidBossState = state.snapshot?.raidBosses;
    const counts = raidBossState?.counts || { alive: 0, respawning: 0, missing: 0 };
    const scrollTop = els.raidBossList?.scrollTop || 0;
    if (els.raidBossAliveCount) els.raidBossAliveCount.textContent = Number(counts.alive || 0).toLocaleString(globalThis.WorldObserverI18n?.locale);
    if (!els.raidBossList || !els.raidBossSummary || !els.raidBossScope) return;
    if (!raidBossState) {
        els.raidBossSummary.textContent = observerText('Waiting for raid-boss data.');
        els.raidBossScope.textContent = observerText('0 bosses');
        els.raidBossList.innerHTML = `<div class="list-empty">${observerText('Waiting for raid-boss data.')}</div>`;
        return;
    }

    els.raidBossSummary.textContent = observerText('{0} in world · {1} respawning · {2} missing · {3} total', number(counts.alive), number(counts.respawning), number(counts.missing), number(raidBossState.total));
    const bosses = filteredRaidBosses();
    els.raidBossScope.textContent = observerText(bosses.length === 1 ? '{0} boss' : '{0} bosses', number(bosses.length));
    els.raidBossList.innerHTML = bosses.length
        ? bosses.map((boss) => {
            const canShowOnMap = boss.status === 'alive' && boss.loc;
            const detailHref = Router.href({ name: 'knowledge-npcs', id: boss.id });
            const timer = boss.status === 'alive'
                ? observerText('In world')
                : boss.status === 'respawning'
                    ? formatDuration(Math.max(0, Number(boss.respawnAt || 0) - Date.now()))
                    : observerText('Not found');
            return `<div class="raid-boss-row" role="listitem">
                <i class="raid-boss-dot ${escapeHtml(boss.status)}" aria-hidden="true"></i>
                <span class="raid-boss-identity"><a href="${detailHref}">${text(boss.name)}</a><span>${observerText('Lv {0}', number(boss.level, '?'))}</span></span>
                <span class="raid-boss-location"><strong>${text(boss.location?.name, observerText('Unknown location'))}</strong><span>${boss.location?.area?.mapAnchor ? observerText('Dungeon entrance on map') : observerText('Surface location')}</span></span>
                <span class="raid-boss-timer"><strong>${text(timer)}</strong><span>${text(raidBossStatusLabel(boss.status))}</span></span>
                ${canShowOnMap ? `<button class="raid-boss-map-button" type="button" data-raid-boss-map-id="${escapeHtml(boss.id)}" aria-label="${observerText('Show {0} on map', escapeHtml(boss.name))}">${observerText('Show on map')}</button>` : ''}
            </div>`;
        }).join('')
        : `<div class="list-empty">${observerText('No raid bosses match this filter.')}</div>`;
    els.raidBossList.scrollTop = scrollTop;
}

function rankingValue(actor, metric = state.rankingMetric) {
    const value = Leaderboards.metricValue(actor, metric);
    if (metric === 'level') return { primary: observerText('Lv {0}', number(value, 1)), secondary: observerText('{0} EXP', number(actor.exp || 0)) };
    if (metric === 'adena') return { primary: `${compactNumber(value)} A`, secondary: `${number(value)} Adena` };
    return { primary: `${compactNumber(value)} A`, secondary: observerText('estimated value') };
}

function rankingActorMeta(actor) {
    const phase = actor.kind === 'player' ? observerText('Online player') : phaseLabel(actor.phase || 'cold');
    return `${Leaderboards.raceName(actor) || observerText('Unknown race')} · ${phase}`;
}

function setRankingSelect(select, firstLabel, options, selected) {
    const html = [
        `<option value="all">${firstLabel}</option>`,
        ...options.map((option) => `<option value="${escapeHtml(option.key)}">${text(option.label)}</option>`)
    ].join('');
    if (select.innerHTML !== html) select.innerHTML = html;
    select.value = selected;
}

function renderRankingFilters(items) {
    const races = Leaderboards.raceOptions(items);
    if (state.rankingRaceKey !== 'all' && !races.some((option) => option.key === state.rankingRaceKey)) {
        state.rankingRaceKey = 'all';
    }
    const classes = Leaderboards.classOptions(items, state.rankingRaceKey);
    if (state.rankingClassKey !== 'all' && !classes.some((option) => option.key === state.rankingClassKey)) {
        state.rankingClassKey = 'all';
    }
    setRankingSelect(els.rankingRace, observerText('All races'), races, state.rankingRaceKey);
    setRankingSelect(els.rankingClass, observerText('All classes'), classes, state.rankingClassKey);
}

function renderRankings() {
    if (!state.snapshot) {
        els.rankingPodium.innerHTML = '';
        els.rankingList.innerHTML = `<div class="list-empty">${observerText('Waiting for the world snapshot.')}</div>`;
        els.rankingScope.textContent = observerText('0 characters');
        return;
    }

    const items = actors();
    renderRankingFilters(items);
    const ranked = Leaderboards.rankActors(items, state.rankingMetric, {
        raceKey: state.rankingRaceKey,
        classKey: state.rankingClassKey
    });
    const scrollTop = els.rankingList.scrollTop;
    const displayed = ranked.slice(0, RANKING_DISPLAY_LIMIT);
    els.rankingScope.textContent = ranked.length > displayed.length
        ? observerText('Top {0} of {1} characters', number(displayed.length), number(ranked.length))
        : observerText(ranked.length === 1 ? '{0} character' : '{0} characters', number(ranked.length));
    els.rankingPodium.innerHTML = ranked.slice(0, 3).map((actor, index) => {
        const value = rankingValue(actor);
        return `<button class="podium-entry" type="button" data-ranking-id="${escapeHtml(actor.id)}" data-ranking-kind="${escapeHtml(actor.kind)}">
            <span class="podium-rank">#${index + 1}</span>
            <strong>${text(actor.isPk ? `PK ${actor.name}` : actor.name)}</strong>
            <span>${text(value.primary)} · ${text(actorClassName(actor))}</span>
        </button>`;
    }).join('');
    els.rankingList.innerHTML = displayed.length ? displayed.map((actor, index) => {
        const value = rankingValue(actor);
        return `<div role="listitem"><button class="ranking-row" type="button" data-ranking-id="${escapeHtml(actor.id)}" data-ranking-kind="${escapeHtml(actor.kind)}">
            <span class="ranking-position">#${number(index + 1)}</span>
            <span class="ranking-identity"><strong>${text(actor.isPk ? `PK ${actor.name}` : actor.name)}</strong><span>${text(rankingActorMeta(actor))}</span></span>
            <span class="ranking-class"><strong>${text(actorClassName(actor))}</strong><span>${observerText('Level {0}', number(actor.level, '?'))}</span></span>
            <span class="ranking-kind ${escapeHtml(actor.kind)}">${text(actor.kind === 'player' ? observerText('Player') : phaseLabel(actor.phase || 'bot'))}</span>
            <span class="ranking-value">${text(value.primary)}<small>${text(value.secondary)}</small></span>
        </button></div>`;
    }).join('') : `<div class="list-empty">${observerText('No characters match these filters.')}</div>`;
    els.rankingList.scrollTop = scrollTop;
}

function openRankings({ updateRoute = true } = {}) {
    setApplicationView({ name: 'rankings' });
    if (state.clanMapScope) clearClanMapScope({ updateRoute: false });
    if (state.raidBossOpen) closeRaidBosses({ updateRoute: false });
    if (state.clanOpen) closeClans({ updateRoute: false });
    state.rankingOpen = true;
    state.rankingFocusReturn = document.activeElement;
    renderRankings();
    els.rankingsModal.hidden = false;
    document.body.classList.add('rankings-open');
    requestAnimationFrame(() => els.closeRankings.focus());
    if (updateRoute) commitRoute({ name: 'rankings' });
}

function closeRankings({ updateRoute = true } = {}) {
    if (!state.rankingOpen) return;
    state.rankingOpen = false;
    els.rankingsModal.hidden = true;
    if (!state.raidBossOpen && !state.clanOpen) document.body.classList.remove('rankings-open');
    state.rankingFocusReturn?.focus?.();
    state.rankingFocusReturn = null;
    if (updateRoute) { commitRoute({ name: 'world' }); setApplicationView({ name: 'world' }); }
}

function openRaidBosses({ updateRoute = true } = {}) {
    setApplicationView({ name: 'raid-bosses' });
    if (state.clanMapScope) clearClanMapScope({ updateRoute: false });
    if (state.rankingOpen) closeRankings({ updateRoute: false });
    if (state.clanOpen) closeClans({ updateRoute: false });
    state.raidBossOpen = true;
    state.raidBossFocusReturn = document.activeElement;
    renderRaidBosses();
    els.raidBossesModal.hidden = false;
    document.body.classList.add('rankings-open');
    requestAnimationFrame(() => els.closeRaidBosses.focus());
    if (updateRoute) commitRoute({ name: 'raid-bosses' });
}

function closeRaidBosses({ updateRoute = true } = {}) {
    if (!state.raidBossOpen) return;
    state.raidBossOpen = false;
    els.raidBossesModal.hidden = true;
    if (!state.rankingOpen && !state.clanOpen) document.body.classList.remove('rankings-open');
    state.raidBossFocusReturn?.focus?.();
    state.raidBossFocusReturn = null;
    if (updateRoute) { commitRoute({ name: 'world' }); setApplicationView({ name: 'world' }); }
}

function clanItems() {
    return Array.isArray(state.clanDirectory?.clans) ? state.clanDirectory.clans : [];
}

function filteredClans() {
    const query = String(state.clanSearch || '').trim().toLowerCase();
    return clanItems().filter((clan) => {
        if (!query) return true;
        return [clan.name, clan.leaderName, clan.level, clan.memberCount, clan.botMembers]
            .filter((value) => value !== null && value !== undefined)
            .join(' ')
            .toLowerCase()
            .includes(query);
    }).sort((left, right) => {
        const primary = state.clanSort === 'members'
            ? Number(right.memberCount || 0) - Number(left.memberCount || 0)
            : Number(right.level || 0) - Number(left.level || 0);
        return primary
            || Number(right.memberCount || 0) - Number(left.memberCount || 0)
            || String(left.name).localeCompare(String(right.name));
    });
}

function clanSortLabel() {
    return observerText(state.clanSort === 'members' ? 'members' : 'level');
}

function clanOverviewSignature(clan) {
    if (!clan) return null;
    return JSON.stringify([
        clan.crestId,
        clan.crestUrl,
        clan.updatedAt,
        clan.memberCount,
        clan.onlineMembers,
        clan.hotMembers,
        clan.averageLevel,
        clan.highestLevel,
        clan.lowestLevel,
        clan.warehouse,
        clan.contributions,
        clan.market,
        clan.actions,
        clan.operations,
        clan.goal,
        clan.strategy
    ]);
}

function revealSelectedClan() {
    requestAnimationFrame(() => {
        els.clanList?.querySelector('.clan-row.is-selected')?.scrollIntoView({ block: 'nearest' });
    });
}

function clanCrestMarkup(clan, size = 'small') {
    if (!clan?.crestUrl) return '';
    const label = observerText('{0} crest', clan.name || observerText('Clan'));
    return `<span class="clan-crest clan-crest-${size}"><img src="${escapeHtml(clan.crestUrl)}" alt="${escapeHtml(label)}" loading="lazy"></span>`;
}

function renderClans({ renderDetail = true } = {}) {
    const directory = state.clanDirectory;
    const totals = directory?.totals || { members: 0, bots: 0, players: 0, online: 0, autonomous: 0, playerManaged: 0 };
    const clans = filteredClans();
    if (els.clanCount) els.clanCount.textContent = Number(directory?.total || 0).toLocaleString(globalThis.WorldObserverI18n?.locale);
    if (els.clanSummary) {
        els.clanSummary.textContent = directory
            ? observerText('{0} clans · {1} bots · {2} autonomous · {3} player-managed', number(directory.total), number(totals.bots), number(totals.autonomous), number(totals.playerManaged))
            : observerText('Waiting for clan data.');
    }
    if (els.clanScope) {
        els.clanScope.textContent = directory
            ? `${number(clans.length)} ${observerText(clans.length === 1 ? 'clan' : 'clans')}`
            : observerText('0 clans');
    }
    const sortHint = els.clanList?.previousElementSibling?.querySelector('span:last-child');
    if (sortHint) sortHint.textContent = observerText('Sorted by {0}', clanSortLabel());
    if (!els.clanList) return;
    if (state.clanError && !directory) {
        els.clanList.innerHTML = `<div class="list-empty">${observerText('Clan data failed: {0}', text(state.clanError))}</div>`;
        if (renderDetail) renderClanDetail();
        return;
    }
    els.clanList.innerHTML = clans.length ? clans.map((clan) => `
        <button class="clan-row${Number(clan.id) === Number(state.selectedClanId) ? ' is-selected' : ''}" type="button" data-clan-id="${escapeHtml(clan.id)}">
            <span class="clan-level">${observerText('L{0}', number(clan.level, 0))}</span>
            <span class="clan-identity">
                <strong class="clan-name-line">${clanCrestMarkup(clan)}<span class="clan-name">${text(clan.name, observerText('Unnamed clan'))}</span></strong>
                <span>${observerText('{0} · {1}/{2} bots', text(clan.leaderName, observerText('Unknown leader')), number(clan.botMembers), number(clan.memberCount))}</span>
            </span>
            <span class="clan-row-side"><strong>${number(clan.memberCount)}</strong><span>${observerText('members')}</span>${clanWarBadge(clan.id)}</span>
        </button>
    `).join('') : `<div class="list-empty">${observerText('No clans match this search.')}</div>`;
    if (renderDetail) renderClanDetail();
}

function clanStrategyMarkup(strategy) {
    if (!strategy) return '';
    const reasons = { progression: observerText('Investing in clan progression'), readiness: observerText('Improving group readiness'),
        leader_preference: observerText('Following the leader’s priorities'), member_welfare: observerText('Supporting clan members'),
        opportunity: observerText('Acting on a new opportunity'), recovery: observerText('Recovering after a setback'), keep_course: observerText('Continuing useful progress') };
    const percent = Math.max(0, Math.min(100, Number(strategy.percent) || 0));
    return `<section class="clan-strategy" aria-label="${observerText('Clan strategy')}">
        <div class="clan-block-title"><span>${observerText('{0}Clan strategy', uiIcon('target'))}</span><b class="clan-goal-status" data-status="${text(strategy.status)}">${text(clanOrderStatusLabel(strategy.status))}</b></div>
        <strong>${text(observerText(strategy.label))}</strong><p>${text(WorldObserverI18n.serverMessage(strategy.description))}</p>
        <div class="clan-goal-progress" role="progressbar" aria-label="${observerText('Strategy progress')}" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${percent}"><i style="width:${percent}%"></i></div>
        <div class="clan-strategy-progress"><span>${number(strategy.progress)} / ${number(strategy.required)} ${text(observerText(strategy.unit))}</span><b>${percent}%</b></div>
        <p>${observerText('Clan progress ·')} <strong>${observerText('{0} upgrades completed overall', number(strategy.achievements?.upgrades))}</strong></p>
        <p>${text(reasons[strategy.reason] || reasons.leader_preference)}</p>
        <details><summary>${observerText('Decision details')}</summary><p>${observerText('{0} · Requests: {1} · Input tokens: {2} · Output tokens: {3}',
            strategy.source === 'llm' ? observerText('Model decision') : observerText('Automatic fallback'),
            number(strategy.inference?.requests), number(strategy.inference?.promptTokens), number(strategy.inference?.completionTokens))}</p></details>
    </section>`;
}

function clanGoalSummary(goal, clan = null) {
    if (!goal) return clan?.automated
        ? { title: observerText('No active goal'), progress: observerText('Waiting'), percent: 0, meta: observerText('Waiting for the next clan decision') }
        : { title: observerText('No active goal'), progress: observerText('Player directed'), percent: 0, meta: observerText('No clan objective has been selected') };
    const target = goal.target?.itemName || goal.target?.npcName || observerText(goal.plan?.label) || uiLabel('type', goal.type, observerText('Operation'));
    const progressValue = Number(goal.progress || 0);
    const required = Number(goal.required || 0);
    const progress = required > 0 ? `${number(progressValue)}/${number(required)}` : observerText('Waiting');
    const status = uiLabel('status', goal.status || 'active');
    const plan = uiLabel('plan', goal.plan?.kind, null);
    const reason = uiLabel('reason', goal.plan?.reasonCode, null);
    return {
        title: target,
        progress,
        percent: required > 0 ? Math.max(0, Math.min(100, Math.round((progressValue / required) * 100))) : 0,
        itemId: Number(goal.target?.itemId || 0) || null,
        iconUrl: goal.target?.iconUrl || null,
        meta: [status, reason || plan].filter(Boolean).join(' · ')
    };
}

function clanAutomaticGoalMarkup(goal, clan, label = observerText('Automatic goal')) {
    const summary = clanGoalSummary(goal, clan);
    const recipient = goal?.target?.memberName;
    const status = goal ? clanOrderStatusLabel(goal.status) : observerText('Waiting');
    const route = uiLabel('plan', goal?.plan?.kind, null);
    return `<section class="clan-automatic-goal" aria-label="${text(label)}">
        <div class="clan-order-current">
            <span class="clan-order-current-icon">${summary.iconUrl ? `<img src="${text(summary.iconUrl)}" alt="${text(summary.title)}">` : uiIcon(goal?.type === 'adena' ? 'coins' : 'target')}</span>
            <div class="clan-order-current-copy"><span>${text(label)}${route ? ` · ${text(route)}` : ''}</span><strong>${text(summary.title)}</strong><small>${recipient ? observerText('For {0}', text(recipient)) : goal?.target?.itemId ? observerText('Delivery: Clan warehouse') : observerText('Clan progression')}</small></div>
            <b class="clan-goal-status" data-status="${text(goal?.status || 'idle')}">${text(status)}</b>
        </div>
        ${goal?.required > 0 ? `<div class="clan-order-progress" role="progressbar" aria-label="${observerText('{0} progress', text(label))}" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${summary.percent}"><i style="width:${summary.percent}%"></i></div><div class="clan-automatic-progress"><span>${observerText('Progress')}</span><strong>${text(summary.progress)}</strong></div>` : ''}
        <p class="clan-goal-explanation">${text(summary.meta)}</p>
    </section>`;
}

function resetClanCrestDraft() {
    state.clanCrestSource?.close?.();
    state.clanCrestSource = null;
    state.clanCrestDraft = null;
    state.clanCrestSaving = false;
}

function resetClanCrestGeneration() {
    state.clanCrestGeneration.controller?.abort();
    state.clanCrestGeneration = { prompt: '', monogram: '', candidates: [] };
}

function resetClanOrderDraft() {
    window.clearTimeout(state.clanOrderSearchTimer);
    state.clanOrderSearchTimer = null;
    state.clanOrderSearchRequest += 1;
    state.clanOrderDraft = null;
    state.clanOrderItems = [];
    state.clanOrderSearchLoading = false;
    state.clanOrderSearchError = null;
    state.clanOrderSaving = false;
    state.clanOrderMessage = null;
    state.clanOrderConflict = false;
    state.clanOrderCancelPending = false;
}

function clanOrderDraft() {
    if (!state.clanOrderDraft) {
        state.clanOrderDraft = {
            item: null,
            query: '',
            amount: 1,
            strategy: 'auto',
            maxUnitPrice: '',
            budget: '',
            memberIds: null
        };
    }
    return state.clanOrderDraft;
}

function clanOrderSettings(order) {
    return {
        itemId: Number(order.itemId), amount: Number(order.amount), strategy: order.strategy,
        maxUnitPrice: Number(order.maxUnitPrice), budget: Number(order.budget),
        memberIds: [...order.memberIds].map(Number).sort((left, right) => left - right),
        paused: order.status === 'paused'
    };
}

function startClanOrderEditor(mode) {
    resetClanOrderDraft();
    state.clanManagerOpen = true;
    state.clanManagerTab = 'goal';
    const order = mode === 'edit' ? state.clanDetail?.order : null;
    const draft = clanOrderDraft();
    draft.mode = order ? 'edit' : 'new';
    if (order) {
        Object.assign(draft, {
            orderId: order.id,
            revision: order.revision,
            expectedSettings: clanOrderSettings(order),
            item: { id: order.itemId, name: order.itemName, iconUrl: order.iconUrl },
            query: order.itemName,
            amount: order.amount,
            strategy: order.strategy,
            maxUnitPrice: order.maxUnitPrice || '',
            budget: order.budget || '',
            memberIds: order.memberIds.length ? [...order.memberIds] : null
        });
    }
    renderClanDetail();
    if (draft.strategy === 'craft') loadClanCraftPreview();
    requestAnimationFrame(() => els.clansModal?.querySelector(order ? '[data-clan-order-amount]' : '[data-clan-order-search]')?.focus());
}

function clanGoalExplanation(clan, order = null) {
    const goal = clan.goal;
    if (order) {
        const delivery = order.plan?.delivery;
        const destination = delivery?.kind === 'best_upgrade'
            ? observerText('Equipment is issued to compatible bots who benefit most. Progress counts issued items; {0} waiting in the warehouse.', number(delivery.warehouseAmount || 0))
            : observerText('Progress counts the target item currently held in the shared clan warehouse, including existing stock.');
        const work = order.status !== 'paused' && order.strategy === 'craft' ? clanCraftReason(order.plan?.reasonCode) : order.status === 'paused' ? observerText('Work is paused until you resume this goal.')
            : order.plan?.reasonCode === 'no_equipment_beneficiary' ? observerText('Waiting for a clan bot who can use this item as an upgrade.')
                : order.plan?.reasonCode === 'item_source_unavailable' ? observerText('No suitable drop source found. Try buying from the market or choose another item.')
                    : order.plan?.reasonCode === 'warehouse_delivery_pending' ? observerText('Items are collected; waiting for a recipient to become available.')
                        : order.plan?.kind === 'farm' ? observerText('Farming {0}.', clan.goal?.target?.npcName || order.plan?.sourceName || observerText('a known drop source'))
                            : order.plan?.kind === 'market' ? observerText('Looking for market offers within your price and budget limits.') : observerText('Preparing the next step.');
        return { mode: observerText('Manual goal'), work, destination };
    }
    const work = !goal ? observerText('The clan will choose its next goal when it is ready.')
        : goal.type === 'adena' ? observerText('Members contribute Adena toward clan progression.')
            : goal.type === 'equipment' ? observerText('The clan is improving its members’ gear{0}.', goal.target?.memberName ? (' ' + observerText('for {0}', goal.target.memberName)) : '')
                : observerText('The clan is working on {0}.', goal.target?.itemName || goal.target?.npcName || observerText('its current objective'));
    return {
        mode: clan.automated ? observerText('Automatic goal') : observerText('Player directed'),
        work,
        destination: clan.automated ? observerText('The clan chooses its own goals. A manual goal takes priority; completing or cancelling it restores automatic planning.') : observerText('Add bot members to enable shared clan goals.')
    };
}

function clanCrestPixelsBase64(bytes) {
    let binary = '';
    for (let offset = 0; offset < bytes.length; offset += 1) binary += String.fromCharCode(bytes[offset]);
    return window.btoa(binary);
}

function buildClanCrestDraft(source, fileName = '') {
    const canvas = document.createElement('canvas');
    canvas.width = 16;
    canvas.height = 12;
    const context = canvas.getContext('2d', { willReadFrequently: true });
    context.clearRect(0, 0, canvas.width, canvas.height);
    context.imageSmoothingEnabled = true;
    context.imageSmoothingQuality = 'high';
    const sourceWidth = Number(source.width || source.naturalWidth);
    const sourceHeight = Number(source.height || source.naturalHeight);
    const scale = state.clanCrestFit === 'contain'
        ? Math.min(canvas.width / sourceWidth, canvas.height / sourceHeight)
        : Math.max(canvas.width / sourceWidth, canvas.height / sourceHeight);
    const width = sourceWidth * scale;
    const height = sourceHeight * scale;
    context.drawImage(source, (canvas.width - width) / 2, (canvas.height - height) / 2, width, height);
    const pixels = context.getImageData(0, 0, canvas.width, canvas.height).data;
    state.clanCrestDraft = {
        fileName,
        pixels: clanCrestPixelsBase64(pixels),
        previewUrl: canvas.toDataURL('image/png')
    };
}

function clanCrestPreview(clan) {
    const source = state.clanCrestDraft?.previewUrl || clan.crestUrl;
    return source
        ? `<img src="${escapeHtml(source)}" alt="${observerText('{0} crest preview', escapeHtml(clan.name || observerText('Clan')))}">`
        : `<span>${uiIcon('shield')}<small>${observerText('No crest')}</small></span>`;
}

function clanOrderStatusLabel(status) {
    return uiLabel('status', status || 'active');
}

function clanOrderStrategyLabel(strategy) {
    return ({ auto: observerText('Auto'), farm: observerText('Farm'), market: observerText('Market'), craft: observerText('Craft') })[strategy] || readableToken(strategy);
}

function clanOrderDelivery(order = null, item = null) {
    const delivery = order?.plan?.delivery || null;
    if (delivery?.kind === 'best_upgrade') {
        const recipient = delivery.nextRecipient || delivery.recipients?.at?.(-1) || null;
        return {
            member: true,
            title: recipient?.memberName || observerText('Best clan upgrade'),
            description: recipient
                ? observerText('{0} · Lv {1} · equipped after delivery', roleLabel(recipient.role || 'member'), number(recipient.level, '?'))
                : observerText('The server selects and equips the member who benefits most.')
        };
    }
    const kind = String(item?.kind || '');
    if (kind.startsWith('Weapon.') || kind.startsWith('Armor.')) {
        return {
            member: true,
            title: observerText('Best clan upgrade'),
            description: observerText('The server selects and equips the member who benefits most.')
        };
    }
    return {
        member: false,
        title: observerText('Clan warehouse'),
        description: observerText('Shared materials and resources remain available to the clan.')
    };
}

function clanOrderItemResultsMarkup(draft = clanOrderDraft()) {
    if (draft.item || (!String(draft.query || '').trim() && !state.clanOrderSearchLoading && !state.clanOrderSearchError)) return '';
    if (state.clanOrderSearchLoading) return `<div class="clan-order-search-empty">${observerText('Searching item catalog…')}</div>`;
    if (state.clanOrderSearchError) return `<div class="clan-order-search-empty is-error">${text(state.clanOrderSearchError)}</div>`;
    if (!state.clanOrderItems.length) return `<div class="clan-order-search-empty">${observerText('No matching items')}</div>`;
    return state.clanOrderItems.slice(0, 12).map((item) => `
        <button type="button" class="clan-order-item-result" data-clan-order-item="${escapeHtml(item.id)}">
            <span class="clan-order-item-icon">${item.iconUrl ? `<img src="${text(item.iconUrl)}" alt="" loading="lazy">` : uiIcon('target')}</span>
            <span><strong>${text(item.name)}</strong><small>#${number(item.id)} · ${text(readableToken(item.kind), observerText('Item'))}</small></span>
            <b>${item.craftable ? observerText('Craftable ·') + ' ' : ''}${item.price ? `${compactNumber(item.price)} A` : '—'}</b>
        </button>
    `).join('');
}

function renderClanOrderSearchResults() {
    const results = els.clansModal?.querySelector('[data-clan-order-results]');
    if (!results) return;
    const markup = clanOrderItemResultsMarkup();
    results.hidden = !markup;
    results.innerHTML = markup;
}

function clanOrderMarkup(clan) {
    const detail = state.clanDetail || {};
    const order = detail.order;
    const draft = state.clanOrderDraft;
    const editing = draft?.mode === 'edit';
    const members = (detail.members || []).filter((member) => member.kind === 'bot');
    const assigned = new Set((draft?.memberIds ?? members.map((member) => Number(member.id))).filter((id) => members.some((member) => Number(member.id) === Number(id))));
    const rosterReady = ['market', 'craft'].includes(draft?.strategy) ? assigned.size >= 1 : assigned.size >= 3;
    const goal = clanGoalSummary(clan.goal, clan);
    const explanation = clanGoalExplanation(clan, order);
    const message = state.clanOrderMessage;
    const itemResults = draft ? clanOrderItemResultsMarkup(draft) : '';
    const activeDelivery = clanOrderDelivery(order);
    const draftDelivery = editing ? activeDelivery : clanOrderDelivery(null, draft?.item);
    const paused = order?.status === 'paused';
    return `
        <section class="clan-order-control" aria-label="${observerText('Clan goal management')}">
            <div class="clan-management-heading">
                <div><span class="section-kicker">${text(explanation.mode)}</span><strong>${order ? observerText('Your clan goal') : observerText('Clan runs automatically')}</strong></div>
                <p>${text(explanation.destination)}</p>
                <details class="clan-goal-help"><summary>${observerText('How clan goals work')}</summary><p>${observerText('Choose an item and a total quantity. Bot members gather, buy or craft it. Equipment goes to suitable bot members; resources stay in the warehouse. Work continues when you leave Observer. Pause holds the goal; cancel returns the clan to automatic planning.')}</p></details>
            </div>
            <div class="clan-order-main">
                ${order ? `
                    <div class="clan-order-current">
                        <span class="clan-order-current-icon">${order.iconUrl ? `<img src="${text(order.iconUrl)}" alt="">` : uiIcon('target')}</span>
                        <div class="clan-order-current-copy">
                            <span>${text(clanOrderStatusLabel(order.status))} · ${text(clanOrderStrategyLabel(order.strategy))}</span>
                            <strong>${text(order.itemName)}</strong>
                            <small>${observerText('Delivery: {0}', text(activeDelivery.title))}</small>
                        </div>
                        <b>${number(clan.goal?.progress || 0)} / ${number(order.amount)}</b>
                    </div>
                    <div class="clan-order-progress" role="progressbar" aria-label="${observerText('Goal progress')}" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${goal.percent}"><i style="width:${goal.percent}%"></i></div>
                    <p class="clan-goal-explanation">${text(explanation.work)}</p>
                    <div class="clan-order-actions">
                        <button type="button" data-clan-order-editor="edit" ${state.clanOrderSaving ? 'disabled' : ''}>${observerText('Edit goal')}</button>
                        <button type="button" data-clan-order-transition="${paused ? 'resume' : 'pause'}" ${state.clanOrderSaving ? 'disabled' : ''}>${paused ? observerText('Resume') : observerText('Pause')}</button>
                        <button type="button" data-clan-order-transition="replan" title="${observerText('Recalculate how to reach this goal; keep the item and quantity')}" ${state.clanOrderSaving || paused ? 'disabled' : ''}>${observerText('Try another plan')}</button>
                        <button class="is-danger" type="button" data-clan-order-transition="cancel" ${state.clanOrderSaving ? 'disabled' : ''}>${observerText('Cancel goal')}</button>
                    </div>
                    ${order.strategy === 'craft' ? draft ? '' : clanCraftPreviewMarkup(order.plan) : `<div class="clan-order-facts"><span><small>${observerText('Spent')}</small><strong>${observerText('{0} A', number(order.spent))}</strong></span><span><small>${observerText('Budget remaining')}</small><strong>${order.budget ? `${number(Math.max(0, order.budget - order.spent))} A` : observerText('No limit')}</strong></span><span><small>${observerText('Unit price limit')}</small><strong>${observerText('{0} A', number(order.maxUnitPrice))}</strong></span></div>`}
                ` : `${clanAutomaticGoalMarkup(clan.goal, clan)}<p class="clan-goal-explanation">${text(explanation.work)}</p>${detail.automaticCraft ? clanCraftPreviewMarkup(detail.automaticCraft) : ''}${clan.productionGoal && !['complete', 'completed', 'cancelled'].includes(clan.productionGoal.status) ? `${clanAutomaticGoalMarkup(clan.productionGoal, clan, observerText('Automatic equipment'))}${detail.productionCraft ? clanCraftPreviewMarkup(detail.productionCraft) : ''}` : ''}`}
                ${state.clanOrderCancelPending ? `<div class="clan-order-confirm" role="alert"><strong>${observerText('Cancel this goal?')}</strong><p>${observerText('Queued work stops. Collected items stay with the clan and automatic planning resumes.')}</p><div class="clan-order-actions"><button type="button" data-clan-order-confirm-cancel>${observerText('Yes, cancel goal')}</button><button type="button" data-clan-order-keep>${observerText('Keep goal')}</button></div></div>` : ''}
                ${!draft ? `<div class="clan-order-actions"><button type="button" data-clan-order-editor="new">${order ? observerText('Choose a different goal') : observerText('Set a manual goal')}</button></div>` : `
                <form class="clan-order-editor" data-clan-order-form>
                    <div class="clan-order-editor-title"><span>${editing ? observerText('Edit goal') : order ? observerText('Choose a different goal') : observerText('New manual goal')}</span><button type="button" data-clan-order-discard>${observerText('Close editor')}</button></div>
                    <p class="clan-goal-explanation">${editing ? observerText('Update the total quantity, approach or limits. Progress and spending stay with this goal. The plan is recalculated; paused work stays paused.') : order ? observerText('Starting this goal replaces the current one and stops its queued work.') : observerText('This goal takes priority over the clan’s automatic plans.')}</p>
                    ${editing ? '' : `<label class="clan-order-search-field"><span>${observerText('1. Choose an item')}</span><div>${uiIcon('search')}<input type="search" data-clan-order-search value="${escapeHtml(draft.query)}" placeholder="${observerText('Search by item name or ID')}" autocomplete="off"></div></label>
                    <div class="clan-order-item-results" data-clan-order-results ${itemResults ? '' : 'hidden'}>${itemResults}</div>`}
                    ${draft.item ? `<div class="clan-order-selected"><span>${draft.item.iconUrl ? `<img src="${text(draft.item.iconUrl)}" alt="">` : uiIcon('target')}</span><div><small>${editing ? observerText('Current target') : observerText('Selected item')}</small><strong>${text(draft.item.name)}</strong></div><b>#${Number(draft.item.id)}</b></div>` : ''}
                    ${draft.item ? `<div class="clan-order-delivery ${draftDelivery.member ? 'is-member' : ''}"><span>${uiIcon(draftDelivery.member ? 'users' : 'warehouse')}</span><div><small>${observerText('Where it goes')}</small><strong>${text(draftDelivery.title)}</strong><p>${text(draftDelivery.description)}</p></div></div>` : ''}
                    <div class="clan-order-fields clan-order-quantity"><label><span>${observerText('Total quantity')}</span><input required aria-label="${observerText('Total quantity')}" type="number" min="1" max="1000000" step="1" data-clan-order-amount value="${escapeHtml(draft.amount)}"><small>${observerText('Total target, including items already counted.')}</small></label></div>
                    <div class="clan-order-policy"><span>${editing ? observerText('Approach') : observerText('2. Choose how to get it')}</span><div role="group" aria-label="${observerText('Approach')}">${['auto', 'farm', 'market', 'craft'].map((strategy) => `<button type="button" class="${draft.strategy === strategy ? 'is-active' : ''}" data-clan-order-strategy="${strategy}" aria-pressed="${draft.strategy === strategy}">${clanOrderStrategyLabel(strategy)}</button>`).join('')}</div><small>${draft.strategy === 'auto' ? observerText('Buy a suitable offer when available; otherwise farm a known drop source.') : draft.strategy === 'farm' ? observerText('Farm a known drop source. No market purchases.') : draft.strategy === 'craft' ? observerText('Selected clan dwarves craft the item. Gather missing materials, craft components, then deliver the result.') : observerText('Buy suitable market offers with clan Adena.')}</small></div>
                    ${draft.strategy === 'craft' ? clanCraftPreviewMarkup(draft.craftPreview, draft.craftPreviewLoading, draft.craftPreviewError) : ''}
                    <details class="clan-order-options" data-clan-order-option="limits" ${['farm', 'craft'].includes(draft.strategy) ? 'hidden' : ''}><summary>${observerText('Purchase limits')} <span>${draft.budget ? observerText('{0} A budget', number(draft.budget)) : observerText('No total budget limit')}</span></summary><div class="clan-order-fields"><label><span>${observerText('Max unit price (Adena)')}</span><input aria-label="${observerText('Max unit price (Adena)')}" type="number" min="1" step="1" data-clan-order-price value="${escapeHtml(draft.maxUnitPrice)}" placeholder="${observerText('Auto')}"><small>${observerText('Auto uses twice the item’s base price.')}</small></label><label><span>${observerText('Total budget (Adena)')}</span><input aria-label="${observerText('Total budget (Adena)')}" type="number" min="0" step="1" data-clan-order-budget value="${escapeHtml(draft.budget)}" placeholder="${observerText('No limit')}"><small>${observerText('Includes Adena already spent. Empty or 0 means no limit.')}</small></label></div></details>
                    <details class="clan-order-options" data-clan-order-option="roster"><summary>${observerText('Bot executors')} <span>${observerText('{0} of {1} selected', assigned.size, members.length)}</span></summary><p>${observerText('These bots do the work. Equipment recipients are chosen from all clan bots. {0}', draft.strategy === 'market' ? observerText('Select at least one executor.') : draft.strategy === 'craft' ? observerText('Include at least one dwarf. Gathering missing materials needs three available bots.') : observerText('Gathering materials needs at least three. Include a dwarf who can craft the recipe; party composition is checked when work starts.'))}</p><div class="clan-order-actions"><button type="button" data-clan-order-roster="all">${observerText('Select all')}</button><button type="button" data-clan-order-roster="none">${observerText('Clear selection')}</button></div><fieldset class="clan-order-members"><legend>${observerText('Executors')}</legend><div>${members.map((member) => `<label><input type="checkbox" data-clan-order-member="${escapeHtml(member.id)}" ${assigned.has(Number(member.id)) ? 'checked' : ''}><span><strong>${text(member.name)}</strong><small>${observerText('{0} · Lv {1}', text(roleLabel(member.role || 'member')), number(member.level, '?'))}</small></span></label>`).join('') || `<p>${observerText('No bot members available.')}</p>`}</div></fieldset></details>
                    <div class="clan-order-submit"><span class="${!rosterReady ? 'is-error' : ''}">${text(!rosterReady ? ['market', 'craft'].includes(draft.strategy) ? observerText('Select at least one bot executor') : observerText('Select at least 3 bot executors') : !draft.item ? observerText('Select an item to continue') : editing ? observerText('Ready to save changes') : observerText('Ready to start'))}</span><button type="submit" data-create-clan-order ${draft.item && rosterReady && !state.clanOrderSaving ? '' : 'disabled'}>${state.clanOrderSaving ? observerText('Saving…') : editing ? observerText('Save changes') : order ? observerText('Replace goal') : observerText('Start goal')}</button></div>
                    ${draft.confirmReplacement ? `<div class="clan-order-confirm" role="alert"><strong>${observerText('Replace {0} with {1}?', text(order?.itemName), text(draft.item?.name))}</strong><p>${observerText('The current goal’s queued work stops. Collected items stay with the clan. The new goal starts a separate spending record.')}</p><div class="clan-order-actions"><button type="button" data-clan-order-confirm-replace>${observerText('Yes, replace goal')}</button><button type="button" data-clan-order-keep>${observerText('Keep current goal')}</button></div></div>` : ''}
                </form>`}
                ${message ? `<p class="clan-order-message ${message.kind === 'error' ? 'is-error' : ''}" role="${message.kind === 'error' ? 'alert' : 'status'}">${text(message.text)}${state.clanOrderConflict ? ` <button type="button" data-clan-order-reload>${observerText('Reload current goal')}</button>` : ''}</p>` : ''}
            </div>
        </section>`;
}

function clanCrestGenerationAction(generation) {
    if (generation.controller) return observerText('Generating…');
    const sameMask = generation.candidateMonogram === generation.monogram.toUpperCase()
        && (!generation.monogram || generation.candidateMonogramColor === generation.monogramColor);
    return generation.candidates.length && sameMask
        ? observerText('Regenerate') : observerText('Generate');
}

function clanCrestGenerationMarkup(clan) {
    const generation = state.clanCrestGeneration;
    const pending = !!generation.controller;
    const disabled = pending || state.clanCrestSaving;
    const initial = clan.name?.match(/[a-z]/i)?.[0].toUpperCase();
    const colors = state.clanDetail.crestMonogramColors || [];
    const selectedColor = generation.monogramColor || colors[0];
    const message = generation.error || (pending ? observerText('Generating four options. The first run may need to finish downloading the model.') : '');
    return `<form class="clan-crest-generation" data-clan-crest-generation aria-busy="${pending}">
        <div class="clan-crest-generation-input">
            <div class="clan-crest-prompt-field">
                <label for="clanCrestPrompt">${observerText('Generate a crest')}</label>
                <input id="clanCrestPrompt" name="prompt" value="${escapeHtml(generation.prompt)}" placeholder="${observerText('Silver wolf head, red eyes')}" maxlength="120" required ${pending ? 'readonly' : ''}>
            </div>
            <div>
                <label for="clanCrestMonogram">${observerText('Monogram')} <small>${observerText('(optional)')}</small></label>
                <div class="clan-crest-monogram">
                    <input id="clanCrestMonogram" name="monogram" value="${escapeHtml(generation.monogram)}" maxlength="1" pattern="[A-Za-z]" title="${observerText('One letter from A to Z')}" autocomplete="off" autocapitalize="characters" spellcheck="false" ${pending ? 'readonly' : ''}>
                    ${initial ? `<button type="button" data-clan-crest-initial="${initial}" title="${observerText('Use the clan\'s initial')}" ${disabled ? 'disabled' : ''}>${observerText('Use {0}', initial)}</button>` : ''}
                    ${colors.length ? `<select name="monogramColor" aria-label="${observerText('Monogram color')}" ${disabled || !generation.monogram ? 'disabled' : ''}>
                        ${colors.map(color => `<option value="${escapeHtml(color)}" ${color === selectedColor ? 'selected' : ''}>${text(color[0].toUpperCase() + color.slice(1))}</option>`).join('')}
                    </select>` : ''}
                </div>
            </div>
            <button type="submit" ${disabled ? 'disabled' : ''}>${clanCrestGenerationAction(generation)}</button>
        </div>
        ${generation.candidates.length ? `<div class="clan-crest-candidates" role="group" aria-label="${observerText('Generated crests')}">
            ${generation.candidates.map((candidate, index) => `<button type="button" data-clan-crest-candidate="${index}" aria-label="${observerText('Crest option {0}', index + 1)}" aria-pressed="${state.clanCrestDraft?.candidate === candidate}" ${disabled ? 'disabled' : ''}><img src="${text(candidate.previewUrl)}" alt="" width="64" height="48"></button>`).join('')}
        </div>` : ''}
        ${message ? `<p class="clan-crest-generation-message${generation.error ? ' is-error' : ''}" role="status">${text(message)}</p>` : ''}
    </form>`;
}

function clanManagementMarkup(clan) {
    if (!state.clanManagerOpen || !clan.playerManaged) return '';
    const hasDraft = !!state.clanCrestDraft;
    const message = state.clanCrestMessage;
    const crestAvailable = Number(clan.level || 0) >= 3;
    const generatingDraft = state.clanCrestDraft?.candidate && state.clanCrestGeneration.controller;
    return `
        <div class="clan-management" aria-label="${observerText('Clan management')}">
            ${state.clanManagerTab === 'goal' ? clanOrderMarkup(clan) : ''}
            <section class="clan-appearance" ${state.clanManagerTab === 'appearance' ? '' : 'hidden'}><section class="clan-identity-control">
            <div class="clan-management-heading">
                <div><span class="section-kicker">${observerText('Appearance')}</span><strong>${observerText('Identity')}</strong></div>
                <p>${crestAvailable ? observerText('Upload a normal image. Observer prepares the 16 × 12 crest required by the C4 client.') : observerText('Clan crests unlock at clan level 3.')}</p>
            </div>
            ${crestAvailable ? `<div class="clan-crest-editor">
                <div class="clan-crest-preview">${clanCrestPreview(clan)}</div>
                <div class="clan-crest-editor-main">
                    <div class="clan-crest-editor-copy">
                        <strong>${observerText('Clan crest')}</strong>
                        <span>${observerText('PNG, JPEG, WebP, GIF or BMP · up to 5 MB')}</span>
                    </div>
                    <div class="clan-crest-fit" role="group" aria-label="${observerText('Image fit')}">
                        <button class="${state.clanCrestFit === 'cover' ? 'is-active' : ''}" type="button" data-crest-fit="cover" aria-pressed="${state.clanCrestFit === 'cover'}">${observerText('Crop')}</button>
                        <button class="${state.clanCrestFit === 'contain' ? 'is-active' : ''}" type="button" data-crest-fit="contain" aria-pressed="${state.clanCrestFit === 'contain'}">${observerText('Fit')}</button>
                    </div>
                    <div class="clan-crest-actions">
                        <label class="clan-crest-upload">
                            ${uiIcon('upload')}<span>${hasDraft ? observerText('Choose another') : observerText('Choose image')}</span>
                            <input type="file" data-clan-crest-file accept="image/png,image/jpeg,image/webp,image/gif,image/bmp" hidden>
                        </label>
                        <button class="clan-crest-remove" type="button" data-remove-clan-crest ${clan.crestUrl && !state.clanCrestSaving ? '' : 'disabled'}>${observerText('{0}Remove', uiIcon('trash'))}</button>
                    </div>
                    <div class="clan-crest-dropzone" data-clan-crest-dropzone>${observerText('or drop an image here')}</div>
                </div>
                ${state.clanDetail?.crestGenerationEnabled ? clanCrestGenerationMarkup(clan) : ''}
                <div class="clan-management-save">
                    <button type="button" data-save-clan-crest ${hasDraft && !state.clanCrestSaving && !generatingDraft ? '' : 'disabled'}>${state.clanCrestSaving ? observerText('Saving…') : state.clanCrestDraft?.candidate ? observerText('Apply crest') : observerText('Save crest')}</button>
                    <span class="${message?.kind === 'error' ? 'is-error' : ''}">${text(message?.text || (hasDraft ? observerText('{0} ready to save', state.clanCrestDraft.fileName || observerText('Image')) : observerText('Only the selected clan will change')))}</span>
                </div>
            </div>` : `<div class="clan-crest-locked" aria-label="${observerText('Clan crest locked')}">
                ${uiIcon('shield')}
                <div><strong>${observerText('Clan crest locked')}</strong><span>${observerText('Reach clan level 3 to choose and upload a crest.')}</span></div>
                <b>${observerText('L{0} / L3', number(clan.level, 0))}</b>
            </div>`}
            </section></section>
        </div>
    `;
}

function clanCraftReason(code) {
    return ({ no_equipment_beneficiary: observerText('Waiting for a clan bot who can use this item as an upgrade.'),
        clan_craft_plan_pending: observerText('The clan is preparing this crafting route. Recipe and material details will appear when a carrier is assigned.'),
        clan_craft_traveling: observerText('Taking materials to the crafter.'),
        clan_craft_in_progress: observerText('The carrier is at the crafter.'),
        clan_craft_party_resources: observerText('The carrier is gathering resources with its party.'),
        clan_craft_route_blocked: observerText('This crafting route is blocked. The clan is reviewing how to continue.'),
        warehouse_delivery_pending: observerText('Crafted items are in the warehouse; waiting for an available recipient.'),
        goal_completed: observerText('The target quantity has been delivered.'),
        clan_craft_recipe_unavailable: observerText('This item has no dwarf crafting recipe.'),
        clan_craft_crafter_unavailable: observerText('Select a living clan dwarf with enough crafting skill.'),
        clan_craft_customer_unavailable: observerText('Waiting for an available bot to carry the materials.'),
        clan_craft_material_source_unavailable: observerText('No suitable drop source for the missing inputs. Add them to the clan warehouse, then replan.'),
        clan_craft_collecting_materials: observerText('Gathering missing materials.'),
        clan_craft_ready: observerText('Materials are ready for the final craft.'),
        clan_craft_component_ready: observerText('Crafting an intermediate component first.') })[code] || readableToken(code);
}

function clanTableItem(item, detail = '') {
    return `<span class="observer-table-item">${item.iconUrl ? `<img src="${text(item.iconUrl)}" width="24" height="24" alt="" loading="lazy" decoding="async">` : ''}<span>${text(item.name)}${item.enchant ? ` +${number(item.enchant)}` : ''}${detail ? `<small>${text(detail)}</small>` : ''}</span></span>`;
}

function clanCraftPreviewMarkup(plan, loading = false, error = null) {
    if (loading) return `<section class="clan-craft-preview" data-clan-craft-preview role="status">${observerText('Checking recipe, selected dwarves and shared materials…')}</section>`;
    if (error) return `<section class="clan-craft-preview is-error" data-clan-craft-preview role="alert">${text(error)}</section>`;
    if (!plan) return `<section class="clan-craft-preview" data-clan-craft-preview>${observerText('Select an item to check its recipe and resources.')}</section>`;
    const craft = plan.craft;
    if (!craft) return `<section class="clan-craft-preview" data-clan-craft-preview>${text(clanCraftReason(plan.reasonCode))}</section>`;
    const stage = ({ resources: 0, components: 1, crafting: 1, delivery: 2, blocked: -1 })[craft.stage] ?? -1;
    const selfCraft = !!craft.crafterId && craft.customerId === craft.crafterId;
    const materialRows = craft.materials.map(material => {
        const detail = material.component
            ? (material.missing ? observerText('Craftable component; inputs are listed below') : observerText('Component already available')) : '';
        return `<tr><td>${clanTableItem(material, detail)}</td><td>${number(material.required)}</td><td>${number(material.available)}</td><td class="${material.missing ? 'is-missing' : 'is-stocked'}">${material.missing ? number(material.missing) : observerText('Ready')}</td></tr>`;
    }).join('');
    return `<section class="clan-craft-preview" data-clan-craft-preview aria-label="${observerText('Crafting plan')}">
        <div class="clan-craft-title"><strong>${observerText('Crafting plan')}</strong><span>${observerText('{0}% success · {1} per batch', number(craft.successRate), number(craft.productCount))}</span></div>
        <ol class="clan-craft-stages">${[observerText('Gather resources'), observerText('Craft'), observerText('Deliver')].map((label, index) => `<li class="${index === stage ? 'is-current' : index < stage ? 'is-done' : ''}"><span>${index + 1}</span>${label}</li>`).join('')}</ol>
        <p>${text(clanCraftReason(plan.reasonCode))}${craft.nextItemName ? (' ' + observerText('Next: {0}.', text(craft.nextItemName))) : ''}</p>
        ${craft.customerName && !selfCraft ? `<p>${observerText('Material carrier: {0}{1}{2}', text(craft.customerName), craft.activity ? ` · ${text(activityLabel(craft.activity))}` : '', craft.sourceName ? `<br>${observerText('Current source: {0}{1}', text(craft.sourceName), craft.sourceKind === 'spoil' ? ' ' + observerText('· Spoil') : '')}` : '')}</p>` : ''}
        <div class="clan-craft-meta"><span><small>${observerText('Recipe skill')}</small><strong>${observerText('Level {0}', number(craft.level))}</strong></span><span><small>${observerText('Crafter')}</small><strong>${text(craft.crafterName || observerText('Unavailable'))}</strong></span><span><small>${observerText('Recipe knowledge')}</small><strong>${craft.learned ? observerText('Learned') : craft.materials.some(material => material.selfId === craft.recipeItemId && !material.missing) ? observerText('Ready to learn') : observerText('Recipe scroll needed')}</strong></span></div>
        ${materialRows ? `<details class="clan-craft-materials" open><summary>${observerText('Inputs for the next batch')} <span>${selfCraft ? observerText('Shared stock + crafter’s inventory') : observerText('Shared stock + carrier’s inventory')}</span></summary><div class="clan-manager-table-wrap"><table><thead><tr><th>${observerText('Material')}</th><th>${observerText('Needed')}</th><th>${observerText('Available')}</th><th>${observerText('Missing')}</th></tr></thead><tbody>${materialRows}</tbody></table></div></details>` : ''}
        <small>${observerText('Crafting repeats until the total goal is met. Failed attempts consume inputs. Crystals and gemstones are supplied automatically.')}</small>
    </section>`;
}

async function loadClanCraftPreview() {
    const draft = state.clanOrderDraft;
    const request = ++state.clanCraftPreviewRequest;
    if (!draft || draft.strategy !== 'craft' || !draft.item) return;
    draft.craftPreviewLoading = true;
    draft.craftPreviewError = null;
    const memberIds = draft.memberIds ?? (state.clanDetail.members || []).filter(member => member.kind === 'bot').map(member => Number(member.id));
    try {
        const response = await fetch(`/observer/api/clan/${state.selectedClanId}/craft-preview`, {
            method: 'POST', headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ itemId: Number(draft.item.id), amount: Number(draft.amount), orderId: draft.orderId, memberIds })
        });
        const result = await clanOrderResponse(response);
        if (!response.ok || !result.ok) throw new Error(clanOrderErrorMessage(result.code, result.error));
        if (request === state.clanCraftPreviewRequest && draft === state.clanOrderDraft) draft.craftPreview = result.plan;
    } catch (error) {
        if (request === state.clanCraftPreviewRequest && draft === state.clanOrderDraft) draft.craftPreviewError = error.message;
    } finally {
        if (request === state.clanCraftPreviewRequest && draft === state.clanOrderDraft) {
            draft.craftPreviewLoading = false;
            const preview = els.clansModal.querySelector('[data-clan-order-form] [data-clan-craft-preview]');
            if (preview) preview.outerHTML = clanCraftPreviewMarkup(draft.craftPreview, false, draft.craftPreviewError);
        }
    }
}

function closeClanManager() {
    if (state.clanOrderSaving || state.clanCrestSaving) return;
    state.clanManagerOpen = false;
    els.clanManagerDialog?.close();
    const trigger = els.clanDetail?.querySelector('[data-clan-manage]');
    trigger?.setAttribute('aria-expanded', 'false');
    trigger?.classList.remove('is-active');
    trigger?.focus();
}

function renderClanManager() {
    const dialog = els.clanManagerDialog;
    const detail = state.clanDetail;
    if (!dialog) return;
    if (!state.clanManagerOpen || !detail?.clan?.playerManaged || !state.clanOpen) { dialog.close(); return; }
    const clan = detail.clan;
    const tab = state.clanManagerTab || 'goal';
    const content = els.clanManagerContent;
    const previousScroll = content.querySelector('.clan-manager-body')?.scrollTop || 0;
    const activePrompt = document.activeElement?.id === 'clanCrestPrompt' ? document.activeElement : null;
    const currentGoal = clanGoalSummary(clan.goal, clan);
    content.innerHTML = `<header class="clan-manager-header"><div class="clan-manager-heading"><span class="section-kicker">${observerText('Clan management')}</span><h2 id="clanManagerTitle">${clanCrestMarkup(clan, 'large')}${text(clan.name)}</h2><p>${observerText('Level {0} · {1} members · {2} Adena in warehouse', number(clan.level), number(clan.memberCount), number(clan.warehouse?.adena))}</p><div class="clan-manager-current-status" aria-label="${observerText('Current clan goal')}">${currentGoal.iconUrl ? `<img src="${text(currentGoal.iconUrl)}" alt="">` : uiIcon(clan.goal?.type === 'adena' ? 'coins' : 'target')}<span>${detail.order ? observerText('Manual') : observerText('Automatic')} · ${text(currentGoal.title)}</span><b class="clan-goal-status" data-status="${text(clan.goal?.status || 'idle')}">${text(clan.goal ? clanOrderStatusLabel(clan.goal.status) : observerText('Waiting'))}</b></div></div><button class="clan-manager-close" type="button" data-clan-manager-close aria-label="${observerText('Close clan management')}" title="${observerText('Close clan management')}">${uiIcon('close')}</button></header>
        <nav class="clan-manager-tabs" aria-label="${observerText('Clan management sections')}">${[['goal', 'target', observerText('Goal')], ['members', 'users', observerText('Members')], ['warehouse', 'warehouse', observerText('Warehouse')], ['activity', 'history', observerText('Activity')], ['appearance', 'shield', observerText('Appearance')]].map(([id, icon, label]) => `<button type="button" data-clan-manager-tab="${id}" aria-current="${tab === id ? 'page' : 'false'}">${uiIcon(icon)}${label}${id === 'members' ? `<span>${number(detail.members.length)}</span>` : ''}</button>`).join('')}</nav>
        <div class="clan-manager-body">${clanManagementMarkup(clan)}
        ${tab === 'members' ? `<section><div class="clan-manager-section-heading"><h3>${observerText('Clan members')}</h3><p>${observerText('Open a profile to inspect equipment and current activity. Goal executors are chosen in the Goal tab.')}</p></div><div class="clan-member-list">${detail.members.map(member => `<button type="button" class="clan-member-row" data-clan-member-id="${member.id}" data-clan-member-kind="${text(member.kind)}"><span class="clan-member-main"><strong>${text(member.name)}</strong><span>${observerText('{0} · Lv {1}', text(observerText(member.className)), number(member.level))}</span></span><span class="clan-member-state"><strong>${text(activityLabel(member.activity || member.phase))}</strong><span>${text(member.region)}</span></span></button>`).join('')}</div></section>` : ''}
        ${tab === 'warehouse' ? `<section><div class="clan-manager-section-heading"><h3>${observerText('Shared warehouse')}</h3><p>${observerText('Available stock is used by clan goals. Reserved quantities are held for ongoing work.')}</p></div><div class="clan-manager-table-wrap"><table><thead><tr><th>${observerText('Item')}</th><th>${observerText('Total')}</th><th>${observerText('Reserved')}</th><th>${observerText('Available')}</th></tr></thead><tbody>${(detail.warehouse || []).map(item => `<tr><td>${clanTableItem(item)}</td><td>${number(item.amount)}</td><td>${number(item.reservedAmount)}</td><td>${number(Math.max(0, item.amount - item.reservedAmount))}</td></tr>`).join('') || `<tr><td colspan="4">${observerText('The warehouse is empty.')}</td></tr>`}</tbody></table></div>${clanHallMarkup(detail.clanHall)}</section>` : ''}
        ${tab === 'activity' ? `<section class="clan-manager-activity"><div class="clan-manager-section-heading"><h3>${observerText('Recent activity')}</h3><p>${observerText('Goal changes, gathering, crafting and delivery.')}</p></div>${(detail.events || []).map(event => `<div class="clan-event-row"><strong>${text(uiLabel('event', event.eventType, observerText('Clan update')))}</strong><span>${text(uiLabel('reason', event.reasonCode, null) || readableToken(event.reasonCode))}</span><time>${text(formatTime(event.occurredAt))}</time></div>`).join('') || `<p>${observerText('No activity yet.')}</p>`}</section>` : ''}
        </div><footer class="clan-manager-footer"><span>${state.clanOrderDraft || state.clanCrestDraft ? observerText('Unsaved edits stay here when you close this window.') : observerText('Saved goals keep running when you leave Observer.')}</span><button type="button" data-clan-manager-close>${observerText('Done')}</button></footer>`;
    content.querySelector('.clan-manager-body').scrollTop = previousScroll;
    if (!dialog.open) dialog.showModal();
    const prompt = activePrompt && tab === 'appearance' && content.querySelector('#clanCrestPrompt');
    if (prompt) {
        prompt.focus({ preventScroll: true });
        prompt.setSelectionRange(activePrompt.selectionStart, activePrompt.selectionEnd);
    }
}

function clanHallMarkup(finance) {
    if (!finance) return '';
    const hall = finance.hall;
    const goal = finance.goal || {};
    const status = ({ saving: observerText('Saving for purchase'), bidding: observerText('Bid submitted'),
        saving_upgrade: observerText('Saving for an upgrade'), maintaining: observerText('Maintaining the hall'),
        waiting_auction: observerText('Waiting for an auction') })[goal.status];
    const savings = Number(goal.target) > 0
        ? `<p>${observerText('{0} / {1} Adena · development reserve {2}', number(goal.progress || 0), number(goal.target), number(finance.protected || 0))}</p>` : '';
    if (!hall) {
        if (!status && !finance.bid) return '';
        return `<section class="clan-hall-card" aria-label="${observerText('Clan hall auction')}">
            <span class="section-kicker">${observerText('Clan hall')}</span><h4>${text(status || observerText('Bid submitted'))}</h4>
            ${savings}${finance.bid ? `<p>${observerText('Bid: {0} Adena', number(finance.bid.amount))}</p>` : ''}
        </section>`;
    }
    let functions = hall.functions;
    if (!functions) {
        try { functions = JSON.parse(hall.functionsJson || '{}'); } catch (_) { functions = {}; }
    }
    functions = functions || {};
    const now = Date.now();
    const paid = Number(hall.serviceDueAt) > now;
    const overdue = Number(hall.rentDueAt) > 0 && Number(hall.rentDueAt) <= now;
    const date = (timestamp) => Number(timestamp) > 0
        ? new Intl.DateTimeFormat(globalThis.WorldObserverI18n?.locale || 'en-GB', { day: '2-digit', month: 'short', year: 'numeric',
            hour: '2-digit', minute: '2-digit', hourCycle: 'h23', timeZone: 'UTC', timeZoneName: 'short' }).format(Number(timestamp)) : '—';
    const service = (key, label, value) => `<div class="clan-hall-service${paid && Number(functions[key]) > 0 ? ' is-active' : ''}">
        <span>${label}</span><strong>${Number(functions[key]) > 0 ? value : observerText('Not enabled')}</strong>
        ${!paid && Number(functions[key]) > 0 ? `<small>${observerText('Payment due')}</small>` : ''}</div>`;
    return `<section class="clan-hall-card" aria-label="${observerText('Owned clan hall')}">
        <div class="clan-hall-heading"><div><span class="section-kicker">${observerText('Clan hall')}</span>
            <h4>${text(hall.name)}</h4><p>${observerText('{0} · Grade {1}', text(hall.town), text(({ 1: 'C', 2: 'B', 3: 'A' })[hall.grade]))}</p>
        </div><span class="clan-hall-badge${overdue ? ' is-overdue' : ''}">${overdue ? observerText('Rent overdue') : observerText('Owned')}</span></div>
        <dl class="clan-hall-facts">
            <div><dt>${observerText('Weekly rent')}</dt><dd>${observerText('{0} Adena', number(hall.weeklyRent))}</dd></div>
            <div><dt>${overdue ? observerText('Rent was due') : observerText('Next rent')}</dt><dd>${text(date(hall.rentDueAt))}</dd></div>
            <div><dt>${observerText('Service renewal')}</dt><dd>${text(date(hall.serviceDueAt))}</dd></div>
        </dl>
        <div class="clan-hall-services">
            ${service('hp', observerText('HP recovery'), `+${number(functions.hp)}%`)}
            ${service('mp', observerText('MP recovery'), `+${number(functions.mp)}%`)}
            ${service('exp', observerText('EXP restoration'), `${number(functions.exp)}%`)}
            ${service('support', observerText('Support magic'), observerText('Level {0}', number(functions.support)))}
        </div>
        ${status && Number(goal.target) > 0 ? `<div class="clan-hall-finance"><strong>${text(status)}</strong>${savings}</div>` : ''}
    </section>`;
}

function renderClanDetail() {
    if (!els.clanDetail) return;
    const scrollTop = els.clanDetail.scrollTop;
    const expandedSettings = [...els.clansModal.querySelectorAll('[data-clan-order-option][open]')].map((element) => element.dataset.clanOrderOption);
    state.clanDetailDeferredRender = false;
    const detail = state.clanDetail;
    if (state.clanDetailLoading && !detail) {
        els.clanDetail.innerHTML = `<div class="inspector-empty"><span class="loading-orbit"></span><strong>${observerText('Loading clan')}</strong><p>${observerText('Loading members and clan activity.')}</p></div>`;
        return;
    }
    if (!detail?.clan) {
        els.clanDetail.innerHTML = state.clanError
            ? `<div class="inspector-empty"><span class="empty-glyph">!</span><strong>${observerText('Clan unavailable')}</strong><p>${text(state.clanError)}</p></div>`
            : `<div class="inspector-empty"><span class="empty-glyph">♘</span><strong>${observerText('Select a clan')}</strong><p>${observerText('Choose a clan to meet its members and explore its goals, warehouse and activity.')}</p></div>`;
        return;
    }
    const clan = detail.clan;
    const goal = clanGoalSummary(clan.goal, clan);
    const members = detail.members || [];
    const warehouse = clan.warehouse || {};
    const operation = detail.operation;
    const events = (detail.events || []).slice(0, 8);
    const actionCount = Number(clan.actions?.pending || 0) + Number(clan.actions?.running || 0);
    els.clanDetail.innerHTML = `
        <div class="clan-detail-header">
            <div>
                <span class="section-kicker">${clan.autonomous ? observerText('Autonomous clan') : clan.playerManaged ? observerText('Player-managed clan') : observerText('Player clan')}</span>
                <h3>${clanCrestMarkup(clan, 'large')}${text(clan.name, observerText('Unnamed clan'))}</h3>
                <p>${observerText('Level {0} · leader {1} · {2} members', number(clan.level, 0), text(clan.leaderName, observerText('Unknown')), number(clan.memberCount))}</p>
            </div>
            <div class="clan-detail-actions">
                <a class="clan-manage-button clan-map-button" href="${Router.href({ name: 'world', clanId: clan.id })}" data-clan-map-id="${escapeHtml(clan.id)}" data-clan-map-name="${text(clan.name)}">${observerText('{0}Show on map', uiIcon('map'))}</a>
                ${clan.playerManaged ? `<button class="clan-manage-button${state.clanManagerOpen ? ' is-active' : ''}" type="button" data-clan-manage aria-expanded="${state.clanManagerOpen}">${observerText('{0}Manage clan', uiIcon('settings'))}</button>` : ''}
                <span class="clan-level-badge">${observerText('L{0}', number(clan.level, 0))}</span>
            </div>
        </div>
        ${clanStrategyMarkup(clan.strategy)}
        <section class="clan-warfare" data-clan-wars aria-label="${observerText('Clan wars')}"></section>
        <div class="clan-briefing">
            <section class="clan-goal-brief">
                <div class="clan-block-title"><span>${uiIcon('target')}${text(clanGoalExplanation(clan, detail.order).mode)}</span><b>${text(goal.progress)}</b></div>
                <div class="clan-goal-primary">
                    ${goal.iconUrl ? `<span class="clan-goal-icon"><img src="${text(goal.iconUrl)}" alt="${text(goal.title)}" loading="lazy" decoding="async"></span>` : ''}
                    <div>
                        <strong class="clan-goal-title">${text(goal.title)}</strong>
                        <p>${text(goal.meta)}</p>
                    </div>
                </div>
                <div class="clan-goal-progress" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${number(goal.percent)}"><i style="width:${number(goal.percent)}%"></i></div>
                <p class="clan-goal-explanation">${text(clanGoalExplanation(clan, detail.order).work)}</p><p class="clan-goal-explanation">${text(clanGoalExplanation(clan, detail.order).destination)}</p>
                ${clan.playerManaged ? `<div class="clan-order-actions"><button type="button" data-clan-order-editor="${detail.order ? 'edit' : 'new'}">${detail.order ? observerText('Edit goal') : observerText('Set a manual goal')}</button></div>` : ''}
            </section>
            <div class="clan-briefing-facts">
                <div><span>${observerText('Market demand')}</span><strong>${observerText('{0} open', number(clan.market?.openDemands))}</strong><small>${observerText('{0} units requested', number(clan.market?.requestedUnits))}</small></div>
                <div><span>${observerText('Action queue')}</span><strong>${actionCount || observerText('Clear')}</strong><small>${observerText('{0} running · {1} pending', number(clan.actions?.running), number(clan.actions?.pending))}</small></div>
                <div><span>${observerText('Progression')}</span><strong>${observerText('{0} levels funded', number(clan.contributions?.length || 0))}</strong><small>${(clan.contributions || []).length ? clan.contributions.map((entry) => observerText('L{0} · {1} A', number(entry.targetLevel), compactNumber(entry.amount))).join(' · ') : observerText('No ledger entries')}</small></div>
            </div>
        </div>

        ${clanHallMarkup(detail.clanHall)}
        <div class="clan-metric-grid">
            <div><span>${observerText('Members')}</span><strong>${number(clan.memberCount)}</strong><small>${observerText('{0} bots', number(clan.botMembers))}</small></div>
            <div><span>${observerText('Average level')}</span><strong>${number(clan.averageLevel)}</strong><small>${observerText('range {0}–{1}', number(clan.lowestLevel), number(clan.highestLevel))}</small></div>
            <div><span>${observerText('Warehouse')}</span><strong>${observerText('{0} A', compactNumber(warehouse.adena))}</strong><small>${observerText('{0} Blood Marks', number(warehouse.bloodMarks))}</small></div>
            <div><span>${observerText('Operation')}</span><strong>${operation ? text(uiLabel('status', operation.status, observerText('Active'))) : observerText('Idle')}</strong><small>${operation ? text(uiLabel('plan', operation.type, observerText('Operation'))) : observerText('No active party')}</small></div>
        </div>
        <div class="clan-roster-layout">
            <section class="clan-members-section">
                <div class="clan-member-toolbar">
                    <strong>${observerText('{0}Members', uiIcon('users'))}</strong>
                    <span>${observerText('{0} total · open a member profile', number(members.length))}</span>
                </div>
                <div class="clan-member-list" role="list">
                    ${members.length ? members.map((member) => `
                        <button class="clan-member-row" type="button" data-clan-member-id="${escapeHtml(member.id)}" data-clan-member-kind="${escapeHtml(member.kind)}">
                            <span class="clan-member-main"><strong>${text(member.isLeader ? `♛ ${member.name}` : member.name)}</strong><span>${observerText('{0}{1} · {2} · Lv {3}', member.title ? `${text(member.title)} · ` : '', text(observerText(member.className), observerText('Unknown class')), text(roleLabel(member.role || 'member')), number(member.level, '?'))}</span></span>
                            <span class="clan-member-state"><strong>${text(activityLabel(member.activity || member.phase), member.phase)}</strong><span>${text(member.region, observerText('Unknown location'))}</span></span>
                        </button>
                    `).join('') : `<div class="list-empty">${observerText('No clan members found.')}</div>`}
                </div>
            </section>
            <aside class="clan-events">
                <div class="clan-block-title"><span>${observerText('{0}Recent events', uiIcon('history'))}</span><b>${observerText('{0} shown', number(events.length))}</b></div>
                ${events.length ? events.map((event) => `<div class="clan-event-row"><strong>${text(uiLabel('event', event.eventType, observerText('Clan update')))}</strong><span>${text(uiLabel('reason', event.reasonCode, null) || uiLabel('plan', event.plan, observerText('State update')))}</span><time>${text(formatTime(event.occurredAt))}</time></div>`).join('') : `<p>${observerText('No clan events yet.')}</p>`}
            </aside>
        </div>
    `;
    renderClanManager();
    renderClanWars();
    for (const option of expandedSettings) els.clansModal.querySelector(`[data-clan-order-option="${option}"]`)?.setAttribute('open', '');
    els.clanDetail.scrollTop = scrollTop;
}

function selectClan(clanId) {
    if (Number(state.selectedClanId) === clanId) return;
    resetClanCrestDraft();
    resetClanCrestGeneration();
    resetClanOrderDraft();
    state.clanManagerOpen = false;
    els.clanManagerDialog?.close();
    state.clanCrestMessage = null;
    state.selectedClanId = clanId;
}

async function loadClanDetail(id, { updateRoute = true } = {}) {
    const clanId = Number(id);
    if (!clanId) return;
    const requestId = ++state.clanRequest;
    const switchingClan = Number(state.clanDetail?.clan?.id || 0) !== clanId;
    selectClan(clanId);
    if (switchingClan) {
        state.clanDetail = null;
        state.clanDetailSignature = null;
    }
    state.clanDetailLoading = true;
    state.clanError = null;
    if (updateRoute) commitRoute({ name: 'clans', id: clanId });
    if (switchingClan) renderClans();
    revealSelectedClan();
    try {
        const response = await fetch(`/observer/api/clan/${encodeURIComponent(clanId)}`, { cache: 'no-store' });
        if (!response.ok) throw new Error(`HTTP ${response.status}`);
        const detail = await response.json();
        if (requestId !== state.clanRequest || Number(state.selectedClanId) !== clanId) return;
        state.clanDetail = detail;
        state.clanDetailSignature = clanOverviewSignature(clanItems().find((clan) => Number(clan.id) === clanId));
        if (state.clanOpen && detail.clan?.name) document.title = observerText('{0} · Clans · World Observer', detail.clan.name);
    } catch (error) {
        if (requestId === state.clanRequest) state.clanError = error.message;
    } finally {
        if (requestId === state.clanRequest) {
            state.clanDetailLoading = false;
            const editing = els.clansModal?.querySelector('.clan-order-editor:focus-within, .clan-crest-generation:focus-within');
            if (state.clanOrderDraft || editing) state.clanDetailDeferredRender = true;
            else renderClans();
        }
    }
}

function clanCrestErrorMessage(code, fallback = observerText('Could not update the crest')) {
    const messages = {
        invalid_clan: observerText('The selected clan is invalid'),
        invalid_clan_crest: observerText('The generated crest is invalid'),
        invalid_crest_pixels: observerText('The image could not be converted'),
        invalid_crest_prompt: observerText('Enter a short description of the crest'),
        invalid_crest_monogram: observerText('Enter one letter from A to Z or leave the monogram blank'),
        invalid_crest_monogram_color: observerText('Choose a color from the monogram palette'),
        crest_prompt_too_long: observerText('Shorten the prompt to a few words about the symbol and colors'),
        crest_generation_disabled: observerText('Enable local clan crest generation in the launcher and restart the server'),
        crest_generation_busy: observerText('Another crest is generating. Try again in a moment'),
        crest_model_unavailable: observerText('The local model could not be prepared. Check the server console or try again'),
        crest_generation_failed: observerText('The local model could not generate crests. Check the server console or try again'),
        level_too_low: observerText('Clan level 3 is required for a crest'),
        target_not_player_managed: observerText('Only the player-managed clan can be edited')
    };
    return messages[code] || observerText(fallback);
}

function clanOrderErrorMessage(code, fallback = observerText('Could not update the clan order')) {
    const messages = {
        invalid_clan: observerText('The selected clan is invalid'),
        target_not_player_managed: observerText('Only the player-managed clan can receive orders'),
        invalid_clan_order: observerText('The clan order is invalid'),
        invalid_clan_order_item: observerText('Choose a valid item'),
        invalid_clan_order_amount: observerText('Quantity must be between 1 and 1,000,000'),
        clan_craft_recipe_unavailable: observerText('This item has no dwarf crafting recipe. Choose another item or approach.'),
        invalid_clan_order_strategy: observerText('Choose a valid execution policy'),
        invalid_clan_order_edit: observerText('Choose a different goal to change the target item'),
        invalid_clan_order_price: observerText('Use whole Adena amounts: a positive unit price and a budget of 0 or more'),
        clan_order_budget_below_spent: observerText('The total budget cannot be less than Adena already spent'),
        invalid_clan_order_members: observerText('One or more selected bots no longer belong to this clan'),
        clan_order_not_active: observerText('This order is no longer active'),
        clan_order_revision_conflict: observerText('The goal changed while you were editing. Reload the current goal and apply your changes again')
    };
    return messages[code] || observerText(fallback);
}

async function clanOrderResponse(response) {
    if (response.status === 404) {
        throw new Error(observerText('Clan controls are unavailable on the running server. Restart the server to load the update, then try again. Your edits are kept.'));
    }
    try {
        return await response.json();
    } catch (_) {
        throw new Error(observerText('The server could not return clan data{0}. Try again. Your edits are kept.', response.status ? (' ' + observerText('(HTTP {0})', response.status)) : ''));
    }
}

async function searchClanOrderItems(query = clanOrderDraft().query, { showLoading = true } = {}) {
    const requestId = ++state.clanOrderSearchRequest;
    const needle = String(query || '').trim();
    if (!needle) {
        state.clanOrderItems = [];
        state.clanOrderSearchLoading = false;
        state.clanOrderSearchError = null;
        renderClanOrderSearchResults();
        return;
    }
    state.clanOrderSearchLoading = true;
    state.clanOrderSearchError = null;
    if (showLoading) renderClanOrderSearchResults();
    try {
        const response = await fetch(`/observer/api/clan-order-items?q=${encodeURIComponent(needle)}&limit=40`, { cache: 'no-store' });
        const result = await clanOrderResponse(response);
        if (!response.ok) throw new Error(observerText(result.error) || `HTTP ${response.status}`);
        if (requestId !== state.clanOrderSearchRequest) return;
        state.clanOrderItems = Array.isArray(result.items) ? result.items : [];
    } catch (error) {
        if (requestId !== state.clanOrderSearchRequest) return;
        state.clanOrderItems = [];
        state.clanOrderSearchError = error.message || observerText('Could not search the item catalog');
    } finally {
        if (requestId === state.clanOrderSearchRequest) {
            state.clanOrderSearchLoading = false;
            renderClanOrderSearchResults();
        }
    }
}

async function createClanOrder() {
    const clanId = Number(state.clanDetail?.clan?.id || 0);
    const draft = clanOrderDraft();
    if (!clanId || !draft.item || state.clanOrderSaving) return;
    const memberIds = draft.memberIds === null
        ? (state.clanDetail?.members || []).filter((member) => member.kind === 'bot').map((member) => Number(member.id))
        : draft.memberIds;
    const minimumExecutors = ['market', 'craft'].includes(draft.strategy) ? 1 : 3;
    if (memberIds.length < minimumExecutors) {
        state.clanOrderMessage = { kind: 'error', text: observerText('Select at least {0} bot executors', minimumExecutors) };
        renderClanDetail();
        return;
    }
    const editing = draft.mode === 'edit';
    const form = els.clansModal?.querySelector('[data-clan-order-form]');
    if (form && !form.reportValidity()) return;
    if (!editing && state.clanDetail?.order && !draft.replaceConfirmed) {
        draft.confirmReplacement = true;
        renderClanDetail();
        return;
    }
    state.clanOrderSaving = true;
    state.clanOrderMessage = null;
    renderClanDetail();
    try {
        const response = await fetch(`/observer/api/clan/${encodeURIComponent(clanId)}/orders${editing ? `/${encodeURIComponent(draft.orderId)}` : ''}`, {
            method: editing ? 'PATCH' : 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({
                revision: editing ? draft.revision : undefined,
                expectedSettings: editing ? draft.expectedSettings : undefined,
                itemId: Number(draft.item.id),
                amount: Number(draft.amount),
                strategy: draft.strategy,
                maxUnitPrice: draft.maxUnitPrice === '' ? editing ? null : undefined : Number(draft.maxUnitPrice),
                budget: draft.budget === '' ? 0 : Number(draft.budget),
                memberIds
            })
        });
        const result = await clanOrderResponse(response);
        if (Number(state.selectedClanId) !== clanId) return;
        if (!response.ok || !result.ok) {
            state.clanOrderConflict = result.code === 'clan_order_revision_conflict' || result.code === 'clan_order_not_active';
            throw new Error(clanOrderErrorMessage(result.code, result.error));
        }
        resetClanOrderDraft();
        state.clanOrderMessage = { kind: 'success', text: editing ? observerText('Goal updated. Progress and spending preserved.') : observerText('Manual goal started') };
        await refreshManagedClan(clanId);
    } catch (error) {
        if (Number(state.selectedClanId) !== clanId) return;
        state.clanOrderSaving = false;
        draft.replaceConfirmed = false;
        state.clanOrderMessage = { kind: 'error', text: error.message || observerText('Could not save the clan goal') };
        renderClanDetail();
    }
}

async function transitionClanOrder(transition, { confirmed = false } = {}) {
    const clanId = Number(state.clanDetail?.clan?.id || 0);
    const order = state.clanDetail?.order;
    if (!clanId || !order || state.clanOrderSaving) return;
    if (transition === 'cancel' && !confirmed) {
        state.clanOrderCancelPending = true;
        renderClanDetail();
        return;
    }
    state.clanOrderCancelPending = false;
    state.clanOrderSaving = true;
    state.clanOrderMessage = null;
    renderClanDetail();
    try {
        const response = await fetch(`/observer/api/clan/${encodeURIComponent(clanId)}/orders/${encodeURIComponent(order.id)}/${encodeURIComponent(transition)}`, {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ revision: order.revision })
        });
        const result = await clanOrderResponse(response);
        if (!response.ok || !result.ok) throw new Error(clanOrderErrorMessage(result.code, result.error));
        state.clanOrderSaving = false;
        state.clanOrderMessage = { kind: 'success', text: `${transition === 'cancel' ? observerText('Order cancelled') : transition === 'pause' ? observerText('Order paused') : transition === 'resume' ? observerText('Order resumed') : observerText('New plan queued')}` };
        await refreshManagedClan(clanId);
    } catch (error) {
        state.clanOrderSaving = false;
        state.clanOrderMessage = { kind: 'error', text: error.message || observerText('Could not update the clan order') };
        renderClanDetail();
    }
}

async function decodeClanCrestImage(file) {
    if (window.createImageBitmap) {
        try {
            return await window.createImageBitmap(file);
        } catch (error) {
            // Fall through to the browser image decoder for formats such as BMP.
        }
    }
    return new Promise((resolve, reject) => {
        const sourceUrl = URL.createObjectURL(file);
        const image = new Image();
        image.onload = () => {
            URL.revokeObjectURL(sourceUrl);
            resolve(image);
        };
        image.onerror = () => {
            URL.revokeObjectURL(sourceUrl);
            reject(new Error(observerText('Unsupported or damaged image')));
        };
        image.src = sourceUrl;
    });
}

async function loadClanCrestFile(file) {
    if (!file) return;
    const extensionAllowed = /\.(png|jpe?g|webp|gif|bmp)$/i.test(file.name || '');
    if ((!String(file.type || '').startsWith('image/') && !extensionAllowed) || String(file.type || '').includes('svg')) {
        state.clanCrestMessage = { kind: 'error', text: observerText('Choose a PNG, JPEG, WebP, GIF or BMP image') };
        renderClanDetail();
        return;
    }
    if (file.size > 5 * 1024 * 1024) {
        state.clanCrestMessage = { kind: 'error', text: observerText('The image must be 5 MB or smaller') };
        renderClanDetail();
        return;
    }
    try {
        const source = await decodeClanCrestImage(file);
        const sourceWidth = Number(source.width || source.naturalWidth || 0);
        const sourceHeight = Number(source.height || source.naturalHeight || 0);
        if (!sourceWidth || !sourceHeight || sourceWidth > 8192 || sourceHeight > 8192 || sourceWidth * sourceHeight > 24000000) {
            source.close?.();
            throw new Error(observerText('Image dimensions are too large'));
        }
        resetClanCrestDraft();
        state.clanCrestSource = source;
        buildClanCrestDraft(source, file.name || observerText('Image'));
        state.clanCrestMessage = null;
    } catch (error) {
        state.clanCrestMessage = { kind: 'error', text: error.message || observerText('Could not read this image') };
    }
    renderClanDetail();
}

async function refreshManagedClan(clanId) {
    state.clanLastLoadedAt = 0;
    await loadClanDirectory({ force: true });
    await loadClanDetail(clanId, { updateRoute: false });
}

async function generateClanCrests(prompt, monogram, monogramColor) {
    const generation = state.clanCrestGeneration;
    const clanId = Number(state.clanDetail?.clan?.id || 0);
    if (!clanId || generation.controller || state.clanCrestSaving) return;
    generation.prompt = prompt.trim();
    generation.monogram = monogram.toUpperCase();
    generation.monogramColor = monogramColor;
    generation.error = '';
    generation.controller = new AbortController();
    renderClanDetail();
    try {
        const response = await fetch(`/observer/api/clan/${encodeURIComponent(clanId)}/crest/generate`, {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ prompt: generation.prompt, monogram: generation.monogram, monogramColor }),
            signal: generation.controller.signal
        });
        const result = await response.json().catch(() => ({}));
        if (!response.ok || !result.ok) throw new Error(clanCrestErrorMessage(result.code, result.error || observerText('Could not generate crests (HTTP {0})', response.status)));
        generation.candidates = result.candidates.map(({ pixels, preview }) => ({
            pixels, previewUrl: `data:image/bmp;base64,${preview}`
        }));
        generation.candidateMonogram = generation.monogram;
        generation.candidateMonogramColor = monogramColor;
        if (state.clanCrestGeneration === generation && state.clanCrestDraft?.candidate) resetClanCrestDraft();
    } catch (error) {
        if (error.name !== 'AbortError') generation.error = error.message || observerText('Could not generate crests');
    } finally {
        generation.controller = null;
        if (state.clanCrestGeneration === generation) renderClanDetail();
    }
}

function selectGeneratedClanCrest(index) {
    const generation = state.clanCrestGeneration;
    const candidate = generation.candidates[index];
    if (!candidate || generation.controller || state.clanCrestSaving) return;
    resetClanCrestDraft();
    state.clanCrestDraft = { ...candidate, candidate, fileName: observerText('Generated crest') };
    state.clanCrestMessage = null;
    renderClanDetail();
    els.clanManagerContent?.querySelector(`[data-clan-crest-candidate="${index}"]`)?.focus({ preventScroll: true });
}

async function saveClanCrest() {
    const clanId = Number(state.clanDetail?.clan?.id || 0);
    if (!clanId || !state.clanCrestDraft || state.clanCrestSaving) return;
    if (state.clanCrestDraft.candidate && state.clanCrestGeneration.controller) return;
    state.clanCrestSaving = true;
    state.clanCrestMessage = null;
    renderClanDetail();
    try {
        const response = await fetch(`/observer/api/clan/${encodeURIComponent(clanId)}/crest`, {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ width: 16, height: 12, pixels: state.clanCrestDraft.pixels })
        });
        const result = await response.json();
        if (!response.ok || !result.ok) throw new Error(clanCrestErrorMessage(result.code, result.error));
        resetClanCrestDraft();
        state.clanCrestMessage = { kind: 'success', text: observerText('Crest saved and sent to the game client') };
        await refreshManagedClan(clanId);
    } catch (error) {
        state.clanCrestSaving = false;
        state.clanCrestMessage = { kind: 'error', text: error.message || observerText('Could not save the crest') };
        renderClanDetail();
    }
}

async function removeClanCrest() {
    const clanId = Number(state.clanDetail?.clan?.id || 0);
    if (!clanId || state.clanCrestSaving || !window.confirm(observerText('Remove the clan crest? This cannot be undone.'))) return;
    state.clanCrestSaving = true;
    state.clanCrestMessage = null;
    renderClanDetail();
    try {
        const response = await fetch(`/observer/api/clan/${encodeURIComponent(clanId)}/crest`, { method: 'DELETE' });
        const result = await response.json();
        if (!response.ok || !result.ok) throw new Error(clanCrestErrorMessage(result.code, result.error));
        resetClanCrestDraft();
        state.clanCrestMessage = { kind: 'success', text: observerText('Crest removed') };
        await refreshManagedClan(clanId);
    } catch (error) {
        state.clanCrestSaving = false;
        state.clanCrestMessage = { kind: 'error', text: error.message || observerText('Could not remove the crest') };
        renderClanDetail();
    }
}

function clanWarBadge(clanId) {
    const brief = ClanWars.summary(state.clanWars, clanId);
    return brief?.total ? `<span class="clan-war-directory-badge ${brief.tone}" title="${text(brief.label)}">${brief.mutual ? observerText('War') : '!'}</span>` : '';
}

function renderClanWars() {
    const panel = els.clanDetail?.querySelector('[data-clan-wars]');
    if (!panel || !state.clanDetail?.clan) return;
    const expanded = panel.querySelector('details')?.open;
    panel.innerHTML = ClanWars.render(state.clanWars, state.clanDetail.clan.id, {
        clans: clanItems(), error: state.clanWarError, relative: formatRelative, time: formatTime });
    if (expanded) panel.querySelector('details')?.setAttribute('open', '');
}

async function loadClanWars({ force = false } = {}) {
    if (!state.clanOpen || document.hidden || !state.live || state.clanWarLoading
        || !force && Date.now() - state.clanWarLoadedAt < 10000) return;
    state.clanWarLoading = true;
    const epoch = state.worldEpoch;
    state.clanWarLoadedAt = Date.now();
    const controller = new AbortController(), timeout = window.setTimeout(() => controller.abort(), 10000);
    try {
        const response = await fetch('/observer/api/clans/wars', { cache: 'no-store', signal: controller.signal });
        if (!response.ok) throw new Error(`HTTP ${response.status}`);
        const snapshot = await response.json();
        if (!Array.isArray(snapshot?.declarations)) throw new Error(observerText('Invalid war snapshot'));
        if (epoch !== state.worldEpoch) { state.clanWarLoadedAt = 0; return; }
        state.clanWars = snapshot;
        state.clanWarError = null;
        state.clanWarLoadedAt = Date.now();
    } catch (error) { state.clanWarError = error.message; }
    finally {
        window.clearTimeout(timeout);
        state.clanWarLoading = false;
        if (state.clanOpen) { renderClans({ renderDetail: false }); renderClanWars(); }
    }
}

async function loadClanDirectory({ force = false, selectFirst = false } = {}) {
    loadClanWars({ force });
    if (!force && !state.clanOpen && state.clanDirectory) return;
    if (!force && Date.now() - state.clanLastLoadedAt < 10000) return;
    try {
        const response = await fetch('/observer/api/clans', { cache: 'no-store' });
        if (!response.ok) throw new Error(`HTTP ${response.status}`);
        const directory = await response.json();
        state.clanDirectory = directory;
        state.clanLastLoadedAt = Date.now();
        state.clanError = null;
        if (state.clanMapScope) {
            state.clanMapScope.name = clanMapName(state.clanMapScope.id);
            renderMapScope();
        }
        const selectedExists = clanItems().some((clan) => Number(clan.id) === Number(state.selectedClanId));
        if ((selectFirst || !selectedExists) && clanItems().length) selectClan(Number(clanItems()[0].id));
        renderClans({ renderDetail: !state.clanDetail });
        playerPages?.render();
        const detailClanId = Number(state.clanDetail?.clan?.id || 0);
        const selectedOverview = clanItems().find((clan) => Number(clan.id) === Number(state.selectedClanId));
        const selectedSignature = clanOverviewSignature(selectedOverview);
        const detailChanged = Boolean(state.clanDetail && selectedSignature !== state.clanDetailSignature);
        if (state.clanOpen && state.selectedClanId && (selectFirst || detailClanId !== Number(state.selectedClanId) || detailChanged)) {
            loadClanDetail(state.selectedClanId, { updateRoute: false });
        }
    } catch (error) {
        state.clanError = error.message;
        renderClans();
    }
}

function openClans(clanId = null, { updateRoute = true } = {}) {
    setApplicationView({ name: 'clans', id: Number(clanId) || null });
    if (state.clanMapScope) clearClanMapScope({ updateRoute: false });
    if (state.rankingOpen) closeRankings({ updateRoute: false });
    if (state.raidBossOpen) closeRaidBosses({ updateRoute: false });
    const requestedClanId = Number(clanId) || null;
    if (requestedClanId) {
        selectClan(requestedClanId);
        state.clanSearch = '';
        state.clanDetail = null;
        state.clanDetailSignature = null;
        state.clanError = null;
        if (els.clanSearch) els.clanSearch.value = '';
    }
    state.clanOpen = true;
    state.clanFocusReturn = document.activeElement;
    els.clansModal.hidden = false;
    els.observerShell?.setAttribute('aria-hidden', 'true');
    if (els.observerShell) els.observerShell.inert = true;
    document.body.classList.add('rankings-open');
    document.title = observerText('Clans · World Observer');
    renderClans();
    loadClanDirectory({ force: true, selectFirst: !requestedClanId });
    requestAnimationFrame(() => els.closeClans.focus());
    if (updateRoute) commitRoute({ name: 'clans', id: requestedClanId });
}

function closeClans({ updateRoute = true } = {}) {
    if (!state.clanOpen) return;
    state.clanOpen = false;
    els.clanManagerDialog?.close();
    els.clansModal.hidden = true;
    els.observerShell?.removeAttribute('aria-hidden');
    if (els.observerShell) els.observerShell.inert = false;
    if (!state.rankingOpen && !state.raidBossOpen) document.body.classList.remove('rankings-open');
    if (updateRoute) document.title = 'World Observer';
    state.clanFocusReturn?.focus?.();
    state.clanFocusReturn = null;
    state.clanManagerOpen = false;
    state.clanCrestMessage = null;
    resetClanCrestDraft();
    resetClanCrestGeneration();
    resetClanOrderDraft();
    if (updateRoute) { commitRoute({ name: 'world' }); setApplicationView({ name: 'world' }); }
}

function eligibleActors() {
    return actors().filter(ActorFilters.isEligible);
}

const searchTextByActor = new WeakMap();
function actorSearchText(actor) {
    const classes = state.snapshot?.classes;
    const cached = searchTextByActor.get(actor);
    if (cached && cached.classes === classes) return cached.text;
    const text = [
        actor.name,
        actor.phase,
        phaseLabel(actor.phase),
        actor.mode,
        actor.intent,
        displayActivity(actor),
        actor.role,
        roleLabel(actor.role),
        actorClassName(actor),
        actor.build?.classFamily,
        actor.region,
        actor.area?.name,
        actor.area?.parentRegion,
        actor.home?.region,
        actor.spot?.name,
        actor.classId
    ].filter(Boolean).join(' ').toLowerCase();
    searchTextByActor.set(actor, { classes, text });
    return text;
}

function isVisible(actor) {
    if (state.phase === 'cold' && !['cold', 'warm'].includes(actor.phase)) return false;
    if (!['all', 'players', 'cold'].includes(state.phase) && actor.phase !== state.phase) return false;
    if (state.phase === 'players' && actor.kind !== 'player') return false;
    if (state.search && !actorSearchText(actor).includes(state.search)) return false;
    return ActorFilters.matches(actor, state);
}

function filteredActors() {
    const scope = state.clusterScope?.actorKeys;
    return clanScopedActors().filter((actor) => (!scope || scope.has(actorKey(actor))) && isVisible(actor));
}

function actorKey(actor) {
    return `${actor.kind || 'bot'}:${actor.id}`;
}

function mapActorSignature(actor) {
    if (!actor) return null;
    const loc = mapLocation(actor);
    return JSON.stringify([
        actorKey(actor),
        Number(loc?.locX || 0),
        Number(loc?.locY || 0),
        Number(loc?.locZ || 0),
        actor.phase,
        phaseColor(actor),
        actorSearchText(actor),
        Number(actor.level || 0),
        Number(actor.clan?.id || 0),
        ActorFilters.classKey(actor),
        ActorFilters.isEligible(actor),
        ActorFilters.isSurfaceActor(actor)
    ]);
}

function isSurfaceActor(actor) {
    return ActorFilters.isSurfaceActor(actor);
}

function mapLocation(actor) {
    return ActorFilters.mapLocation(actor);
}

function renderGrid() {
    const tiles = mapMeta();
    els.gridLines.innerHTML = '';
    for (let x = 0; x <= tiles.width; x += tiles.blockPx) {
        els.gridLines.appendChild(svgEl('line', { x1: x, x2: x, y1: 0, y2: tiles.height }));
    }
    for (let y = 0; y <= tiles.height; y += tiles.blockPx) {
        els.gridLines.appendChild(svgEl('line', { x1: 0, x2: tiles.width, y1: y, y2: y }));
    }
}

function renderTiles() {
    const tiles = mapMeta();
    const hiddenKey = JSON.stringify(tiles.hiddenRanges || []);
    const missingTiles = new Set(tiles.missingTiles || []);
    const missingKey = JSON.stringify(tiles.missingTiles || []);
    const tileKey = `${tiles.rawBaseUrl}|${tiles.x.min}-${tiles.x.max}|${tiles.y.min}-${tiles.y.max}|${tiles.blockPx}|${hiddenKey}|${missingKey}`;
    if (state.renderedTileKey === tileKey) return;

    els.tileLayer.innerHTML = '';
    const coverage = els.worldMap.querySelector('#atlasCoverage');
    coverage.replaceChildren();
    for (const element of els.worldMap.querySelectorAll('#atlasMask, #atlasEdgeFeather')) {
        element.setAttribute('x', -tiles.blockPx);
        element.setAttribute('y', -tiles.blockPx);
        element.setAttribute('width', tiles.width + tiles.blockPx * 2);
        element.setAttribute('height', tiles.height + tiles.blockPx * 2);
    }
    for (let x = tiles.x.min; x <= tiles.x.max; x += 1) {
        for (let y = tiles.y.min; y <= tiles.y.max; y += 1) {
            const hidden = window.WorldObserverMapAtlas.hidden(x, y);
            if (hidden || missingTiles.has(`${x}_${y}`)) continue;

            // Feather the union of all surface tiles, leaving shared edges opaque.
            coverage.appendChild(svgEl('rect', {
                x: (x - tiles.x.min) * tiles.blockPx,
                y: (y - tiles.y.min) * tiles.blockPx,
                width: tiles.blockPx,
                height: tiles.blockPx
            }));
            els.tileLayer.appendChild(svgEl('image', {
                href: `${tiles.rawBaseUrl}/${x}_${y}.${tiles.extension || 'jpg'}`,
                x: (x - tiles.x.min) * tiles.blockPx,
                y: (y - tiles.y.min) * tiles.blockPx,
                width: tiles.blockPx,
                height: tiles.blockPx,
                preserveAspectRatio: 'none'
            }));
        }
    }
    state.renderedTileKey = tileKey;
}

function renderLabels() {
    const snap = state.snapshot;
    els.regionLabels.innerHTML = '';
    if (!snap || !state.showMapLabels) return;

    const viewportWidth = state.viewport?.width || mapMeta().width;
    const showLabels = viewportWidth < 10000;
    const labelSize = clamp(viewportWidth / 55, 44, 135);
    snap.labels.forEach((label) => {
        const point = project(label);
        els.regionLabels.appendChild(svgEl('circle', {
            cx: point.x,
            cy: point.y,
            r: label.kind === 'town' ? 48 : 36
        }));
        if (!showLabels) return;
        const labelText = svgEl('text', { x: point.x + 85, y: point.y - 70, style: `font-size:${labelSize}px` });
        labelText.textContent = label.name;
        els.regionLabels.appendChild(labelText);
    });
}

function clusterCellSize() {
    return screenUnits(58);
}

function screenUnits(pixels) {
    return pixels / (activeMapMetrics || mapViewportMetrics()).scale;
}

function pointHitElement(screenSize = 30) {
    const size = screenUnits(screenSize);
    return svgEl('rect', {
        class: 'point-hit',
        x: -size / 2,
        y: -size / 2,
        width: size,
        height: size,
        fill: 'transparent'
    });
}

function clusterActors(items) {
    const projected = items.map((actor) => {
        const loc = mapLocation(actor);
        return loc ? { actor, point: project(loc) } : null;
    }).filter(Boolean);
    const groups = MapClusters.clusterProjected(projected, {
        cellSize: clusterCellSize(),
        viewport: visibleMapViewport(),
        margin: screenUnits(72)
    });

    return groups.map((group) => ({
        members: group.members,
        point: group.point,
        size: group.size,
        color: clusterColor(group.members),
        selected: group.members.some(({ actor }) => ActorFilters.matchesSelection(actor, state.selectedId))
    }));
}

function clusterColor(cluster) {
    if (cluster.some(({ actor }) => actor.isPk)) return COLORS.pk;
    const colors = new Set(cluster.map(({ actor }) => phaseColor(actor)));
    return colors.size === 1 ? colors.values().next().value : COLORS.mixed;
}

function actorLabel(actor) {
    return observerText('{0}{1} · Lv {2} · {3} · {4}', actor.isPk ? 'PK ' : '', actor.name, actor.level, actorClassName(actor), displayActivity(actor));
}

function addPointHandlers(group, handler) {
    group.addEventListener('pointerdown', (event) => {
        if (event.button !== 0) return;
        event.stopPropagation();
    });
    group.addEventListener('pointerup', (event) => {
        if (event.button !== 0) return;
        event.stopPropagation();
    });
    group.addEventListener('click', (event) => {
        event.stopPropagation();
        handler();
    });
    group.addEventListener('keydown', (event) => {
        if (event.key !== 'Enter' && event.key !== ' ') return;
        event.preventDefault();
        handler();
    });
}

function renderSinglePoint(cluster) {
    const actor = cluster.members[0].actor;
    const point = cluster.point;
    const color = phaseColor(actor);
    const radius = screenUnits(actor.kind === 'player' ? 7.5 : actor.phase === 'hot' ? 7 : 5.5);
    const selected = ActorFilters.matchesSelection(actor, state.selectedId);
    const group = svgEl('g', {
        class: `point${selected ? ' is-selected' : ''}`,
        transform: `translate(${point.x}, ${point.y})`,
        tabindex: 0,
        role: 'button',
        'aria-label': actorLabel(actor)
    });
    addPointHandlers(group, () => selectActor(actor.id, actor.kind));
    group.appendChild(pointHitElement(30));
    group.appendChild(svgEl('circle', { class: 'point-ring', r: radius + screenUnits(3.5), stroke: color, 'vector-effect': 'non-scaling-stroke' }));
    group.appendChild(svgEl('circle', { class: 'point-core', r: radius, fill: color, 'vector-effect': 'non-scaling-stroke' }));

    const showName = actor.kind === 'player' || actor.phase === 'hot' || (state.viewport?.width || 99999) < 2000;
    if (showName) {
        const label = svgEl('text', {
            class: 'point-label',
            x: radius + screenUnits(7),
            y: screenUnits(3),
            style: `font-size:${screenUnits(11)}px;stroke-width:${screenUnits(3)}px`
        });
        label.textContent = actor.name;
        group.appendChild(label);
    }
    els.pointsLayer.appendChild(group);
}

function renderCluster(cluster) {
    const radiusPx = clamp(12 + (Math.log2(cluster.size) * 1.05), 14, 21);
    const radius = screenUnits(radiusPx);
    const selected = cluster.selected;
    const first = cluster.members[0].actor;
    const group = svgEl('g', {
        class: `point cluster-point${selected ? ' is-selected' : ''}`,
        transform: `translate(${cluster.point.x}, ${cluster.point.y})`,
        tabindex: 0,
        role: 'button',
        'aria-label': observerText('{0} actors near {1}', cluster.size, clusterLocation(cluster))
    });
    addPointHandlers(group, () => focusCluster(cluster));
    group.appendChild(pointHitElement(Math.max(36, radiusPx * 2 + 8)));
    group.appendChild(svgEl('circle', { class: 'cluster-ring', r: radius + screenUnits(3), stroke: cluster.color, 'vector-effect': 'non-scaling-stroke' }));
    group.appendChild(svgEl('circle', { class: 'cluster-core', r: radius, fill: cluster.color, 'vector-effect': 'non-scaling-stroke' }));
    const count = svgEl('text', {
        class: 'cluster-count',
        x: 0,
        y: screenUnits(4.5),
        'text-anchor': 'middle',
        style: `font-size:${screenUnits(clamp(10.5 + Math.log2(cluster.size) * 0.38, 11, 13.5))}px`
    });
    count.textContent = cluster.size.toLocaleString(globalThis.WorldObserverI18n?.locale);
    group.appendChild(count);
    const phaseCounts = Object.entries(cluster.members.reduce((counts, { actor }) => {
        const key = actor.kind === 'player' ? 'players' : actor.phase;
        counts[key] = (counts[key] || 0) + 1;
        return counts;
    }, {})).sort((a, b) => b[1] - a[1]).slice(0, 2);
    if (phaseCounts.length > 1) {
        const breakdown = svgEl('text', {
            class: 'cluster-breakdown',
            x: 0,
            y: radius + screenUnits(13),
            'text-anchor': 'middle',
            style: `font-size:${screenUnits(9)}px;stroke-width:${screenUnits(2.2)}px`
        });
        breakdown.textContent = phaseCounts.map(([key, count]) => `${phaseLabel(key)} ${count}`).join(' · ');
        group.appendChild(breakdown);
    }
    els.pointsLayer.appendChild(group);
}

function renderPoints() {
    return withMapMetrics(renderMapPoints);
}

function renderMapPoints() {
    els.pointsLayer.innerHTML = '';
    renderMammonPoints();
    if (!state.snapshot) {
        renderRaidBossPoints();
        renderKnowledgeNpcPoints();
        return;
    }

    const visible = filteredActors().filter(isSurfaceActor);
    const clusters = clusterActors(visible);
    clusters.forEach((cluster) => cluster.size === 1 ? renderSinglePoint(cluster) : renderCluster(cluster));
    renderRaidBossPoints();
    renderKnowledgeNpcPoints();
}

function renderMammonPoints() {
    const layer = els.mammonLayer;
    const mammon = state.snapshot?.mammon;
    if (!layer) return;
    // Retain keyboard focus through ordinary actor updates and map zooms.
    if (!mammon?.npcs.length) {
        layer.replaceChildren();
        delete layer.dataset.revision;
        return;
    }
    if (layer.dataset.revision !== mammon.revision) {
        layer.replaceChildren();
        layer.dataset.revision = mammon.revision;
        for (const npc of mammon.npcs) {
            const smith = npc.id === 8126;
            const { locX, locY, locZ } = npc.loc;
            const description = [npc.name, npc.place, [locX, locY, locZ].join(', ')].filter(Boolean).join(' · ');
            const group = svgEl('g', {
                class: 'mammon-point ' + (smith ? 'smith' : 'merchant'),
                role: 'button', tabindex: 0, 'aria-label': description
            });
            addPointHandlers(group, () => focusMapDestination('mammon:' + npc.objectId));
            const title = svgEl('title');
            title.textContent = description;
            group.appendChild(title);
            group.appendChild(svgEl('circle', { r: 16, fill: 'transparent' }));
            group.appendChild(svgEl('circle', { class: 'mammon-ring', r: 12 }));
            // Anvil and stacked coins, drawn in local screen pixels.
            group.appendChild(svgEl('path', {
                class: 'mammon-symbol',
                d: smith ? 'M-8 -5H7V-1H4Q1 2 4 4H6V6H-5V4H-3Q0 1 -3 -1Q-7 -1 -8 -5Z'
                    : 'M-6 -4a6 2.5 0 1 0 12 0a6 2.5 0 1 0 -12 0 M-6 -1Q0 4 6 -1V1Q0 6 -6 1Z M-6 3Q0 8 6 3V5Q0 10 -6 5Z'
            }));
            for (const [style, value, y] of [
                ['short', 'Mammon', smith ? -18 : 25],
                ['name', npc.name, smith ? -33 : 26],
                ['place', npc.place, smith ? -18 : 41]
            ]) {
                const label = svgEl('text', { class: style, y, 'text-anchor': 'middle' });
                label.textContent = value;
                group.appendChild(label);
            }
            layer.appendChild(group);
        }
    }
    const view = visibleMapViewport();
    layer.classList.toggle('detailed', view.width < 4200);
    mammon.npcs.forEach((npc, i) => {
        const { x, y } = project(npc.anchor);
        const group = layer.children[i];
        group.setAttribute('transform', 'translate(' + x + ',' + y + ') scale(' + screenUnits(1) + ')');
        group.setAttribute('tabindex', x >= view.x && x <= view.x + view.width && y >= view.y && y <= view.y + view.height ? 0 : -1);
    });
}

function renderRaidBossPoints() {
    return withMapMetrics(renderRaidBossMapPoints);
}

function renderRaidBossMapPoints() {
    if (!state.showMapRaids && state.phase !== 'raidbosses' && !state.selectedRaidBossId) { els.raidBossLayer.innerHTML = ''; return; }
    if (!els.raidBossLayer) return;
    els.raidBossLayer.innerHTML = '';
    if (!state.showMapRaids && state.phase !== 'raidbosses' && !state.selectedRaidBossId) return;
    const viewportWidth = state.viewport?.width || 99999;
    const bosses = raidBossItems()
        .filter((boss) => boss.status === 'alive' && boss.loc && (
            state.showMapRaids || state.phase === 'raidbosses' || String(boss.id) === String(state.selectedRaidBossId)
        ));
    const clusters = state.showMapRaids || state.phase === 'raidbosses'
        ? MapClusters.clusterProjected(bosses.map((boss) => ({ boss, point: project(boss.location?.area?.mapAnchor || boss.loc) })), {
            cellSize: screenUnits(48),
            viewport: visibleMapViewport(),
            margin: screenUnits(64)
        })
        : bosses.map((boss) => ({ members: [{ boss, point: project(boss.location?.area?.mapAnchor || boss.loc) }], point: project(boss.location?.area?.mapAnchor || boss.loc), size: 1 }));

    clusters.forEach((cluster) => {
        if (cluster.size > 1) {
            renderRaidBossCluster(cluster);
            return;
        }
        const boss = cluster.members[0].boss;
        const point = cluster.point;
        const selected = String(boss.id) === String(state.selectedRaidBossId);
        const radius = screenUnits(9);
        const group = svgEl('g', {
            class: `raid-boss-point${selected ? ' is-selected' : ''}`,
            transform: `translate(${point.x}, ${point.y})`,
            tabindex: 0,
            role: 'button',
            'aria-label': observerText('{0}, level {1}, {2}', boss.name, boss.level, boss.location?.name || observerText('unknown location'))
        });
        addPointHandlers(group, () => focusRaidBoss(boss.id));
        group.appendChild(pointHitElement(34));
        group.appendChild(svgEl('circle', { class: 'raid-boss-ring', r: radius + screenUnits(4), 'vector-effect': 'non-scaling-stroke' }));
        group.appendChild(svgEl('path', {
            class: 'raid-boss-core',
            d: `M 0 ${-radius} L ${radius} 0 L 0 ${radius} L ${-radius} 0 Z`,
            'vector-effect': 'non-scaling-stroke'
        }));
        if (selected || viewportWidth < 2000) {
            const label = svgEl('text', {
                class: 'raid-boss-label',
                x: radius + screenUnits(8),
                y: screenUnits(4),
                style: `font-size:${screenUnits(11)}px`
            });
            label.textContent = boss.name;
            group.appendChild(label);
        }
        els.raidBossLayer.appendChild(group);
    });
}

function knowledgeNpcMapPoints() {
    return (state.knowledgeNpcFocus?.spawns || []).flatMap((spawn) => spawn.mapPoints || []);
}

function renderKnowledgeNpcScope() {
    if (!els.npcMapScope || !els.npcMapScopeName) return;
    const focus = state.knowledgeNpcFocus;
    els.npcMapScope.hidden = !focus && !state.knowledgeNpcLoading;
    els.npcMapScopeName.textContent = state.knowledgeNpcLoading
        ? observerText('Loading…')
        : focus ? observerText('{0} · {1} locations', focus.name, knowledgeNpcMapPoints().length) : '—';
}

function renderKnowledgeNpcPoints() {
    return withMapMetrics(renderKnowledgeNpcMapPoints);
}

function renderKnowledgeNpcMapPoints() {
    if (!els.npcSpawnLayer) return;
    els.npcSpawnLayer.innerHTML = '';
    renderKnowledgeNpcScope();
    const focus = state.knowledgeNpcFocus;
    const locations = knowledgeNpcMapPoints();
    if (!focus || !locations.length) return;
    const projected = locations.map((location) => ({ location, point: project(location) }));
    const clusters = MapClusters.clusterProjected(projected, {
        cellSize: screenUnits(42),
        viewport: visibleMapViewport(),
        margin: screenUnits(54)
    });
    const viewportWidth = state.viewport?.width || 99999;

    clusters.forEach((cluster) => {
        const radius = screenUnits(cluster.size > 1 ? clamp(11 + Math.log2(cluster.size), 12, 18) : 8);
        const group = svgEl('g', {
            class: `npc-spawn-point${cluster.size > 1 ? ' is-cluster' : ''}`,
            transform: `translate(${cluster.point.x}, ${cluster.point.y})`,
            tabindex: 0,
            role: 'button',
            'aria-label': cluster.size > 1 ? observerText('{0} spawn locations for {1}', cluster.size, focus.name) : observerText('Spawn location for {0}', focus.name)
        });
        addPointHandlers(group, () => focusMapPoints(cluster.members.map(({ point }) => point), 38));
        group.appendChild(pointHitElement(Math.max(32, radius * 2)));
        group.appendChild(svgEl('circle', { class: 'npc-spawn-ring', r: radius + screenUnits(4), 'vector-effect': 'non-scaling-stroke' }));
        group.appendChild(svgEl('circle', { class: 'npc-spawn-core', r: radius, 'vector-effect': 'non-scaling-stroke' }));
        if (cluster.size > 1) {
            const count = svgEl('text', {
                class: 'npc-spawn-count', x: 0, y: screenUnits(4), 'text-anchor': 'middle', style: `font-size:${screenUnits(11)}px`
            });
            count.textContent = cluster.size.toLocaleString(globalThis.WorldObserverI18n?.locale);
            group.appendChild(count);
        } else if (viewportWidth < 4200 || locations.length === 1) {
            const label = svgEl('text', {
                class: 'npc-spawn-label', x: radius + screenUnits(8), y: screenUnits(4), style: `font-size:${screenUnits(11)}px`
            });
            label.textContent = focus.name;
            group.appendChild(label);
        }
        els.npcSpawnLayer.appendChild(group);
    });
}

function clearKnowledgeNpcFocus({ render = true, updateRoute = false } = {}) {
    state.knowledgeNpcFocus = null;
    state.knowledgeNpcLoading = false;
    state.knowledgeNpcRequest += 1;
    if (render) renderKnowledgeNpcPoints();
    if (updateRoute) { commitRoute({ name: 'world' }); setApplicationView({ name: 'world' }); }
}

async function loadKnowledgeNpcFocus(id) {
    const npcId = Number(id);
    if (!npcId) return;
    const request = ++state.knowledgeNpcRequest;
    state.knowledgeNpcLoading = true;
    renderKnowledgeNpcScope();
    try {
        const response = await fetch(`/observer/api/knowledge/npcs/${encodeURIComponent(npcId)}`, { cache: 'no-store' });
        const data = await response.json();
        if (!response.ok) throw new Error(observerText(data.error) || observerText('NPC lookup failed ({0})', response.status));
        if (request !== state.knowledgeNpcRequest) return;
        state.knowledgeNpcFocus = data;
        state.knowledgeNpcLoading = false;
        renderKnowledgeNpcPoints();
        const points = knowledgeNpcMapPoints().map(worldToMap);
        if (points.length) focusMapPoints(points, 54);
    } catch (error) {
        if (request !== state.knowledgeNpcRequest) return;
        state.knowledgeNpcFocus = null;
        state.knowledgeNpcLoading = false;
        renderKnowledgeNpcScope();
        console.warn('KnowledgeBase :: failed to focus NPC %d: %s', npcId, error.message);
    }
}

function raidBossClusterLocation(cluster) {
    const labels = cluster.members.map(({ boss }) => boss.location?.name).filter(Boolean);
    if (!labels.length) return observerText('this area');
    const counts = labels.reduce((result, label) => result.set(label, (result.get(label) || 0) + 1), new Map());
    return [...counts.entries()].sort((left, right) => right[1] - left[1])[0][0];
}

function renderRaidBossCluster(cluster) {
    const radiusPx = clamp(12 + Math.log2(cluster.size) * 1.2, 15, 21);
    const radius = screenUnits(radiusPx);
    const group = svgEl('g', {
        class: 'raid-boss-cluster',
        transform: `translate(${cluster.point.x}, ${cluster.point.y})`,
        tabindex: 0,
        role: 'button',
        'aria-label': observerText('{0} raid bosses near {1}', cluster.size, raidBossClusterLocation(cluster))
    });
    addPointHandlers(group, () => focusMapPoints(cluster.members.map(({ point }) => point), 38));
    group.appendChild(pointHitElement(Math.max(36, radiusPx * 2 + 8)));
    group.appendChild(svgEl('circle', { class: 'raid-boss-cluster-ring', r: radius + screenUnits(3), 'vector-effect': 'non-scaling-stroke' }));
    group.appendChild(svgEl('circle', { class: 'raid-boss-cluster-core', r: radius, 'vector-effect': 'non-scaling-stroke' }));
    const count = svgEl('text', {
        class: 'raid-boss-cluster-count',
        x: 0,
        y: screenUnits(4),
        'text-anchor': 'middle',
        style: `font-size:${screenUnits(12)}px`
    });
    count.textContent = cluster.size.toLocaleString(globalThis.WorldObserverI18n?.locale);
    group.appendChild(count);
    els.raidBossLayer.appendChild(group);
}

function focusRaidBoss(id) {
    const boss = raidBossItems().find((item) => String(item.id) === String(id));
    if (!boss || boss.status !== 'alive' || !boss.loc) { openRaidBosses({ updateRoute: false }); return; }
    setApplicationView({ name: 'world' });
    resetProfileCollections();
    state.selectedRaidBossId = boss.id;
    state.selectedId = null;
    state.clusterScope = null;
    state.detail = null;
    state.detailRequest += 1;
    closeRaidBosses({ updateRoute: false });
    const viewport = state.viewport || { x: 0, y: 0, width: mapMeta().width, height: mapMeta().height };
    const point = worldToMap(boss.location?.area?.mapAnchor || boss.loc);
    applyViewport({
        x: point.x - viewport.width * 0.5,
        y: point.y - viewport.height * 0.5,
        width: viewport.width,
        height: viewport.height
    });
    renderRaidBossPoints();
    renderRoster();
    renderSelected();
    commitRoute({ name: 'raid-bosses', id: boss.id });
}

function focusMapPoints(points, paddingPixels = 44) {
    if (!points.length) return;
    const xs = points.map((point) => point.x);
    const ys = points.map((point) => point.y);
    const pad = screenUnits(paddingPixels);
    const rect = els.worldMap.getBoundingClientRect();
    const aspect = Math.max(1, rect.width / Math.max(1, rect.height));
    let width = Math.max(240, Math.max(...xs) - Math.min(...xs) + pad * 2);
    let height = Math.max(170, Math.max(...ys) - Math.min(...ys) + pad * 2);
    if (width / height < aspect) width = height * aspect;
    else height = width / aspect;
    applyViewport({
        x: ((Math.min(...xs) + Math.max(...xs)) / 2) - width / 2,
        y: ((Math.min(...ys) + Math.max(...ys)) / 2) - height / 2,
        width,
        height
    });
}

function renderFilterCounts() {
    renderMapScope();
    const items = clanScopedActors().filter((actor) => (
        (!state.search || actorSearchText(actor).includes(state.search))
        && ActorFilters.matches(actor, state)
    ));
    const counts = {
        all: items.length,
        hot: items.filter((actor) => actor.phase === 'hot').length,
        warm: items.filter((actor) => actor.phase === 'warm').length,
        cold: items.filter((actor) => ['cold', 'warm'].includes(actor.phase)).length,
        players: items.filter((actor) => actor.kind === 'player').length,
        raidbosses: state.clanMapScope ? 0 : Number(state.snapshot?.raidBosses?.counts?.alive || 0)
    };
    Object.entries(counts).forEach(([key, value]) => {
        const count = els.filterStrip.querySelector(`[data-count-for="${key}"]`);
        if (count) count.textContent = value.toLocaleString(globalThis.WorldObserverI18n?.locale);
    });
}

function renderClassFilter() {
    const options = ActorFilters.classOptions(clanScopedActors(), state.snapshot?.classes || []);
    const signature = options.map((option) => `${option.key}:${option.label}`).join('|');
    if (signature === state.classOptionsSignature) return;
    state.classOptionsSignature = signature;

    if (state.classKey !== 'all' && !options.some((option) => option.key === state.classKey)) {
        state.classKey = 'all';
    }
    els.classFilter.innerHTML = [
        `<option value="all">${observerText('All classes')}</option>`,
        ...options.map((option) => `<option value="${escapeHtml(option.key)}">${text(option.label)}</option>`)
    ].join('');
    els.classFilter.value = state.classKey;
    renderActorFilterState();
}

function renderActorFilterState() {
    const active = state.minLevel !== null || state.maxLevel !== null || state.classKey !== 'all';
    els.clearActorFilters.hidden = !active;
}

function renderFilteredActorViews({ counts = true } = {}) {
    if (counts) renderFilterCounts();
    if (state.fit) {
        setSvgViewBox();
        renderLabels();
    }
    renderPoints();
    renderRoster();
    renderActorFilterState();
}

function updateLevelFilter(changed = null) {
    state.minLevel = ActorFilters.normalizeLevel(els.minLevelFilter.value);
    state.maxLevel = ActorFilters.normalizeLevel(els.maxLevelFilter.value);
    // Reconcile crossed bounds only after editing, not on a partial number.
    if (changed && state.minLevel !== null && state.maxLevel !== null && state.minLevel > state.maxLevel) {
        if (changed === 'min') {
            state.maxLevel = state.minLevel;
            els.maxLevelFilter.value = state.maxLevel;
        } else {
            state.minLevel = state.maxLevel;
            els.minLevelFilter.value = state.minLevel;
        }
    }
    renderFilteredActorViews();
}

function populationDisplayCounts(population = {}) {
    const services = Number(population.services ?? population.merchants ?? 0);
    const active = Number(population.active ?? Math.max(0, Number(population.hot || 0) - services));
    return { active, services };
}

function renderPopulation() {
    const snap = state.snapshot;
    const population = snap.population || {};
    const total = Number(population.total || snap.bots.length || 0);
    const { active, services } = populationDisplayCounts(population);
    els.botsTotal.textContent = total.toLocaleString(globalThis.WorldObserverI18n?.locale);
    els.playersTotal.textContent = (snap.players?.length || 0).toLocaleString(globalThis.WorldObserverI18n?.locale);
    els.populationSubline.textContent = observerText('{0} active on field · {1} services · {2} adventuring parties', number(active), number(services), number(population.parties || 0));
    els.lastRefresh.textContent = formatTime(snap.generatedAt);

    const phases = [
        { key: 'active', label: observerText('Active'), className: 'hot', count: active },
        { key: 'services', label: observerText('Services'), className: 'services', count: services },
        { key: 'cold', label: phaseLabel('cold'), className: 'cold', count: Number(population.cold || 0) + Number(population.warm || 0) }
    ];
    const phaseTotal = Math.max(1, phases.reduce((sum, phase) => sum + phase.count, 0));
    els.phaseBars.innerHTML = phases.map((phase) => {
        const count = phase.count;
        const width = Math.max(count ? 2 : 0, (count / phaseTotal) * 100);
        return `<div class="population-bar-row">
            <span class="phase-label"><i class="legend-dot ${phase.className}"></i>${phase.label}</span>
            <div class="population-track"><div class="population-fill ${phase.className}" style="width:${width}%"></div></div>
            <strong>${count.toLocaleString(globalThis.WorldObserverI18n?.locale)}</strong>
        </div>`;
    }).join('');
}

function renderMarket() {
    const market = state.snapshot?.population?.marketState || {};
    const dynamic = market.dynamic || {};
    const fixed = market.fixed || {};
    const activity = market.activity || {};
    const transactions = market.transactions || {};
    const trades = Number(activity.peerPurchases ?? activity.purchases ?? 0) + Number(activity.dynamicBuyerSales || 0);
    const tradedAdena = Number(activity.peerPurchaseAdena ?? activity.adenaTraded ?? 0) + Number(activity.dynamicBuyerAdena || 0);

    els.marketWts.textContent = compactNumber(dynamic.wts);
    els.marketWtb.textContent = compactNumber(dynamic.wtb);
    els.marketTrades.textContent = compactNumber(trades);
    els.marketAdena.textContent = compactNumber(tradedAdena);
    els.marketScope.textContent = observerText('{0} sell · {1} buy stores', number(fixed.wts || 0), number(fixed.wtb || 0));

    const towns = Object.entries(market.byTown || {}).map(([name, town]) => ({ name, ...town }))
        .filter((town) => Number(town.dynamicWts || 0) + Number(town.dynamicWtb || 0) > 0)
        .sort((left, right) => (
            Number(right.dynamicWts || 0) + Number(right.dynamicWtb || 0)
            - Number(left.dynamicWts || 0) - Number(left.dynamicWtb || 0)
            || String(left.name).localeCompare(String(right.name))
        )).slice(0, 4);
    els.marketTowns.innerHTML = towns.length ? towns.map((town) => {
        const tradeTown = transactions.byPeerTown?.[town.name] || {};
        return `
        <div class="market-town-row" title="${text(observerText('{0} fixed WTS · {1} fixed WTB · {2} peer Adena', town.fixedWts || 0, town.fixedWtb || 0, number(tradeTown.adena || 0)))}">
            <strong>${text(town.name)}</strong>
            <span><b>${number(town.dynamicWts || 0)}</b> WTS</span>
            <span><b>${number(town.dynamicWtb || 0)}</b> WTB</span>
            <span><b>${number(tradeTown.trades || 0)}</b> ${observerText('trades')}</span>
        </div>
    `;
    }).join('') : `<div class="list-empty">${observerText('No bot stores open.')}</div>`;

    const top = (market.topItems || [])[0];
    const demand = top?.publicDemand || {};
    els.marketTopItem.innerHTML = top
        ? `${observerText('Most active')} <strong>${text(top.name)}</strong> ${observerText('· {0} listed · {1} publicly wanted · {2} conditional', number(top.wtsUnits || 0), number(demand.units || 0), number(demand.conditionalUnits || 0))}`
        : observerText('No active listings yet');

    const recent = (transactions.recentPeerTrades || []).slice(0, 3);
    els.marketRecentTrades.innerHTML = recent.length ? recent.map((trade) => {
        const side = trade.channel === 'wtb' ? 'WTB' : 'WTS';
        const counterparty = trade.channel === 'wtb' ? trade.buyer?.name : trade.seller?.name;
        const action = trade.channel === 'wtb' ? observerText('sold to') : observerText('bought from');
        const at = Number(trade.at || 0) > 0
            ? new Date(Number(trade.at)).toLocaleTimeString(globalThis.WorldObserverI18n?.locale || 'en', { hour: '2-digit', minute: '2-digit' })
            : '—';
        return `<div class="market-trade-row" title="${text(observerText('{0} → {1} · {2} Adena', trade.seller?.name || observerText('Unknown seller'), trade.buyer?.name || observerText('Unknown buyer'), number(trade.adena || 0)))}">
            <b>${side}</b>
            <strong>${text(observerText('{0} x{1} {2} {3}', trade.itemName || observerText('Item {0}', trade.selfId), number(trade.quantity || 0), action, counterparty || 'bot'))}</strong>
            <time>${text(at)}</time>
        </div>`;
    }).join('') : `<div class="list-empty">${observerText('No trades yet.')}</div>`;

    const topTrade = (transactions.byPeerItem || [])[0];
    const peerTrades = Number(topTrade?.channels?.wts?.trades || 0) + Number(topTrade?.channels?.wtb?.trades || 0);
    els.marketTradeTop.innerHTML = topTrade
        ? `${observerText('Top traded')} <strong>${text(topTrade.name)}</strong> ${observerText('· {0} deals / {1} Adena', number(peerTrades), compactNumber(topTrade.adena || 0))}`
        : observerText('No completed trades yet');
}

function displayActivity(actor) {
    if (actor.kind === 'player' && actor.intent === 'autopilot') return observerText('Autopilot');
    if (actor.kind === 'player') return actor.online ? observerText('Online') : observerText('Offline');
    return activityLabel(actor.intent || actor.mode || 'idle');
}

function renderRoster() {
    if (state.phase === 'raidbosses') {
        const alive = Number(state.snapshot?.raidBosses?.counts?.alive || 0);
        els.visibleCount.textContent = observerText('{0} shown', number(alive));
        els.actorList.innerHTML = `<div class="list-empty">${observerText('Raid bosses are shown on the map. Open the Raid bosses panel for full status.')}</div>`;
        return;
    }
    const phaseRank = { hot: 0, warm: 1, cold: 2, player: 3 };
    const roster = filteredActors()
        .sort((a, b) => (phaseRank[a.phase] ?? 9) - (phaseRank[b.phase] ?? 9) || Number(b.level || 0) - Number(a.level || 0) || String(a.name).localeCompare(String(b.name)));
    const list = roster.slice(0, 30);
    els.visibleCount.textContent = list.length < roster.length
        ? observerText('{0} of {1} adventurers', list.length.toLocaleString(globalThis.WorldObserverI18n?.locale), roster.length.toLocaleString(globalThis.WorldObserverI18n?.locale))
        : observerText('{0} adventurers', roster.length.toLocaleString(globalThis.WorldObserverI18n?.locale));
    els.actorList.innerHTML = list.length ? list.map((actor) => `
        <button class="actor-row${ActorFilters.matchesSelection(actor, state.selectedId) ? ' is-selected' : ''}" type="button" data-roster-id="${escapeHtml(actor.id)}" data-roster-kind="${actor.kind}">
            <span class="phase-dot" style="background:${phaseColor(actor)}"></span>
            <span class="actor-main">
                <strong>${text(actor.isPk ? `PK ${actor.name}` : actor.name)}</strong>
                <span>${observerText('{0} · Lv {1}', text(actor.kind === 'player' ? actorClassName(actor) : `${phaseLabel(actor.phase)} · ${actorClassName(actor)} · ${roleLabel(actor.role || 'dps')} · ${displayActivity(actor)}`), number(actor.level, '?'))}</span>
            </span>
            <span class="actor-loc">${text(readablePlace(actor.region || actor.home?.region || actor.spot?.name, ''))}</span>
        </button>
    `).join('') : `<div class="list-empty">${observerText('No actors match this view.')}</div>`;
}

function actorById(id, kind) {
    if (!state.snapshot) return null;
    return kind === 'player'
        ? state.snapshot.players.find((player) => String(player.id) === String(id))
        : state.snapshot.bots.find((bot) => String(bot.id) === String(id));
}

function selectedActor() {
    if (!state.selectedId) return null;
    return state.detail || actorById(state.selectedId.id, state.selectedId.kind);
}

function reconcileSelectedActor() {
    if (!state.selectedId || !state.snapshot) return;
    if (document.body.dataset.view === 'profile' && (state.detailLoading || state.detailError)) return;

    const id = String(state.selectedId.id);
    const currentKind = state.selectedId.kind === 'player' ? 'player' : 'bot';
    const current = actorById(id, currentKind);
    if (current) return;
    if (
        currentKind === 'player'
        && (state.detailLoading || (state.detail?.kind === 'player' && String(state.detail.id) === id))
    ) return;

    const otherKind = currentKind === 'player' ? 'bot' : 'player';
    const actor = actorById(id, otherKind);
    if (!actor) {
        resetProfileCollections();
        state.selectedId = null;
        state.detail = null;
        state.detailError = null;
        state.detailLoading = false;
        state.detailRequest += 1;
        return;
    }

    // A live character can move between the bot and player collections.
    // Preserve its selection while switching to the collection that still owns it.
    resetProfileCollections();
    state.selectedId = { id: actor.id, kind: otherKind };
    state.detail = null;
    state.detailError = null;
    state.detailLoading = false;
    state.detailRequest += 1;
}

const BUILD_LABELS = Object.freeze({
    armor: {
        heavy: observerText('Heavy'),
        light: observerText('Light'),
        robe: observerText('Robe')
    },
    weapon: {
        one_handed_sword_or_blunt: observerText('One-handed sword or blunt'),
        one_handed_blunt: observerText('One-handed blunt'),
        caster_blunt_or_sword: observerText('Caster blunt or sword'),
        caster_weapon: observerText('Caster weapon'),
        bow: observerText('Bow'),
        dagger: observerText('Dagger')
    },
    grade: {
        none: observerText('No-grade'),
        d: observerText('D-grade'),
        c: observerText('C-grade'),
        b: observerText('B-grade'),
        a: observerText('A-grade'),
        s: observerText('S-grade')
    },
    playstyle: {
        simple_solo: observerText('Simple solo'),
        solo_or_duo_grind: observerText('Solo or duo grind'),
        safe_solo: observerText('Safe solo'),
        support_learner: observerText('Support learner')
    }
});

const PRIORITY_LABELS = Object.freeze({
    pAtk: observerText('Physical attack'),
    pDef: observerText('Physical defense'),
    mAtk: observerText('Magic attack'),
    mDef: observerText('Magic defense'),
    crit: observerText('Critical chance'),
    range: observerText('Range control'),
    evasion: observerText('Evasion'),
    hp: observerText('Max HP'),
    maxMp: observerText('Max MP'),
    cast_speed: observerText('Cast speed'),
    shot_efficiency: observerText('Soulshot efficiency'),
    spiritshot_efficiency: observerText('Spiritshot efficiency'),
    shield_defense: observerText('Shield defense'),
    aggro_control: observerText('Aggro control'),
    backstab_windows: observerText('Backstab positioning'),
    spoil_value: observerText('Spoil value'),
    carry_weight: observerText('Carry capacity'),
    craft_materials: observerText('Crafting materials'),
    mp_conservation: observerText('MP conservation'),
    buff_uptime: observerText('Buff uptime')
});

function humanizeToken(value) {
    return UiLanguage.humanize(value, '');
}

function readableToken(value) {
    return UiLanguage.humanize(value, '—');
}

function uiLabel(group, value, fallback = '—') {
    return UiLanguage.label(group, value, fallback);
}

function uiIcon(name, className = '') {
    return `<svg class="ui-icon${className ? ` ${escapeHtml(className)}` : ''}" aria-hidden="true"><use href="/observer/ui-icons.svg#${escapeHtml(name)}"></use></svg>`;
}

function phaseLabel(value) {
    return PHASE_LABELS[value] || readableToken(value);
}

function roleLabel(value) {
    return ROLE_LABELS[value] || readableToken(value);
}

function activityLabel(value) {
    return ACTIVITY_LABELS[value] || readableToken(value || 'idle');
}

function actorClassName(actor) {
    return observerText(ActorFilters.className(actor, state.snapshot?.classes || []))
        || (actor.build?.classFamily ? humanizeToken(actor.build.classFamily) : null)
        || (actor.kind === 'player' ? observerText('Player') : observerText('Unknown class'));
}

function readablePlace(value, fallback = '—') {
    if (!value || /^-?\d+_-?\d+$/.test(String(value))) return fallback;
    return readableToken(value);
}

function readableBuildValue(value, kind = '') {
    if (value === null || value === undefined || value === '') return '—';
    return BUILD_LABELS[kind]?.[value] || humanizeToken(value);
}

function readablePriority(value) {
    return PRIORITY_LABELS[value] || humanizeToken(value);
}

function partyLeaderLink(actor) {
    const party = actor.party;
    if (!party) return observerText('Solo');

    const leader = party.leader && typeof party.leader === 'object'
        ? party.leader
        : { name: party.leader || party.leaderName || null };
    const leaderId = Number(party.leaderId || leader.id || 0) || null;
    const leaderName = leader.name || (leaderId ? `#${leaderId}` : observerText('Unknown'));
    const leaderKind = ActorFilters.actorKind(leaderId, leader.kind, state.snapshot);
    const leaderValue = leaderId
        ? `<a class="inspector-link" href="#${escapeHtml(leaderKind)}-${escapeHtml(leaderId)}" data-party-leader-id="${escapeHtml(leaderId)}" data-party-leader-kind="${escapeHtml(leaderKind)}">${text(leaderName)}</a>`
        : text(leaderName);
    return observerText('{0} · leader {1}', text(roleLabel(party.role || actor.role || 'member')), leaderValue);
}

function actorClanLink(actor) {
    const clanId = Number(actor.clan?.id || 0);
    if (!clanId) return '—';
    const clanName = actor.clan?.name || observerText('Clan #{0}', clanId);
    return `<a class="inspector-link" href="#clan-${escapeHtml(clanId)}" data-actor-clan-id="${escapeHtml(clanId)}">${text(clanName)}</a>`;
}

function statCell(label, value) {
    return `<div class="stat-cell"><span>${text(label)}</span><strong title="${number(value)}">${number(value)}</strong></div>`;
}

function renderProgress(actor) {
    const stats = [
        actor.exp !== undefined ? [observerText('EXP'), actor.exp] : null,
        actor.sp !== undefined ? [observerText('SP'), actor.sp] : null,
        actor.adena !== undefined ? ['Adena', actor.adena] : null,
        actor.equipmentValue !== undefined ? [observerText('Gear value'), actor.equipmentValue] : null,
        actor.counters ? [observerText('Wins'), actor.counters.fightsWon ?? 0] : null,
        actor.counters ? [observerText('Deaths'), actor.counters.deaths ?? 0] : null,
        actor.pvp !== undefined ? ['PvP', actor.pvp] : null,
        actor.pk !== undefined ? ['PK', actor.pk] : null,
        actor.karma !== undefined ? [observerText('Karma'), actor.karma] : null
    ].filter(Boolean);
    if (!stats.length) return '';
    return `<section class="inspector-block compact-block">
        <div class="inspector-block-title"><h3>${observerText('Progress & wealth')}</h3><span>${observerText('Lifetime totals')}</span></div>
        <div class="combat-stats progress-stats">${stats.map(([label, value]) => statCell(label, value)).join('')}</div>
    </section>`;
}

function vitalBar(label, vital, color) {
    const pct = clamp(Number(vital?.[`${label.toLowerCase()}Pct`] || 0), 0, 100);
    return `<div class="vital-row"><span>${label}</span><div class="vital-track"><div class="vital-fill" style="width:${pct}%;background:${color}"></div></div><strong>${pct}%</strong></div>`;
}

const PAPERDOLL_SLOTS = Object.freeze([
    { key: 'earring-left', label: observerText('Left earring'), short: observerText('ER'), slotIds: [1], edge: 'left' },
    { key: 'head', label: observerText('Head'), short: observerText('HD'), slotIds: [6] },
    { key: 'necklace', label: observerText('Necklace'), short: observerText('NK'), slotIds: [3], edge: 'right' },
    { key: 'ring-left', label: observerText('Left ring'), short: observerText('RG'), slotIds: [4], edge: 'left' },
    { key: 'chest', label: 'Chest / full armor', short: observerText('CH'), slotIds: [10, 15] },
    { key: 'weapon', label: observerText('Weapon'), short: observerText('WP'), slotIds: [7, 14], edge: 'left' },
    { key: 'shield', label: observerText('Shield'), short: observerText('SH'), slotIds: [8], edge: 'right' },
    { key: 'gloves', label: observerText('Gloves'), short: observerText('GL'), slotIds: [9], edge: 'left' },
    { key: 'legs', label: observerText('Legs'), short: observerText('LG'), slotIds: [11] },
    { key: 'cloak', label: observerText('Cloak'), short: observerText('CL'), slotIds: [13], edge: 'right' },
    { key: 'feet', label: observerText('Feet'), short: observerText('FT'), slotIds: [12] },
    { key: 'ring-right', label: observerText('Right ring'), short: observerText('RG'), slotIds: [5], edge: 'right' },
    { key: 'earring-right', label: observerText('Right earring'), short: observerText('ER'), slotIds: [2], edge: 'right' }
]);

function paperdollItem(items, slotIds, used) {
    const item = items.find((candidate) => {
        const slotId = Number(candidate.slotId || 0);
        return slotIds.includes(slotId) && !used.has(candidate);
    });
    if (item) used.add(item);
    return item || null;
}

function itemStatRows(item) {
    const stats = item?.stats || {};
    return [
        [observerText('P. Atk'), stats.pAtk],
        [observerText('P. Atk var.'), stats.pAtkRnd],
        [observerText('M. Atk'), stats.mAtk],
        [observerText('Atk. Spd'), stats.atkSpd],
        [observerText('P. Def'), stats.pDef],
        [observerText('M. Def'), stats.mDef],
        [observerText('Critical'), stats.critical],
        [observerText('Accuracy'), stats.accuracy],
        [observerText('Evasion'), stats.evasion],
        [observerText('Shield rate'), stats.shieldRate],
        [observerText('Bonus MP'), stats.bonusMp],
        [observerText('MP consume'), stats.consumedMp]
    ].filter(([, value]) => Number(value || 0) !== 0);
}

function renderItemTooltip(item) {
    if (!item) return '';
    const stats = itemStatRows(item);
    const enchant = Number(item.enchant || 0);
    return `<div class="item-tooltip" role="tooltip">
        <strong>${text(item.name)}</strong>
        <span class="item-tooltip-meta">${text(observerText(item.slot))} · ${text(equipmentGrade(item.rank))}${enchant ? ` · +${number(enchant)}` : ''}</span>
        ${stats.length ? `<div class="item-tooltip-stats">${stats.map(([label, value]) => `<span><i>${text(label)}</i><b>${number(value)}</b></span>`).join('')}</div>` : `<span class="item-tooltip-empty">${observerText('No item-specific stats')}</span>`}
        ${item.price ? `<span class="item-tooltip-price">${observerText('Base price {0} Adena', number(item.price))}</span>` : ''}
    </div>`;
}

function renderPaperdollSlot(slot, item) {
    const edge = slot.edge ? ` edge-${slot.edge}` : '';
    if (!item) {
        return `<div class="paperdoll-slot paperdoll-slot-${text(slot.key)} is-empty${edge}" aria-label="${observerText('{0} empty', text(slot.label))}">
            <span class="paperdoll-slot-key">${text(slot.short)}</span>
            <span class="paperdoll-empty-mark">·</span>
        </div>`;
    }
    const itemId = Number(item.selfId);
    const href = Number.isSafeInteger(itemId) && itemId > 0
        ? Router.href({ name: 'knowledge-items', id: itemId })
        : null;
    const tag = href ? 'a' : 'div';
    const navigation = href ? ` href="${text(href)}"` : ' tabindex="0"';
    return `<${tag} class="paperdoll-slot paperdoll-slot-${text(slot.key)} has-item${edge}"${navigation} aria-label="${text(`${slot.label}: ${item.name}${href ? '. Open item details' : ''}`)}">
        <span class="paperdoll-slot-key">${text(slot.short)}</span>
        ${item.iconUrl ? `<img src="${text(item.iconUrl)}" alt="${text(item.name)}" loading="lazy" decoding="async">` : '<span class="paperdoll-missing-icon">?</span>'}
        ${Number(item.enchant || 0) ? `<b class="paperdoll-enchant">+${number(item.enchant)}</b>` : ''}
        ${renderItemTooltip(item)}
    </${tag}>`;
}

function renderEquipment(equipment, combat) {
    if (!equipment) return '';
    const items = equipment.equipped || [];
    const totals = equipment.totals || combat || {};
    const used = new Set();
    return `<section class="inspector-block">
        <div class="inspector-block-title"><h3>${observerText('Equipment')}</h3><span>${observerText('{0} items · hover for stats · click for details', items.length)}</span></div>
        <div class="paperdoll" aria-label="${observerText('Equipped items')}">
            <div class="paperdoll-center" aria-hidden="true"><span>${observerText('W')}</span><small>C4</small></div>
            ${PAPERDOLL_SLOTS.map((slot) => renderPaperdollSlot(slot, paperdollItem(items, slot.slotIds, used))).join('')}
        </div>
        <div class="combat-stats">
            ${statCell(observerText('P. Atk'), totals.pAtk)}
            ${statCell(observerText('M. Atk'), totals.mAtk)}
            ${statCell(observerText('P. Def'), totals.pDef)}
            ${statCell(observerText('M. Def'), totals.mDef)}
        </div>
    </section>`;
}

function equipmentGrade(value) {
    const grade = String(value || 'no-grade').trim().toLowerCase().replaceAll('_', '-');
    if (['none', 'no-grade', 'nograde', '0'].includes(grade)) return observerText('No grade');
    return observerText('{0} grade', grade.toUpperCase());
}

function renderBuild(build) {
    if (!build) return '';
    const gear = build.exampleGear?.length ? build.exampleGear.join(' · ') : `${build.armor || '—'} · ${build.weapon || '—'}`;
    const armor = readableBuildValue(build.armor, 'armor');
    const weapon = readableBuildValue(build.weapon, 'weapon');
    const grade = readableBuildValue(build.grade, 'grade');
    const playstyle = readableBuildValue(build.playstyle, 'playstyle');
    const priorities = (build.statPriority || []).map(readablePriority).join(' · ');
    return `<section class="inspector-block">
        <div class="inspector-block-title"><h3>${observerText('Build')}</h3><span>${text(grade || build.classFamily || '')}</span></div>
        <p class="build-line"><strong>${text(armor)}</strong> ${observerText('armor ·')} <strong>${text(weapon)}</strong> ${observerText('weapon')}</p>
        <p class="muted-copy">${text(playstyle === '—' ? gear : playstyle)}</p>
        ${priorities ? `<div class="priority-line"><span>${observerText('Priority')}</span><strong>${text(priorities)}</strong></div>` : ''}
    </section>`;
}

function renderAction(actor) {
    const decision = actor.decisions?.combat || actor.decisions?.hunt || actor.decisions?.role || actor.roleDecision;
    const plan = actor.plan;
    const target = readablePlace(actor.target?.name || actor.spot?.name, null);
    const secondary = actor.travel?.reason
        ? `${activityLabel(actor.travel.reason)} → ${readablePlace(actor.travel.townName, 'field')}`
        : plan?.next?.npcName
            ? observerText('{0} at {1}', plan.next.npcName, readablePlace(plan.next.spotId, observerText('next destination')))
            : target
                ? observerText('near {0}', target)
                : actor.blockers?.[0] ? activityLabel(actor.blockers[0]) : observerText('No active target');
    return `<div class="activity-callout">
        <span>${observerText('Doing now')}</span>
        <strong>${text(displayActivity(actor))}</strong>
        <p>${text(decision?.action ? readableToken(decision.action) : decisionReason(decision) || secondary)}</p>
    </div>`;
}

function readableDecisionValue(value) {
    if (value === null || value === undefined || value === '') return null;
    if (Array.isArray(value)) return value.map(readableDecisionValue).filter(Boolean).join(' · ') || null;
    if (typeof value !== 'object') return readableToken(value);
    const preferred = ['message', 'reason', 'label', 'action', 'route', 'target', 'spotId', 'code', 'type'];
    for (const key of preferred) {
        const readable = readableDecisionValue(value[key]);
        if (readable) return readable;
    }
    const parts = Object.entries(value)
        .map(([key, entry]) => {
            const readable = typeof entry === 'object' ? null : readableDecisionValue(entry);
            return readable ? `${UiLanguage.humanize(key)}: ${readable}` : null;
        })
        .filter(Boolean)
        .slice(0, 3);
    return parts.join(' · ') || null;
}

function decisionReason(decision) {
    if (!decision) return null;
    return readableDecisionValue(decision.reasons)
        || readableDecisionValue(decision.reason)
        || readableDecisionValue(decision.route)
        || (decision.targetNpcId ? `NPC ${decision.targetNpcId}` : null);
}

function renderSignals(actor) {
    const buffs = actor.buffs;
    const nearby = actor.nearby;
    const store = actor.trade?.store;
    const ambient = actor.ambient;
    if (!buffs && !nearby && !store && !ambient) return '';
    const buffText = buffs
        ? (buffs.needsRefresh ? observerText('Refresh needed') : observerText('{0} active', buffs.active?.length || 0))
        : null;
    const nearbyText = nearby
        ? observerText('{0} players · {1} bots · {2} mobs', nearby.realPlayers || 0, nearby.friendlyBots || 0, nearby.attackableNpcs || 0)
        : null;
    const tradeText = store ? observerText('{0} · {1} · {2} lines', activityLabel(store.type || 'store'), store.title || 'open', store.items || 0) : null;
    const moodText = ambient ? `${activityLabel(ambient.mood || 'neutral')} · ${activityLabel(ambient.intent || 'idle')}` : null;
    return `<section class="inspector-block compact-block">
        <div class="inspector-block-title"><h3>${observerText('Live context')}</h3><span>${observerText('current')}</span></div>
        <div class="signal-list">
            ${buffText ? `<div><span>${observerText('Buffs')}</span><strong>${text(buffText)}</strong></div>` : ''}
            ${nearbyText ? `<div><span>${observerText('Nearby')}</span><strong>${text(nearbyText)}</strong></div>` : ''}
            ${tradeText ? `<div><span>${observerText('Trade')}</span><strong>${text(tradeText)}</strong></div>` : ''}
            ${moodText ? `<div><span>${observerText('Ambient')}</span><strong>${text(moodText)}</strong></div>` : ''}
        </div>
    </section>`;
}

function renderSelectedCard() {
    const actor = selectedActor();
    els.selectedCard.hidden = Boolean(state.snapshot?.mammon?.npcs.length && !actor && !state.selectedRaidBossId && !state.clusterScope);
    if (!actor) {
        const raidBoss = raidBossItems().find((boss) => String(boss.id) === String(state.selectedRaidBossId));
        if (raidBoss) {
            els.selectedCard.innerHTML = `
                <span class="eyeline">${observerText('Selected raid boss')}</span>
                <strong>${text(raidBoss.name)}</strong>
                <p>${observerText('Lv {0} · {1} · {2}', number(raidBoss.level, '?'), text(raidBoss.location?.name, observerText('Unknown location')), text(raidBossStatusLabel(raidBoss.status)))}</p>
            `;
            return;
        }
        if (state.clusterScope) {
            els.selectedCard.innerHTML = `
                <span class="eyeline">${observerText('Opened cluster')}</span>
                <strong>${observerText('{0} actors · {1}', number(state.clusterScope.actorKeys.size), text(state.clusterScope.label))}</strong>
                <p>${observerText('Choose an actor from the scoped roster or open a smaller cluster.')}</p>
                <button class="selection-clear" type="button" data-clear-cluster>${observerText('All actors')}</button>
            `;
            return;
        }
        els.selectedCard.innerHTML = `<span class="eyeline">${observerText('Selection')}</span><strong>${observerText('No actor selected')}</strong><p>${observerText('Choose a point or cluster to inspect an actor.')}</p>`;
        return;
    }
    const activity = readablePlace(actor.target?.name || actor.spot?.name, null) || displayActivity(actor);
    els.selectedCard.innerHTML = `
        <span class="eyeline">${observerText('Selected {0}', text(phaseLabel(actor.phase || '')))}</span>
        <strong>${text(actor.isPk ? `PK ${actor.name}` : actor.name)}</strong>
        <p>${observerText('Lv {0} · {1} · {2}', number(actor.level, '?'), text(actorClassName(actor)), text(activity))}</p>
        ${state.clusterScope ? `<button class="selection-clear" type="button" data-clear-cluster>${observerText('All actors')}</button>` : ''}
    `;
}

function resetRelationships() {
    state.relationshipRequest?.abort();
    state.relationshipRequest = null;
    state.relationshipOwner = null;
    state.relationships = null;
    state.relationshipAt = 0;
    state.relationshipError = null;
    state.relationshipFilter = 'all';
    state.relationshipExpanded = false;
}

async function loadRelationships(force = false) {
    const selected = state.selectedId;
    if (!selected || selected.kind !== 'bot') { resetRelationships(); return; }
    if (document.hidden || (!force && (!state.live || state.clanOpen || state.rankingOpen || state.raidBossOpen))) return;
    const id = Number(selected.id);
    if (state.relationshipOwner !== id) { resetRelationships(); state.relationshipOwner = id; }
    if (state.relationshipRequest || (!force && Date.now() - state.relationshipAt < 10000)) return;
    const controller = new AbortController();
    state.relationshipRequest = controller;
    state.relationshipAt = Date.now();
    try {
        const response = await fetch(`/observer/api/bot/${id}/relationships`, { signal: controller.signal, cache: 'no-store' });
        if (!response.ok) throw Error(`HTTP ${response.status}`);
        const data = await response.json();
        if (state.relationshipRequest !== controller || Number(state.selectedId?.id) !== id || state.selectedId?.kind !== 'bot') return;
        state.relationships = data;
        state.relationshipError = null;
    } catch (error) {
        if (state.relationshipRequest === controller && error.name !== 'AbortError') state.relationshipError = error.message;
    } finally {
        if (state.relationshipRequest === controller) {
            state.relationshipRequest = null;
            renderRelationshipPanel();
        }
    }
}

function relationshipContent(actor) {
    const view = state.relationshipOwner === Number(actor.id) ? state.relationships : null;
    const error = state.relationshipOwner === Number(actor.id) && state.relationshipError;
    return `${error ? `<p class="detail-error">${observerText('Relationships could not refresh · {0}', text(error))} <button type="button" data-retry-relationships>${observerText('Retry')}</button></p>` : ''}
        ${view ? Relationships.render(view, { ownerName: actor.name, filter: state.relationshipFilter,
            expanded: state.relationshipExpanded, relative: formatRelative }) : `<p class="relationship-note">${error ? observerText('Relationship data unavailable.') : observerText('Loading relationships…')}</p>`}`;
}

function renderRelationshipPanel() {
    const panel = document.getElementById('relationshipContent'), actor = selectedActor();
    if (panel && actor && state.selectedId?.kind === 'bot') panel.innerHTML = relationshipContent(actor);
}

function renderRelationships(actor) {
    if (state.selectedId?.kind !== 'bot') return '';
    return `<section class="inspector-block relationship-section"><div class="inspector-block-title"><h3>${observerText('Relationships')}</h3><span>${observerText('Personal &amp; clan')}</span></div><div id="relationshipContent">${relationshipContent(actor)}</div></section>`;
}

function renderInspector() {
    const focusedTab = document.activeElement?.dataset?.profileTab;
    if (document.body.dataset.view === 'profile' && !state.snapshot) {
        els.selectedInspector.innerHTML = `<div class="inspector-empty"><strong>${observerText('Loading character')}</strong><p>${observerText('Connecting to the world…')}</p></div>`;
        return;
    }
    const actor = selectedActor();
    if (!actor && state.selectedId) {
        els.inspectorFreshness.textContent = state.detailLoading ? 'loading' : '';
        els.selectedInspector.innerHTML = state.detailError
            ? `<div class="inspector-empty"><strong>${observerText('Character unavailable')}</strong><p>${observerText('This character could not be loaded. Try again or return to the directory.')}</p><button class="app-button" type="button" data-retry-detail>${observerText('Try again')}</button><a class="app-button" href="/observer/characters" data-app-route>${observerText('Characters →')}</a></div>`
            : `<div class="inspector-empty"><span class="loading-orbit"></span><strong>${observerText('Loading character')}</strong><p>${observerText('Loading equipment and current activity.')}</p></div>`;
        return;
    }
    if (!actor) {
        els.inspectorFreshness.textContent = 'live';
        if (state.clusterScope) {
            const scoped = filteredActors();
            const counts = scoped.reduce((result, item) => {
                const phase = item.kind === 'player' ? 'players' : item.phase;
                result[phase] = (result[phase] || 0) + 1;
                return result;
            }, {});
            els.selectedInspector.innerHTML = `
                <div class="cluster-inspector">
                    <span class="empty-glyph">◎</span>
                    <strong>${observerText('{0} actors in this cluster', number(scoped.length))}</strong>
                    <p>${observerText('{0} · roster is scoped to this area.', text(state.clusterScope.label))}</p>
                    <div class="cluster-phase-counts">
                        ${['hot', 'warm', 'cold', 'players'].filter((phase) => counts[phase]).map((phase) => `<span><i class="legend-dot ${phase === 'players' ? 'player' : phase}"></i>${phaseLabel(phase)} <strong>${number(counts[phase])}</strong></span>`).join('')}
                    </div>
                    <button class="selection-clear" type="button" data-clear-cluster>${observerText('Show all actors')}</button>
                </div>
            `;
            return;
        }
        els.selectedInspector.innerHTML = `<div class="inspector-empty"><span class="empty-glyph">◎</span><strong>${observerText('Nothing selected')}</strong><p>${observerText('Select a character to see their equipment, party and current activity.')}</p></div>`;
        return;
    }

    if (state.detailLoading && !state.detail) {
        els.inspectorFreshness.textContent = 'loading';
        els.selectedInspector.innerHTML = `<div class="inspector-empty"><span class="loading-orbit"></span><strong>${observerText('Loading character')}</strong><p>${observerText('Loading equipment and current activity.')}</p></div>`;
        return;
    }

    if (state.detailError && !state.detail) {
        els.inspectorFreshness.textContent = 'error';
        els.selectedInspector.innerHTML = `<div class="inspector-empty detail-failure">
            <span class="empty-glyph">!</span>
            <strong>${observerText('Character unavailable')}</strong>
            <p>${observerText('Please try again in a moment.')}</p>
            <button class="selection-clear" type="button" data-retry-detail>${observerText('Retry')}</button>
        </div>`;
        return;
    }

    if (document.body.dataset.view === 'profile') document.title = observerText('{0} · World Observer', actor.name);
    const build = actor.build;
    const family = actorClassName(actor);
    const location = actor.loc ? `${Math.round(actor.loc.locX)}, ${Math.round(actor.loc.locY)}, ${Math.round(actor.loc.locZ || 0)}` : observerText('Unknown');
    const party = partyLeaderLink(actor);
    const clan = actorClanLink(actor);
    const freshness = actor.updatedAt ? formatRelative(actor.updatedAt) : 'live';
    els.inspectorFreshness.textContent = state.detailError ? 'stale' : freshness;
    const detailWarning = state.detailError ? `<div class="detail-error">
        <span>${observerText('Refresh failed · {0}', text(state.detailError))}</span>
        <button class="selection-clear" type="button" data-retry-detail>${observerText('Retry')}</button>
    </div>` : '';
    els.selectedInspector.innerHTML = `
        ${detailWarning}
        ${document.body.dataset.view === 'profile' ? `<div class="profile-toolbar"><a class="app-button" href="/observer/characters" data-app-route>${observerText('← Characters')}</a><button class="app-button" type="button" data-profile-map>${observerText('Show on map ↗')}</button></div>` : ''}
        <div class="inspector-hero">
            <div class="inspector-avatar" style="--avatar-color:${phaseColor(actor)}">${text(String(actor.name || '?').slice(0, 1).toUpperCase())}</div>
            <div class="inspector-name"><strong>${text(actor.isPk ? `PK ${actor.name}` : actor.name)}</strong><span>${observerText('Lv {0} · {1} · {2}', number(actor.level, '?'), text(family), text(roleLabel(actor.role || '—')))}</span></div>
            <span class="phase-badge ${text(actor.phase || 'cold')}">${text(displayActivity(actor))}</span>
        </div>
        ${document.body.dataset.view === 'profile' ? `<div class="profile-tabs" role="tablist" aria-label="${observerText('Profile sections')}">${['overview', 'economy', 'equipment', 'inventory', 'warehouse', 'skills', 'pvp', 'board', 'relationships', 'progress'].filter((tab) => !['relationships', 'economy'].includes(tab) || state.selectedId?.kind === 'bot').map((tab) => `<button type="button" role="tab" id="profile-tab-${tab}" aria-controls="profile-panel-${tab}" aria-selected="${state.profileTab === tab}" data-profile-tab="${tab}">${tab === 'pvp' ? 'PvP' : tab[0].toUpperCase() + tab.slice(1)}</button>`).join('')}</div>` : `<a class="app-button profile-quick-link" href="${Router.href({ name: 'actor', kind: state.selectedId.kind, id: state.selectedId.id })}" data-app-route>${observerText('Open profile ↗')}</a>`}
        <div data-profile-panel="overview" id="profile-panel-overview" role="tabpanel" aria-labelledby="profile-tab-overview">
        <div class="inspector-vitals">
            ${vitalBar('HP', actor.vitals, '#63d37b')}
            ${vitalBar('MP', actor.vitals, '#57c7e8')}
        </div>
        ${renderAction(actor)}
        <div class="detail-grid">
            <div><span>${observerText('Activity')}</span><strong>${text(activityLabel(actor.mode))}</strong></div>
            <div><span>${observerText('Race')}</span><strong>${text(Leaderboards.raceName(actor))}</strong></div>
            <div><span>${observerText('Region')}</span><strong>${text(readablePlace(actor.region || actor.home?.region))}</strong></div>
            <div><span>${observerText('Clan')}</span><strong>${clan}</strong></div>
            <div><span>${observerText('Party')}</span><strong>${party}</strong></div>
            ${actor.area?.mapLayer === 'dungeon' ? `<div><span>${observerText('Dungeon')}</span><strong><a class="inspector-link" href="/observer/dungeons/${text(actor.area.id)}" data-app-route>${text(actor.area.name)}</a></strong></div>` : ''}
        </div>
        ${renderSignals(actor)}
        ${renderBuild(build)}
        </div>
        <div data-profile-panel="equipment" id="profile-panel-equipment" role="tabpanel" aria-labelledby="profile-tab-equipment">${actor.equipment || actor.combat ? renderEquipment(actor.equipment, actor.combat) : `<p class="muted-copy">${observerText('Equipment information is unavailable.')}</p>`}</div>
        ${actor.economy ? `<div data-profile-panel="economy" id="profile-panel-economy" role="tabpanel" aria-labelledby="profile-tab-economy">${ProfileData.renderEconomy(actor.economy, { spot: actor.spot })}</div>` : ''}
        ${['inventory', 'warehouse', 'skills', 'pvp', 'board'].map(section => {
            const entry = state.profileCollections[section] || {};
            return `<div data-profile-panel="${section}" id="profile-panel-${section}" role="tabpanel" aria-labelledby="profile-tab-${section}">${ProfileData.renderCollection(section, entry.data, { ...entry, ownerName: actor.name })}</div>`;
        }).join('')}
        <div data-profile-panel="relationships" id="profile-panel-relationships" role="tabpanel" aria-labelledby="profile-tab-relationships">${renderRelationships(actor)}</div>
        <div data-profile-panel="progress" id="profile-panel-progress" role="tabpanel" aria-labelledby="profile-tab-progress">${renderProgress(actor)}</div>
    `;
    updateProfileTabs();
    if (focusedTab) els.selectedInspector.querySelector(`[data-profile-tab="${focusedTab}"]`)?.focus({ preventScroll: true });
}

function renderSelected() {
    mapControls?.syncSelection();
    renderSelectedCard();
    renderInspector();
}

function renderSnapshot() {
    const snap = state.snapshot;
    if (!snap) return;

    const population = snap.population || {};
    const { active, services } = populationDisplayCounts(population);
    els.serverLine.textContent = observerText('{0} bots in the world · {1} active · {2} services', number(population.total || snap.bots.length), number(active), number(services));
    setSvgViewBox();
    renderTiles();
    renderGrid();
    renderLabels();
    renderClassFilter();
    renderFilterCounts();
    renderPoints();
    renderPopulation();
    renderMarket();
    renderRaidBosses();
    renderRoster();
    renderSelected();
    renderMapDestinations();
    playerPages?.render();
}

function renderActorUpdates({ mapChanged = true } = {}) {
    playerPages?.render();
    if (!state.snapshot) return;
    renderFilterCounts();
    mapControls?.updateFollow();
    if (mapChanged) {
        setSvgViewBox();
        renderPoints();
    }
    renderPopulation();
    renderRoster();
    renderSelected();
}

function resetProfileCollections() {
    state.profileCollectionRequest?.abort();
    state.profileCollectionRequest = null;
    state.profileCollections = {};
}

async function loadProfileCollection({ force = false, offset = null } = {}) {
    const selected = state.selectedId, section = state.profileTab;
    if (!selected || document.body.dataset.view !== 'profile' || !['inventory', 'warehouse', 'skills', 'pvp', 'board'].includes(section)) return;
    if (document.hidden || (!force && !state.live)) return;
    const entry = state.profileCollections[section] ||= { at: 0, data: null, error: null, loading: false };
    const ttl = ['skills', 'warehouse'].includes(section) ? 30000 : 10000;
    if (!force && (entry.loading || Date.now() - entry.at < ttl)) return;
    state.profileCollectionRequest?.abort();
    const request = new AbortController();
    state.profileCollectionRequest = request;
    entry.request = request;
    entry.loading = true;
    entry.at = Date.now();
    try {
        const page = offset ?? entry.data?.offset ?? 0;
        const response = await fetch(`/observer/api/actor/${selected.kind}/${Number(selected.id)}/${section}?offset=${page}&limit=100`, { signal: request.signal, cache: 'no-store' });
        if (!response.ok) throw Error(`HTTP ${response.status}`);
        const data = await response.json();
        if (state.profileCollectionRequest !== request || Number(state.selectedId?.id) !== Number(selected.id) || state.selectedId?.kind !== selected.kind) return;
        entry.data = data;
        entry.error = null;
    } catch (error) {
        if (entry.request === request) {
            if (error.name === 'AbortError') entry.at = 0;
            else entry.error = error.message;
        }
    } finally {
        if (entry.request === request) {
            entry.loading = false;
            entry.request = null;
        }
        if (state.profileCollectionRequest === request) {
            state.profileCollectionRequest = null;
            renderInspector();
        }
    }
}

async function loadActorDetail(id, kind = state.selectedId?.kind || 'bot', showLoading = true) {
    if (!id || state.detailLoading) return;
    const requestId = ++state.detailRequest;
    state.detailLoading = showLoading;
    state.detailError = null;
    if (showLoading) renderSelected();
    try {
        let response = await fetch(`/observer/api/actor/${encodeURIComponent(kind)}/${encodeURIComponent(id)}`, { cache: 'no-store' });
        // Keep bot inspection usable during a rolling server/UI restart where
        // the new static assets may be served before the process exposes the
        // unified actor endpoint.
        if (response.status === 404 && kind === 'bot') {
            response = await fetch(`/observer/api/bot/${encodeURIComponent(id)}`, { cache: 'no-store' });
        }
        if (!response.ok) throw new Error(`HTTP ${response.status}`);
        const detail = await response.json();
        if (requestId !== state.detailRequest || String(state.selectedId?.id) !== String(id) || state.selectedId?.kind !== kind) return;
        state.detail = detail;
    } catch (error) {
        if (requestId === state.detailRequest) state.detailError = error.message;
    } finally {
        if (requestId === state.detailRequest) {
            state.detailLoading = false;
            renderSelected();
        }
    }
}

function selectActor(id, kind = 'bot', focus = false, updateRoute = true) {
    resetProfileCollections();
    resetRelationships();
    const actorKind = ActorFilters.actorKind(id, kind, state.snapshot);
    state.selectedRaidBossId = null;
    state.selectedId = { id, kind: actorKind };
    state.detail = null;
    state.detailError = null;
    state.detailLoading = false;
    state.profileTab = 'overview';
    if (focus) {
        const actor = actorById(id, actorKind);
        const loc = actor ? mapLocation(actor) : null;
        if (loc && isSurfaceActor(actor)) {
            const viewport = state.viewport || { x: 0, y: 0, width: mapMeta().width, height: mapMeta().height };
            const point = worldToMap(loc);
            applyViewport({
                x: point.x - viewport.width * 0.5,
                y: point.y - viewport.height * 0.5,
                width: viewport.width,
                height: viewport.height
            });
        }
    }
    renderPoints();
    renderRoster();
    renderSelected();
    loadActorDetail(id, actorKind);
    loadRelationships(true);
    if (updateRoute) commitRoute({ name: 'actor', kind: actorKind, id });
}

function focusCluster(cluster) {
    state.selectedRaidBossId = null;
    if (cluster.size === 1) {
        selectActor(cluster.members[0].actor.id, cluster.members[0].actor.kind);
        return;
    }
    state.clusterScope = {
        actorKeys: new Set(cluster.members.map(({ actor }) => actorKey(actor))),
        label: clusterLocation(cluster)
    };
    resetProfileCollections();
    state.selectedId = null;
    state.detail = null;
    state.detailLoading = false;
    state.detailRequest += 1;
    commitRoute({ name: 'world' });

    focusMapPoints(cluster.members.map(({ point }) => point));
    renderRoster();
    renderSelected();
}

function clusterLocation(cluster) {
    const labels = cluster.members
        .map(({ actor }) => actor.area?.name || actor.region || actor.home?.region || actor.spot?.name)
        .filter((label) => label && !/^-?\d+_-?\d+$/.test(label));
    if (!labels.length) return observerText('this area');
    const counts = labels.reduce((result, label) => result.set(label, (result.get(label) || 0) + 1), new Map());
    return [...counts.entries()].sort((a, b) => b[1] - a[1])[0][0];
}

function clearClusterScope(resetViewport = false) {
    state.clusterScope = null;
    if (resetViewport) {
        state.fit = true;
        els.fitButton.classList.add('is-live');
        setSvgViewBox();
        renderLabels();
    }
    renderPoints();
    renderRoster();
    renderSelected();
}

function applyWorldChanges(data) {
    if (!state.snapshot) return false;
    const mapChanged = Boolean(data.reset || data.mammon || data.removals?.length || data.upserts?.some((next) => {
        const kind = next.kind || 'bot';
        const previous = actorById(next.id, kind);
        return !previous || mapActorSignature(asMapActor(previous, kind)) !== mapActorSignature(next);
    }));
    const applied = WorldState.applyChanges(state.snapshot, data, Date.now());
    state.worldRevision = applied.revision;
    state.snapshot = applied.snapshot;
    const selected = state.selectedId;
    return {
        mapChanged,
        selectedChanged: !!selected && (data.reset || applied.changedKeys.has(`${selected.kind}:${Number(selected.id)}`))
    };
}

async function loadWorldStatus(force = false) {
    if (!state.snapshot || state.worldStatusLoading) return;
    if (!force && Date.now() - state.worldStatusAt < 30000) return;
    state.worldStatusLoading = true;
    try {
        const response = await fetch('/observer/api/world/status', { cache: 'no-store' });
        if (!response.ok) throw new Error(`HTTP ${response.status}`);
        const status = await response.json();
        if (worldEpochChanged(status.epoch)) {
            restartWorldBootstrap(status.epoch);
            return;
        }
        state.worldEpoch = status.epoch || state.worldEpoch;
        state.worldStatusAt = Date.now();
        state.snapshot = { ...state.snapshot, ...status };
        const population = state.snapshot.population || {};
        const { active, services } = populationDisplayCounts(population);
        els.serverLine.textContent = observerText('{0} bots in the world · {1} active · {2} services', number(population.total || state.snapshot.bots.length), number(active), number(services));
        renderFilterCounts();
        renderPopulation();
        renderMarket();
        renderRaidBosses();
        playerPages?.render();
        if (state.phase === 'raidbosses' || state.selectedRaidBossId) {
            renderRaidBossPoints();
            renderRoster();
            renderSelected();
        }
    } catch (error) {
        els.serverLine.textContent = observerText('The world could not refresh. Reconnecting…');
        window.WorldObserverShell?.connection(false);
    } finally {
        state.worldStatusLoading = false;
    }
}

async function refresh() {
    if (!state.live || document.hidden || state.refreshing) return;
    loadRelationships();
    loadProfileCollection();
    state.refreshing = true;
    try {
        if (!state.snapshot) {
            const response = await fetch('/observer/api/world/bootstrap', { cache: 'no-store' });
            if (!response.ok) throw new Error(`HTTP ${response.status}`);
            const bootstrap = WorldState.decodeBootstrap(await response.json());
            state.worldEpoch = bootstrap.epoch || null;
            state.worldRevision = Number(bootstrap.revision || 0);
            state.worldStatusAt = Date.now();
            state.snapshot = bootstrap;
            reconcileSelectedActor();
            renderSnapshot();
            loadClanDirectory();
            window.WorldObserverShell?.connection(true);
            if (state.pendingRoute) applyRoute(state.pendingRoute);
            return;
        }
        const mammon = encodeURIComponent(state.snapshot.mammon?.revision || '');
        const response = await fetch(`/observer/api/world/changes?since=${encodeURIComponent(state.worldRevision)}&mammon=${mammon}`, { cache: 'no-store' });
        if (response.status === 204) {
            window.WorldObserverShell?.connection(true);
            const epoch = response.headers.get('X-Observer-Epoch');
            if (worldEpochChanged(epoch)) {
                restartWorldBootstrap(epoch);
                return;
            }
            state.worldEpoch = epoch || state.worldEpoch;
            // Clan progress can change while the spatial world has no delta.
            loadClanDirectory();
            loadWorldStatus();
            return;
        }
        if (!response.ok) throw new Error(`HTTP ${response.status}`);
        window.WorldObserverShell?.connection(true);
        const changes = await response.json();
        if (worldEpochChanged(changes.epoch)) {
            restartWorldBootstrap(changes.epoch);
            return;
        }
        state.worldEpoch = changes.epoch || state.worldEpoch;
        const changed = applyWorldChanges(changes);
        if (changes.mammon) renderMapDestinations();
        reconcileSelectedActor();
        renderActorUpdates({ mapChanged: changed.mapChanged });
        if (changed.selectedChanged && state.selectedId && !state.detailLoading) {
            loadActorDetail(state.selectedId.id, state.selectedId.kind, false);
        }
        if (state.rankingOpen) renderRankings();
        loadClanDirectory();
        loadWorldStatus();
    } catch (error) {
        els.serverLine.textContent = observerText('The world could not refresh. Reconnecting…');
        window.WorldObserverShell?.connection(false);
    } finally {
        state.refreshing = false;
    }
}

els.openRankings?.addEventListener('click', openRankings);
els.closeRankings?.addEventListener('click', closeRankings);
els.openRaidBosses?.addEventListener('click', openRaidBosses);
els.closeRaidBosses?.addEventListener('click', closeRaidBosses);
els.openClans?.addEventListener('click', () => openClans());
els.closeClans?.addEventListener('click', closeClans);

els.rankingsModal?.addEventListener('click', (event) => {
    const actor = event.target.closest('[data-ranking-id]');
    if (actor) {
        const route = { name: 'actor', kind: actor.dataset.rankingKind, id: Number(actor.dataset.rankingId) };
        commitRoute(route);
        applyRoute(route);
        return;
    }
    if (event.target === els.rankingsModal) closeRankings();
});

els.raidBossesModal?.addEventListener('click', (event) => {
    const mapButton = event.target.closest('[data-raid-boss-map-id]');
    if (mapButton) {
        focusRaidBoss(mapButton.dataset.raidBossMapId);
        return;
    }
    if (event.target === els.raidBossesModal) closeRaidBosses();
});

els.clansModal?.addEventListener('click', (event) => {
    const warClan = event.target.closest('[data-war-clan-id]');
    if (warClan) { event.preventDefault(); loadClanDetail(warClan.dataset.warClanId); return; }
    if (event.target.closest('[data-clan-manager-close]')) { closeClanManager(); return; }
    const managerTab = event.target.closest('[data-clan-manager-tab]');
    if (managerTab) {
        state.clanManagerTab = managerTab.dataset.clanManagerTab;
        renderClanManager();
        els.clanManagerContent.querySelector(`[data-clan-manager-tab="${state.clanManagerTab}"]`)?.focus();
        return;
    }
    const mapLink = event.target.closest('[data-clan-map-id]');
    if (mapLink) {
        event.preventDefault();
        showClanOnMap(mapLink.dataset.clanMapId, mapLink.dataset.clanMapName);
        return;
    }
    const manage = event.target.closest('[data-clan-manage]');
    if (manage) {
        if (state.clanOrderSaving) return;
        state.clanManagerOpen = !state.clanManagerOpen;
        state.clanCrestMessage = null;
        state.clanOrderMessage = null;
        renderClanDetail();
        return;
    }
    if (state.clanOrderSaving && event.target.closest('.clan-order-control')) return;
    if (event.target.closest('[data-clan-order-confirm-replace]')) {
        clanOrderDraft().replaceConfirmed = true;
        createClanOrder();
        return;
    }
    if (event.target.closest('[data-clan-order-confirm-cancel]')) { transitionClanOrder('cancel', { confirmed: true }); return; }
    if (event.target.closest('[data-clan-order-keep]')) { resetClanOrderDraft(); renderClanDetail(); return; }
    const editorMode = event.target.closest('[data-clan-order-editor]');
    if (editorMode) { startClanOrderEditor(editorMode.dataset.clanOrderEditor); return; }
    if (event.target.closest('[data-clan-order-discard]')) { resetClanOrderDraft(); renderClanDetail(); return; }
    if (event.target.closest('[data-clan-order-reload]')) {
        const clanId = state.clanDetail?.clan?.id;
        resetClanOrderDraft();
        loadClanDetail(clanId, { updateRoute: false }).then(() => {
            if (Number(state.selectedClanId) === Number(clanId)) startClanOrderEditor('edit');
        });
        return;
    }
    const roster = event.target.closest('[data-clan-order-roster]');
    if (roster) {
        const expanded = els.clansModal.querySelector('[data-clan-order-roster]')?.closest('details')?.open;
        clanOrderDraft().memberIds = roster.dataset.clanOrderRoster === 'all'
            ? (state.clanDetail?.members || []).filter((member) => member.kind === 'bot').map((member) => Number(member.id)) : [];
        renderClanDetail();
        loadClanCraftPreview();
        if (expanded) els.clansModal.querySelector('[data-clan-order-roster]')?.closest('details')?.setAttribute('open', '');
        return;
    }
    const item = event.target.closest('[data-clan-order-item]');
    if (item) {
        const selected = state.clanOrderItems.find((entry) => Number(entry.id) === Number(item.dataset.clanOrderItem));
        if (selected) {
            const draft = clanOrderDraft();
            draft.item = selected;
            draft.query = selected.name;
            if (draft.maxUnitPrice === '' && Number(selected.price) > 0) draft.maxUnitPrice = Number(selected.price) * 2;
            state.clanOrderSearchRequest += 1;
            state.clanOrderItems = [];
            state.clanOrderSearchLoading = false;
            state.clanOrderSearchError = null;
            state.clanOrderMessage = null;
            renderClanDetail();
            loadClanCraftPreview();
        }
        return;
    }
    const strategy = event.target.closest('[data-clan-order-strategy]');
    if (strategy) {
        clanOrderDraft().strategy = strategy.dataset.clanOrderStrategy || 'auto';
        loadClanCraftPreview();
        state.clanOrderMessage = null;
        renderClanDetail();
        return;
    }
    if (event.target.closest('[data-create-clan-order]')) return;
    const transition = event.target.closest('[data-clan-order-transition]');
    if (transition) {
        transitionClanOrder(transition.dataset.clanOrderTransition);
        return;
    }
    const initial = event.target.closest('[data-clan-crest-initial]');
    if (initial) {
        const input = initial.form.elements.monogram;
        input.value = initial.dataset.clanCrestInitial;
        input.dispatchEvent(new Event('input', { bubbles: true }));
        input.focus();
        return;
    }
    const candidate = event.target.closest('[data-clan-crest-candidate]');
    if (candidate) {
        selectGeneratedClanCrest(Number(candidate.dataset.clanCrestCandidate));
        return;
    }
    const fit = event.target.closest('[data-crest-fit]');
    if (fit) {
        state.clanCrestFit = fit.dataset.crestFit === 'contain' ? 'contain' : 'cover';
        if (state.clanCrestSource) buildClanCrestDraft(state.clanCrestSource, state.clanCrestDraft?.fileName || observerText('Image'));
        renderClanDetail();
        return;
    }
    if (event.target.closest('[data-save-clan-crest]')) {
        saveClanCrest();
        return;
    }
    if (event.target.closest('[data-remove-clan-crest]')) {
        removeClanCrest();
        return;
    }
    const member = event.target.closest('[data-clan-member-id]');
    if (member) {
        closeClanManager();
        const route = { name: 'actor', kind: member.dataset.clanMemberKind || 'bot', id: Number(member.dataset.clanMemberId) };
        commitRoute(route);
        applyRoute(route);
        return;
    }
    const clan = event.target.closest('[data-clan-id]');
    if (clan) {
        loadClanDetail(clan.dataset.clanId);
        return;
    }
    if (event.target === els.clansModal) closeClans();
});

els.clansModal?.addEventListener('submit', (event) => {
    if (event.target.matches('[data-clan-crest-generation]')) {
        event.preventDefault();
        const { prompt, monogram, monogramColor } = event.target.elements;
        generateClanCrests(prompt.value, monogram.value, monogramColor?.value);
        return;
    }
    if (!event.target.matches('[data-clan-order-form]')) return;
    event.preventDefault();
    createClanOrder();
});

els.clansModal?.addEventListener('change', (event) => {
    const input = event.target.closest('[data-clan-crest-file]');
    if (input) loadClanCrestFile(input.files?.[0]);
    const member = event.target.closest('[data-clan-order-member]');
    if (member) {
        state.clanOrderDraft.memberIds = [...els.clansModal.querySelectorAll('[data-clan-order-member]:checked')]
            .map((entry) => Number(entry.dataset.clanOrderMember))
            .filter(Boolean);
        state.clanOrderMessage = null;
        loadClanCraftPreview();
        const selected = state.clanOrderDraft.memberIds.length;
        const minimum = ['market', 'craft'].includes(state.clanOrderDraft.strategy) ? 1 : 3;
        const submit = els.clansModal.querySelector('[data-create-clan-order]');
        if (submit) submit.disabled = !state.clanOrderDraft.item || selected < minimum || state.clanOrderSaving;
        const summary = member.closest('details')?.querySelector('summary span');
        if (summary) summary.textContent = observerText('{0} selected', selected);
        const status = els.clansModal.querySelector('.clan-order-submit span');
        if (status) { status.textContent = selected < minimum ? observerText('Select at least {0} bot executors', minimum) : observerText('Ready to save'); status.classList.toggle('is-error', selected < minimum); }
    }
});

els.clansModal?.addEventListener('focusout', () => {
    requestAnimationFrame(() => {
        if (!state.clanDetailDeferredRender || state.clanOrderDraft) return;
        if (els.clansModal?.querySelector('.clan-order-editor:focus-within, .clan-crest-generation:focus-within')) return;
        renderClanDetail();
    });
});

els.clansModal?.addEventListener('input', (event) => {
    if (event.target.id === 'clanCrestPrompt') {
        state.clanCrestGeneration.prompt = event.target.value;
        return;
    }
    if (event.target.matches('[data-clan-crest-generation] :is([name="monogram"], [name="monogramColor"])')) {
        const generation = state.clanCrestGeneration;
        const form = event.target.form;
        generation.monogram = form.elements.monogram.value;
        generation.monogramColor = form.elements.monogramColor?.value;
        const submit = form.querySelector('[type="submit"]');
        if (form.elements.monogramColor) form.elements.monogramColor.disabled = submit.disabled || !generation.monogram;
        submit.textContent = clanCrestGenerationAction(generation);
        return;
    }
    if (state.clanOrderDraft) state.clanOrderDraft.replaceConfirmed = false;
    const search = event.target.closest('[data-clan-order-search]');
    if (search) {
        const draft = clanOrderDraft();
        draft.query = search.value;
        if (draft.item && draft.item.name !== search.value) {
            draft.item = null;
            state.clanOrderItems = [];
            state.clanOrderSearchError = null;
            els.clansModal?.querySelector('.clan-order-selected')?.remove();
            const submit = els.clansModal?.querySelector('[data-create-clan-order]');
            if (submit) submit.disabled = true;
            const status = els.clansModal?.querySelector('.clan-order-submit span');
            if (status) status.textContent = observerText('Select an item to continue');
            renderClanOrderSearchResults();
        }
        window.clearTimeout(state.clanOrderSearchTimer);
        state.clanOrderSearchTimer = window.setTimeout(() => searchClanOrderItems(draft.query, { showLoading: false }), 180);
        return;
    }
    const amount = event.target.closest('[data-clan-order-amount]');
    if (amount) {
        clanOrderDraft().amount = amount.value;
        window.clearTimeout(state.clanCraftPreviewTimer);
        state.clanCraftPreviewTimer = window.setTimeout(loadClanCraftPreview, 200);
    }
    const price = event.target.closest('[data-clan-order-price]');
    if (price) clanOrderDraft().maxUnitPrice = price.value;
    const budget = event.target.closest('[data-clan-order-budget]');
    if (budget) clanOrderDraft().budget = budget.value;
});

els.clanManagerDialog?.addEventListener('cancel', event => {
    event.preventDefault();
    closeClanManager();
});

els.clansModal?.addEventListener('dragover', (event) => {
    const dropzone = event.target.closest('[data-clan-crest-dropzone]');
    if (!dropzone) return;
    event.preventDefault();
    dropzone.classList.add('is-dragging');
});

els.clansModal?.addEventListener('dragleave', (event) => {
    event.target.closest('[data-clan-crest-dropzone]')?.classList.remove('is-dragging');
});

els.clansModal?.addEventListener('drop', (event) => {
    const dropzone = event.target.closest('[data-clan-crest-dropzone]');
    if (!dropzone) return;
    event.preventDefault();
    dropzone.classList.remove('is-dragging');
    loadClanCrestFile(event.dataTransfer?.files?.[0]);
});

els.clanSortTabs?.addEventListener('click', (event) => {
    const tab = event.target.closest('[data-clan-sort]');
    if (!tab) return;
    state.clanSort = tab.dataset.clanSort || 'level';
    els.clanSortTabs.querySelectorAll('[data-clan-sort]').forEach((item) => {
        const active = item === tab;
        item.classList.toggle('is-active', active);
        item.setAttribute('aria-pressed', String(active));
    });
    renderClans();
});

els.clanSearch?.addEventListener('input', (event) => {
    state.clanSearch = String(event.target.value || '').trim().toLowerCase();
    if (els.clanList) els.clanList.scrollTop = 0;
    renderClans();
});

els.raidBossFilters?.addEventListener('click', (event) => {
    const filter = event.target.closest('[data-raid-filter]');
    if (!filter) return;
    state.raidBossFilter = filter.dataset.raidFilter || 'all';
    els.raidBossFilters.querySelectorAll('[data-raid-filter]').forEach((item) => {
        const active = item === filter;
        item.classList.toggle('is-active', active);
        item.setAttribute('aria-pressed', String(active));
    });
    els.raidBossList.scrollTop = 0;
    renderRaidBosses();
});

els.raidBossSearch?.addEventListener('input', (event) => {
    state.raidBossSearch = String(event.target.value || '').trim().toLowerCase();
    els.raidBossList.scrollTop = 0;
    renderRaidBosses();
});

[els.raidBossMinLevel, els.raidBossMaxLevel].forEach((input) => {
    input?.addEventListener('input', () => {
        els.raidBossList.scrollTop = 0;
        renderRaidBosses();
    });
});

els.rankingTabs?.addEventListener('click', (event) => {
    const tab = event.target.closest('[data-ranking-metric]');
    if (!tab) return;
    state.rankingMetric = tab.dataset.rankingMetric;
    els.rankingTabs.querySelectorAll('[data-ranking-metric]').forEach((item) => {
        const active = item === tab;
        item.classList.toggle('is-active', active);
        item.setAttribute('aria-pressed', String(active));
    });
    els.rankingList.scrollTop = 0;
    renderRankings();
});

els.rankingRace?.addEventListener('change', (event) => {
    state.rankingRaceKey = String(event.target.value || 'all');
    state.rankingClassKey = 'all';
    els.rankingList.scrollTop = 0;
    renderRankings();
});

els.rankingClass?.addEventListener('change', (event) => {
    state.rankingClassKey = String(event.target.value || 'all');
    els.rankingList.scrollTop = 0;
    renderRankings();
});

els.liveToggle.addEventListener('click', () => {
    state.live = !state.live;
    els.liveToggle.classList.toggle('is-live', state.live);
    els.liveToggle.title = state.live ? observerText('Pause live refresh') : observerText('Resume live refresh');
    els.liveLabel.textContent = state.live ? observerText('Live') : observerText('Paused');
    els.liveToggle.setAttribute('aria-label', els.liveToggle.title);
    if (state.live) refresh();
});

els.fitButton.addEventListener('click', () => {
    state.clusterScope = null;
    state.fit = true;
    els.fitButton.classList.add('is-live');
    setSvgViewBox();
    renderLabels();
    renderPoints();
    renderRoster();
    renderSelected();
});

function zoomMap(factor) {
    const viewport = state.viewport || { x: 0, y: 0, width: mapMeta().width, height: mapMeta().height };
    const width = viewport.width * factor;
    const height = viewport.height * factor;
    applyViewport({
        x: viewport.x + (viewport.width - width) / 2,
        y: viewport.y + (viewport.height - height) / 2,
        width,
        height
    });
}

els.zoomInButton?.addEventListener('click', () => zoomMap(0.7));
els.zoomOutButton?.addEventListener('click', () => zoomMap(1.3));

document.addEventListener('click', (event) => {
    const relationship = event.target.closest('[data-relationship-id]');
    if (relationship) {
        if (event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
        event.preventDefault();
        selectActor(relationship.dataset.relationshipId, relationship.dataset.relationshipKind, true);
        return;
    }
    const relationshipFilter = event.target.closest('[data-relationship-filter]');
    if (relationshipFilter) {
        state.relationshipFilter = relationshipFilter.dataset.relationshipFilter;
        state.relationshipExpanded = false;
        renderRelationshipPanel(); return;
    }
    if (event.target.closest('[data-relationship-expand]')) {
        state.relationshipExpanded = !state.relationshipExpanded;
        renderRelationshipPanel(); return;
    }
    if (event.target.closest('[data-retry-relationships]')) { loadRelationships(true); return; }
    if (event.target.closest('[data-profile-retry]')) { loadProfileCollection({ force: true }); return; }
    const profilePage = event.target.closest('[data-profile-page]');
    if (profilePage) { loadProfileCollection({ force: true, offset: Number(profilePage.dataset.profilePage) }); return; }
    const profileTab = event.target.closest('[data-profile-tab]');
    if (profileTab) { state.profileTab = profileTab.dataset.profileTab; updateProfileTabs({ forceCollection: !state.live }); return; }
    if (event.target.closest('[data-profile-map]')) {
        const selected = state.selectedId;
        setApplicationView({ name: 'world' });
        commitRoute({ name: 'world' });
        if (selected) focusSelectedCharacter();
        return;
    }
    const appLink = event.target.closest('[data-app-route]');
    if (appLink) {
        if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
        event.preventDefault();
        const route = Router.parse(appLink.getAttribute('href'));
        commitRoute(route); applyRoute(route); return;
    }
    const worldLink = event.target.closest('[data-spa-route="world"]');
    if (worldLink) {
        event.preventDefault();
        commitRoute({ name: 'world' });
        applyRoute({ name: 'world' });
        return;
    }
    const clanLink = event.target.closest('[data-actor-clan-id]');
    if (clanLink) {
        event.preventDefault();
        openClans(clanLink.dataset.actorClanId);
        return;
    }
    const leaderLink = event.target.closest('[data-party-leader-id]');
    if (leaderLink) {
        event.preventDefault();
        selectActor(leaderLink.dataset.partyLeaderId, leaderLink.dataset.partyLeaderKind || 'bot', true);
        return;
    }
    if (event.target.closest('[data-retry-detail]')) {
        if (state.selectedId) loadActorDetail(state.selectedId.id, state.selectedId.kind);
        return;
    }
    if (!event.target.closest('[data-clear-cluster]')) return;
    clearClusterScope(true);
});

els.clearMapScope?.addEventListener('click', () => clearClanMapScope());
els.clearNpcMapScope?.addEventListener('click', () => clearKnowledgeNpcFocus({ updateRoute: true }));

els.filterStrip.addEventListener('click', (event) => {
    const button = event.target.closest('[data-phase]');
    if (!button) return;
    let selectionCleared = false;
    state.phase = button.dataset.phase;
    if (state.phase === 'raidbosses') {
        selectionCleared = Boolean(state.selectedId);
        resetProfileCollections();
        state.selectedId = null;
        state.detail = null;
        state.detailError = null;
        state.detailLoading = false;
        state.clusterScope = null;
        state.detailRequest += 1;
    } else if (state.phase !== 'all') {
        selectionCleared = Boolean(state.selectedRaidBossId);
        state.selectedRaidBossId = null;
    }
    if (selectionCleared) commitRoute({ name: 'world' });
    els.filterStrip.querySelectorAll('.filter').forEach((item) => item.classList.toggle('is-active', item === button));
    renderFilteredActorViews({ counts: false });
    renderSelected();
});

const scheduleActorSearch = MapViewport.frameRenderer(renderFilteredActorViews, render => requestAnimationFrame(render));
els.actorSearch.addEventListener('input', (event) => {
    state.search = String(event.target.value || '').trim().toLowerCase();
    scheduleActorSearch();
});

els.minLevelFilter.addEventListener('input', () => updateLevelFilter());
els.maxLevelFilter.addEventListener('input', () => updateLevelFilter());
els.minLevelFilter.addEventListener('change', () => updateLevelFilter('min'));
els.maxLevelFilter.addEventListener('change', () => updateLevelFilter('max'));

els.classFilter.addEventListener('change', (event) => {
    state.classKey = String(event.target.value || 'all');
    renderFilteredActorViews();
});

els.clearActorFilters.addEventListener('click', () => {
    state.minLevel = null;
    state.maxLevel = null;
    state.classKey = 'all';
    els.minLevelFilter.value = '';
    els.maxLevelFilter.value = '';
    els.classFilter.value = 'all';
    renderFilteredActorViews();
});

els.actorList.addEventListener('click', (event) => {
    const row = event.target.closest('[data-roster-id]');
    if (!row) return;
    selectActor(row.dataset.rosterId, row.dataset.rosterKind, true);
});

els.worldMap.addEventListener('wheel', (event) => {
    event.preventDefault();
    if (!event.deltaY) return;
    const viewport = state.viewport || { x: 0, y: 0, width: mapMeta().width, height: mapMeta().height };
    const focus = clientToMapPoint(event.clientX, event.clientY);
    const delta = event.deltaY * (event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? els.worldMap.clientHeight : 1);
    const zoomFactor = Math.exp(clamp(delta, -100, 100) * 0.002);
    const nextWidth = viewport.width * zoomFactor;
    const nextHeight = viewport.height * zoomFactor;
    const focusRatioX = (focus.x - viewport.x) / viewport.width;
    const focusRatioY = (focus.y - viewport.y) / viewport.height;
    applyViewport({
        x: focus.x - nextWidth * focusRatioX,
        y: focus.y - nextHeight * focusRatioY,
        width: nextWidth,
        height: nextHeight
    });
}, { passive: false });

els.worldMap.addEventListener('pointerdown', (event) => {
    if (event.button !== 0 || event.target.closest?.('.point')) return;
    els.worldMap.setPointerCapture(event.pointerId);
    state.drag = {
        pointerId: event.pointerId,
        startX: event.clientX,
        startY: event.clientY,
        viewport: { ...(state.viewport || { x: 0, y: 0, width: mapMeta().width, height: mapMeta().height }) }
    };
    els.worldMap.classList.add('is-dragging');
});

els.worldMap.addEventListener('pointermove', (event) => {
    if (!state.drag || state.drag.pointerId !== event.pointerId) return;
    const metrics = mapViewportMetrics(state.drag.viewport);
    const dx = (event.clientX - state.drag.startX) / metrics.scale;
    const dy = (event.clientY - state.drag.startY) / metrics.scale;
    applyViewport({ ...state.drag.viewport, x: state.drag.viewport.x - dx, y: state.drag.viewport.y - dy });
});

function finishDrag(event) {
    if (!state.drag || state.drag.pointerId !== event.pointerId) return;
    state.drag = null;
    els.worldMap.classList.remove('is-dragging');
}

els.worldMap.addEventListener('pointerup', finishDrag);
els.worldMap.addEventListener('pointercancel', finishDrag);

document.addEventListener('keydown', (event) => {
    const tab = event.target.closest('[data-profile-tab]');
    if (tab && ['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) {
        event.preventDefault();
        const tabs = [...els.selectedInspector.querySelectorAll('[data-profile-tab]')];
        const index = tabs.indexOf(tab);
        const next = event.key === 'Home' ? 0 : event.key === 'End' ? tabs.length - 1 : (index + (event.key === 'ArrowRight' ? 1 : -1) + tabs.length) % tabs.length;
        state.profileTab = tabs[next].dataset.profileTab; updateProfileTabs({ forceCollection: !state.live }); tabs[next].focus(); return;
    }
    if (document.querySelector('dialog[open]')) return;
    if (event.key === 'Escape' && state.raidBossOpen) {
        event.preventDefault();
        closeRaidBosses();
        return;
    }
    if (event.key === 'Escape' && state.rankingOpen) {
        event.preventDefault();
        closeRankings();
        return;
    }
    if (event.key === 'Escape' && state.clanOpen && state.clanManagerOpen) {
        event.preventDefault();
        closeClanManager();
        return;
    }
    if (event.key === 'Escape' && state.clanOpen) {
        event.preventDefault();
        closeClans();
        return;
    }
    if (state.rankingOpen || state.raidBossOpen || state.clanOpen) return;
    if (event.key === '/' && document.body.dataset.view === 'world' && !event.target.closest('input, textarea, select')) {
        event.preventDefault();
        els.actorSearch.focus();
    }
    if (event.key === 'Escape' && document.activeElement === els.actorSearch) {
        els.actorSearch.value = '';
        state.search = '';
        renderFilteredActorViews();
        els.actorSearch.blur();
        return;
    }
    if (event.key === 'Escape' && state.clusterScope) clearClusterScope(true);
});

window.WorldObserverShell.getActors = actors;
playerPages = window.WorldObserverPlayerPages.create({ getSnapshot: () => state.snapshot, getActors: actors, getClans: clanItems, rememberRoute: (route) => commitRoute(route, { replace: true }),
    navigate: (route) => { commitRoute(route); applyRoute(route); }, activityLabel, roleLabel });
mapControls = window.WorldObserverMapControls.create({ state, getMeta: mapMeta, getMetrics: () => activeMapMetrics || mapViewportMetrics(), project: worldToMap,
    applyViewport, renderViewport: scheduleMapViewportRender, renderLabels, renderRaids: renderRaidBossPoints,
    getActors: actors, getSelected: selectedActor, navigate: (route) => { commitRoute(route); if (route.name !== 'world') applyRoute(route); } });
window.addEventListener('observer:navigate', (event) => {
    if (['not-found', 'market', 'autopilot'].includes(event.detail.name) || event.detail.name.startsWith('knowledge-')) return;
    event.preventDefault(); commitRoute(event.detail); applyRoute(event.detail);
});
window.addEventListener('popstate', () => applyRoute());
applyRoute();
refresh();
setInterval(refresh, 2000);
document.addEventListener('visibilitychange', () => {
    if (!document.hidden) refresh();
});
