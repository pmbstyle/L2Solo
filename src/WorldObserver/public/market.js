/* eslint-env browser */
/* global MarketModel, WorldObserverFormat */

const marketState = {
    data: null,
    loading: false,
    etag: null,
    live: true,
    query: new URLSearchParams(location.search).get('q') || '',
    side: 'wts',
    town: 'all',
    source: 'market',
    listing: 'all',
    category: 'all',
    sort: 'shops',
    view: 'items',
    limit: 100,
    offers: [],
    selectedId: Number(new URLSearchParams(location.search).get('item')) || null,
    history: null,
    historyRange: '24h',
    historyItemId: null,
    historyLoadedAt: 0,
    historyRequest: 0,
    timer: null
};

const marketEls = {
    freshness: document.querySelector('#marketFreshness'),
    wts: document.querySelector('#marketPageWts'),
    wtb: document.querySelector('#marketPageWtb'),
    sellUnits: document.querySelector('#marketPageSellUnits'),
    buyUnits: document.querySelector('#marketPageBuyUnits'),
    trades: document.querySelector('#marketPageTrades'),
    volume: document.querySelector('#marketPageVolume'),
    tradeUnits: document.querySelector('#marketPageTradeUnits'),
    volumeScope: document.querySelector('#marketPageVolumeScope'),
    counterRows: document.querySelector('#marketCounterRows'),
    adenaRows: document.querySelector('#marketAdenaRows'),
    search: document.querySelector('#marketSearch'),
    sideTabs: document.querySelector('#marketSideTabs'),
    town: document.querySelector('#marketTown'),
    source: document.querySelector('#marketSource'),
    listing: document.querySelector('#marketListing'),
    category: document.querySelector('#marketCategory'),
    sort: document.querySelector('#marketSort'),
    viewTabs: document.querySelector('#marketViewTabs'),
    orderHeading: document.querySelector('#marketOrderHeading'),
    tableHead: document.querySelector('#marketTableHead'),
    more: document.querySelector('#marketMore'),
    resultCount: document.querySelector('#marketResultCount'),
    body: document.querySelector('#marketTableBody'),
    detail: document.querySelector('#marketItemDetail'),
    towns: document.querySelector('#marketTownRows'),
    recent: document.querySelector('#marketTradeRows'),
    historyTitle: document.querySelector('#marketHistoryTitle'),
    historyMeta: document.querySelector('#marketHistoryMeta'),
    historyVwap: document.querySelector('#marketHistoryVwap'),
    historyMedian: document.querySelector('#marketHistoryMedian'),
    historyPriceRange: document.querySelector('#marketHistoryRange'),
    historyVolume: document.querySelector('#marketHistoryVolume'),
    rangeTabs: document.querySelector('#marketRangeTabs'),
    chart: document.querySelector('#marketChartShell'),
    liveToggle: document.querySelector('#marketLiveToggle'),
    liveLabel: document.querySelector('#marketLiveToggle .live-label')
};

function escapeMarketHtml(value) {
    return WorldObserverFormat.escapeHtml(value);
}

function marketNumber(value, fallback = '—') {
    const parsed = Number(value);
    return Number.isFinite(parsed) ? parsed.toLocaleString(globalThis.WorldObserverI18n?.locale) : fallback;
}

function compactMarketNumber(value) {
    return WorldObserverFormat.compactAmount(value);
}

function relativeMarketTime(timestamp) {
    if (!timestamp) return observerText('not updated');
    const seconds = Math.max(0, Math.round((Date.now() - Number(timestamp)) / 1000));
    if (seconds < 5) return observerText('just now');
    if (seconds < 60) return observerText('{0}s ago', seconds);
    return observerText('{0}m ago', Math.round(seconds / 60));
}

function marketSourceLabel(source) {
    return ({ player: observerText('Online player'), afk_player: observerText('AFK player'), bot: observerText('Bot'), afk_bot: observerText('AFK bot'), fixed: observerText('Fixed trader') })[source] || source;
}

function itemIcon(item, className = 'market-item-icon') {
    return item?.iconUrl
        ? `<img class="${className}" src="${escapeMarketHtml(item.iconUrl)}" alt="" loading="lazy">`
        : `<span class="${className} is-fallback">${escapeMarketHtml(String(item?.name || '?').slice(0, 1).toUpperCase())}</span>`;
}

function marketFilters(side = marketState.side, query = marketState.query) {
    return { side, query, town: marketState.town, source: marketState.source, listing: marketState.listing, category: marketState.category };
}

function filteredMarketOffers() {
    return MarketModel.filterOffers(marketState.offers, marketFilters());
}

function marketItemCell(item) {
    return `<div class="market-item-cell">${itemIcon(item)}<span><strong>${escapeMarketHtml(item.name)}</strong><small>#${Number(item.selfId)} · ${escapeMarketHtml(item.grade || item.category || observerText('Item'))}</small></span></div>`;
}

function renderMarketSummary() {
    const sales = MarketModel.summary(MarketModel.filterOffers(marketState.offers, { side: 'wts', source: 'market' }));
    const buys = MarketModel.summary(MarketModel.filterOffers(marketState.offers, { side: 'wtb', source: 'market' }));
    const week = marketState.data?.history?.windows?.week || {};
    marketEls.wts.textContent = marketNumber(sales.listings);
    marketEls.wtb.textContent = marketNumber(buys.listings);
    marketEls.sellUnits.textContent = observerText('{0} shops · {1} ads · {2} units', marketNumber(sales.shops), marketNumber(sales.announcements), compactMarketNumber(sales.units));
    marketEls.buyUnits.textContent = observerText('{0} shops · {1} ads · {2} units', marketNumber(buys.shops), marketNumber(buys.announcements), compactMarketNumber(buys.units));
    marketEls.trades.textContent = compactMarketNumber(week.trades || 0);
    marketEls.volume.textContent = `${compactMarketNumber(week.adena || 0)} A`;
    marketEls.tradeUnits.textContent = observerText('{0} units · all channels', compactMarketNumber(week.units || 0));
    marketEls.volumeScope.textContent = observerText('includes fixed traders');
    marketEls.freshness.textContent = observerText('Player and bot shops and announcements · fixed traders shown separately · refreshed {0}', relativeMarketTime(marketState.data?.generatedAt));
}

function renderMarketTownOptions() {
    const available = MarketModel.filterOffers(marketState.offers, {
        side: marketState.side, source: marketState.source
    });
    const towns = [...new Set(available.map((offer) => offer.town))].sort();
    const value = marketState.town;
    const html = `<option value="all">${observerText('All towns')}</option>${towns.map((town) => `<option value="${escapeMarketHtml(town)}">${escapeMarketHtml(town)}</option>`).join('')}`;
    if (marketEls.town.innerHTML !== html) marketEls.town.innerHTML = html;
    marketEls.town.value = towns.includes(value) ? value : 'all';
    marketState.town = marketEls.town.value;
}

function renderMarketTable() {
    const offers = filteredMarketOffers();
    const itemView = marketState.view === 'items';
    const rows = MarketModel.sortRows(itemView ? MarketModel.groupOffers(offers, marketState.side) : offers, marketState);
    const sideLabel = marketState.side === 'wts' ? observerText('for sale') : observerText('wanted');
    marketEls.orderHeading.textContent = marketState.side === 'wts' ? observerText('Items for sale') : observerText('Items being bought');
    marketEls.resultCount.textContent = observerText('{0} {1} {2} · {3} active offers{4}', marketNumber(rows.length), itemView ? observerText('items') : observerText('offers'), sideLabel, marketNumber(offers.length), marketState.source === 'market' ? ' ' + observerText('· fixed traders excluded') : '');
    marketEls.tableHead.innerHTML = itemView
        ? `<tr><th>${observerText('Item')}</th><th>${marketState.side === 'wts' ? observerText('Best ask') : observerText('Best bid')}</th><th>${observerText('Best offer in')}</th><th>${observerText('Offers')}</th><th>${observerText('Units')}</th></tr>`
        : `<tr><th>${observerText('Item')}</th><th>${observerText('Unit price')}</th><th>${observerText('Town')}</th><th>${observerText('Trader')}</th><th>${observerText('Quantity')}</th></tr>`;
    marketEls.more.hidden = rows.length <= marketState.limit;
    marketEls.more.textContent = observerText('Show more · {0} remaining', marketNumber(rows.length - marketState.limit));
    if (!rows.length) {
        marketState.selectedId = null;
        marketEls.body.innerHTML = `<tr><td colspan="5" class="list-empty">${observerText('No active {0} offers match these filters.', sideLabel)}</td></tr>`;
        renderMarketDetail();
        return;
    }
    const selectedIndex = rows.findIndex((row) => Number(row.selfId) === Number(marketState.selectedId));
    if (selectedIndex < 0) marketState.selectedId = rows[0].selfId;
    else if (selectedIndex >= marketState.limit) marketState.limit = selectedIndex + 1;
    marketEls.body.innerHTML = rows.slice(0, marketState.limit).map((row) => {
        const best = itemView ? row.best : row;
        const selected = Number(row.selfId) === Number(marketState.selectedId);
        const traders = itemView ? new Set(row.offers.map((offer) => offer.ownerId || offer.ownerName)).size : 0;
        return `<tr class="market-item-row${selected ? ' is-selected' : ''}" data-market-item="${Number(row.selfId)}" tabindex="0" aria-selected="${selected}">
            <td>${marketItemCell(row)}</td>
            <td data-label="${marketState.side === 'wts' ? observerText('Best ask') : observerText('Best bid')}" class="market-price ${marketState.side === 'wts' ? 'ask' : 'bid'}">${observerText('{0} A{1}', marketNumber(best.price), itemView ? `<small>${observerText('{0} {1} at this price', marketNumber(best.count), best.count === 1 ? observerText('unit') : observerText('units'))}</small>` : '')}</td>
            <td data-label="${observerText('Town')}"><strong>${escapeMarketHtml(best.town)}</strong>${itemView ? `<small>${escapeMarketHtml(best.ownerName)}</small>` : ''}</td>
            <td data-label="${itemView ? observerText('Offers') : observerText('Trader')}">${itemView ? `<strong>${marketNumber(row.offers.length)}</strong><small>${marketNumber(traders)} ${traders === 1 ? observerText('trader') : observerText('traders')}</small>` : `<strong>${escapeMarketHtml(row.ownerName)}</strong><small>${escapeMarketHtml(marketSourceLabel(row.source))}</small>`}</td>
            <td data-label="${observerText('Quantity')}"><strong>${marketNumber(itemView ? row.units : row.count)}</strong>${!itemView && row.enchant ? `<small>+${marketNumber(row.enchant)}</small>` : ''}</td>
        </tr>`;
    }).join('');
    renderMarketDetail();
}

function selectedMarketItem() {
    return (marketState.data?.items || []).find((item) => Number(item.selfId) === Number(marketState.selectedId)) || null;
}

function selectedOffers(item) {
    if (!item) return [];
    const matches = MarketModel.filterOffers(marketState.offers, marketFilters(null, ''))
        .filter((offer) => offer.selfId === Number(item.selfId));
    return matches.sort((left, right) => left.side.localeCompare(right.side)
        || (left.side === 'wts' ? left.price - right.price : right.price - left.price));
}

function marketHistoryPrice(value) {
    return value === null || value === undefined ? '—' : `${marketNumber(Math.round(Number(value)))} A`;
}

function marketHistoryTime(timestamp) {
    const date = new Date(Number(timestamp));
    return marketState.historyRange === '7d'
        ? date.toLocaleDateString(globalThis.WorldObserverI18n?.locale || 'en', { month: 'short', day: 'numeric' })
        : date.toLocaleTimeString(globalThis.WorldObserverI18n?.locale || 'en', { hour: '2-digit', minute: '2-digit' });
}

function marketChartSegments(rows, xFor, yFor, key, bucketMs) {
    const segments = [];
    let current = [];
    rows.forEach((row, index) => {
        const previous = rows[index - 1];
        if (previous && Number(row.at) - Number(previous.at) > Number(bucketMs) * 1.8) {
            if (current.length) segments.push(current);
            current = [];
        }
        if (Number.isFinite(Number(row[key]))) current.push(`${xFor(row).toFixed(1)},${yFor(row[key]).toFixed(1)}`);
    });
    if (current.length) segments.push(current);
    return segments;
}

function renderMarketHistory() {
    const history = marketState.history;
    const item = selectedMarketItem();
    if (!history || !item || Number(history.selfId) !== Number(item.selfId)) return;
    const summary = history.summary || {};
    marketEls.historyTitle.textContent = observerText('{0} price history', item.name);
    marketEls.historyMeta.textContent = observerText('{0} · {1} buckets · {2} trades', marketState.historyRange, history.bucketMs >= 24 * 60 * 60 * 1000 ? observerText('daily') : observerText('hourly'), marketNumber(summary.trades || 0));
    marketEls.historyVwap.textContent = marketHistoryPrice(summary.vwap);
    marketEls.historyMedian.textContent = marketHistoryPrice(summary.median);
    marketEls.historyPriceRange.textContent = summary.low === null || summary.low === undefined ? '—' : observerText('{0}–{1} A', compactMarketNumber(summary.low), compactMarketNumber(summary.high));
    marketEls.historyVolume.textContent = observerText('{0} units', compactMarketNumber(summary.units || 0));

    const rows = (history.buckets || []).filter((row) => Number.isFinite(Number(row.vwap)));
    if (!rows.length) {
        marketEls.chart.innerHTML = `<div class="market-chart-empty">${observerText('No completed trades for this item in the selected range.')}</div>`;
        return;
    }

    const width = 1000;
    const height = 280;
    const left = 58;
    const right = 18;
    const top = 16;
    const bottom = 45;
    const plotBottom = height - bottom;
    const plotWidth = width - left - right;
    const plotHeight = plotBottom - top;
    const prices = rows.flatMap((row) => [row.low, row.high, row.vwap, row.median]).map(Number).filter(Number.isFinite);
    let low = Math.min(...prices);
    let high = Math.max(...prices);
    const padding = Math.max(1, (high - low) * 0.1, high * 0.015);
    low = Math.max(0, low - padding);
    high += padding;
    const span = Math.max(1, high - low);
    const from = Number(history.from);
    const to = Number(history.to);
    const xFor = (row) => left + Math.max(0, Math.min(1, (Number(row.at) + Number(history.bucketMs) / 2 - from) / Math.max(1, to - from))) * plotWidth;
    const yFor = (price) => top + (high - Number(price)) / span * plotHeight;
    const maxUnits = Math.max(1, ...rows.map((row) => Number(row.units || 0)));
    const barWidth = Math.max(3, Math.min(28, plotWidth / Math.max(1, rows.length) * 0.6));
    const grid = Array.from({ length: 5 }, (_, index) => {
        const ratio = index / 4;
        const y = top + ratio * plotHeight;
        const price = high - ratio * span;
        return `<line class="chart-grid" x1="${left}" y1="${y.toFixed(1)}" x2="${width - right}" y2="${y.toFixed(1)}"></line><text class="chart-label" x="${left - 8}" y="${(y + 3).toFixed(1)}" text-anchor="end">${escapeMarketHtml(compactMarketNumber(Math.round(price)))}</text>`;
    }).join('');
    const ticks = Array.from({ length: 5 }, (_, index) => {
        const ratio = index / 4;
        const x = left + ratio * plotWidth;
        const timestamp = from + ratio * (to - from);
        return `<text class="chart-label" x="${x.toFixed(1)}" y="${height - 13}" text-anchor="middle">${escapeMarketHtml(marketHistoryTime(timestamp))}</text>`;
    }).join('');
    const volumes = rows.map((row) => {
        const x = xFor(row) - barWidth / 2;
        const barHeight = Math.max(2, Number(row.units || 0) / maxUnits * Math.min(62, plotHeight * 0.3));
        return `<rect class="chart-volume" x="${x.toFixed(1)}" y="${(plotBottom - barHeight).toFixed(1)}" width="${barWidth.toFixed(1)}" height="${barHeight.toFixed(1)}"></rect>`;
    }).join('');
    const vwapSegments = marketChartSegments(rows, xFor, yFor, 'vwap', history.bucketMs);
    const medianSegments = marketChartSegments(rows, xFor, yFor, 'median', history.bucketMs);
    const areas = vwapSegments.map((points) => {
        if (!points.length) return '';
        const firstX = points[0].split(',')[0];
        const lastX = points.at(-1).split(',')[0];
        return `<polygon class="chart-vwap-area" points="${firstX},${plotBottom} ${points.join(' ')} ${lastX},${plotBottom}"></polygon>`;
    }).join('');
    const lines = `${vwapSegments.map((points) => `<polyline class="chart-vwap" points="${points.join(' ')}"></polyline>`).join('')}${medianSegments.map((points) => `<polyline class="chart-median" points="${points.join(' ')}"></polyline>`).join('')}`;

    marketEls.chart.innerHTML = `<svg class="market-price-chart" viewBox="0 0 ${width} ${height}" role="img" aria-label="${observerText('VWAP, weighted median, and traded volume for {0}', escapeMarketHtml(item.name))}">
        <defs><linearGradient id="marketPriceArea" x1="0" x2="0" y1="0" y2="1"><stop offset="0" stop-color="#d8b96d" stop-opacity=".16"></stop><stop offset="1" stop-color="#d8b96d" stop-opacity="0"></stop></linearGradient></defs>
        ${grid}${volumes}${areas}${lines}${ticks}
        <line class="chart-crosshair" x1="0" y1="${top}" x2="0" y2="${plotBottom}"></line>
        <circle class="chart-point" cx="0" cy="0" r="4"></circle>
        <rect class="chart-hit-area" x="${left}" y="${top}" width="${plotWidth}" height="${plotHeight}" fill="transparent"></rect>
    </svg><div class="market-chart-tooltip"></div>`;

    const svg = marketEls.chart.querySelector('svg');
    const crosshair = svg.querySelector('.chart-crosshair');
    const point = svg.querySelector('.chart-point');
    const tooltip = marketEls.chart.querySelector('.market-chart-tooltip');
    svg.addEventListener('pointermove', (event) => {
        const rect = svg.getBoundingClientRect();
        const shellRect = marketEls.chart.getBoundingClientRect();
        const svgX = (event.clientX - rect.left) / Math.max(1, rect.width) * width;
        const row = rows.reduce((nearest, candidate) => (
            Math.abs(xFor(candidate) - svgX) < Math.abs(xFor(nearest) - svgX) ? candidate : nearest
        ), rows[0]);
        const x = xFor(row);
        const y = yFor(row.vwap);
        crosshair.setAttribute('x1', x);
        crosshair.setAttribute('x2', x);
        crosshair.classList.add('is-active');
        point.setAttribute('cx', x);
        point.setAttribute('cy', y);
        point.classList.add('is-active');
        tooltip.innerHTML = `<strong>${escapeMarketHtml(marketHistoryTime(Number(row.at) + Number(history.bucketMs) / 2))}</strong><span>${observerText('VWAP')} <b>${escapeMarketHtml(marketHistoryPrice(row.vwap))}</b></span><span>${observerText('Median')} <b>${escapeMarketHtml(marketHistoryPrice(row.median))}</b></span><span>${observerText('Volume')} <b>${observerText('{0} units', marketNumber(row.units))}</b></span>`;
        tooltip.classList.add('is-visible');

        const edge = 8;
        const gap = 10;
        const tooltipWidth = tooltip.offsetWidth;
        const tooltipHeight = tooltip.offsetHeight;
        const pointX = marketEls.chart.scrollLeft + rect.left - shellRect.left + x / width * rect.width;
        const pointY = marketEls.chart.scrollTop + rect.top - shellRect.top + y / height * rect.height;
        const minX = marketEls.chart.scrollLeft + edge + tooltipWidth / 2;
        const maxX = marketEls.chart.scrollLeft + marketEls.chart.clientWidth - edge - tooltipWidth / 2;
        const tooltipX = minX <= maxX
            ? Math.max(minX, Math.min(maxX, pointX))
            : marketEls.chart.scrollLeft + marketEls.chart.clientWidth / 2;
        const visibleTop = marketEls.chart.scrollTop + edge;
        const visibleBottom = marketEls.chart.scrollTop + marketEls.chart.clientHeight - edge;
        const fitsAbove = pointY - tooltipHeight - gap >= visibleTop;
        const fitsBelow = pointY + tooltipHeight + gap <= visibleBottom;

        tooltip.style.left = `${tooltipX}px`;
        tooltip.style.top = `${pointY}px`;
        tooltip.classList.toggle('is-below', !fitsAbove && fitsBelow);
    });
    svg.addEventListener('pointerleave', () => {
        crosshair.classList.remove('is-active');
        point.classList.remove('is-active');
        tooltip.classList.remove('is-visible');
    });
}

async function loadMarketHistory(item, { force = false } = {}) {
    if (!item) return;
    const same = Number(marketState.historyItemId) === Number(item.selfId)
        && marketState.history?.range === marketState.historyRange;
    if (!force && same && Date.now() - marketState.historyLoadedAt < 60000) {
        renderMarketHistory();
        return;
    }
    const request = ++marketState.historyRequest;
    marketState.historyItemId = Number(item.selfId);
    marketEls.historyTitle.textContent = observerText('{0} price history', item.name);
    marketEls.historyMeta.textContent = observerText('Loading {0} persistent history…', marketState.historyRange);
    marketEls.historyVwap.textContent = '—';
    marketEls.historyMedian.textContent = '—';
    marketEls.historyPriceRange.textContent = '—';
    marketEls.historyVolume.textContent = '—';
    marketEls.chart.innerHTML = `<div class="market-chart-empty">${observerText('Loading completed trades.')}</div>`;
    try {
        const response = await fetch(`/observer/api/market/history?itemId=${Number(item.selfId)}&range=${marketState.historyRange}`, { cache: 'no-store' });
        if (!response.ok) throw new Error(observerText('Market history {0}', response.status));
        const history = await response.json();
        if (request !== marketState.historyRequest) return;
        marketState.history = history;
        marketState.historyLoadedAt = Date.now();
        renderMarketHistory();
    } catch (error) {
        if (request !== marketState.historyRequest) return;
        marketEls.historyMeta.textContent = observerText('History unavailable: {0}', error.message);
        marketEls.chart.innerHTML = `<div class="market-chart-empty">${observerText('Persistent price history could not be loaded.')}</div>`;
    }
}

function marketLocation(offer) {
    const loc = offer.loc;
    if (!loc || !Number.isFinite(Number(loc.locX)) || !Number.isFinite(Number(loc.locY))) return '';
    return `${Math.round(Number(loc.locX))}, ${Math.round(Number(loc.locY))}, ${Math.round(Number(loc.locZ || 0))}`;
}

function marketOfferRow(offer) {
    const location = marketLocation(offer);
    const announcement = ['sell_ad', 'buy_ad', 'order'].includes(offer.kind);
    const execution = offer.conditional ? observerText('Conditional · terms checked at meeting')
        : offer.custodyPolicy === 0 ? 'Reserved stock / budget' : observerText('Checked when trading');
    return `<div class="market-offer-row ${offer.side}">
        <span class="market-offer-location"><strong>${escapeMarketHtml(offer.town)}</strong><small>${announcement ? observerText('Meeting town · announcement') : location ? escapeMarketHtml(location) : observerText('Shop location')}</small></span>
        <span class="market-offer-owner"><strong>${escapeMarketHtml(offer.ownerName)}</strong><small>${escapeMarketHtml(marketSourceLabel(offer.source))} · ${announcement ? observerText('Announcement') : observerText('Shop')}${offer.title ? ` · ${escapeMarketHtml(offer.title)}` : ''}</small><small>${execution}${offer.expiresAt ? (' ' + observerText('· expires {0}', escapeMarketHtml(new Date(offer.expiresAt).toLocaleString(globalThis.WorldObserverI18n?.locale)))) : ''}</small></span>
        <span class="market-offer-price"><strong>${observerText('{0} A', marketNumber(offer.price))}</strong><small>${observerText('{0} units{1}', marketNumber(offer.count), offer.enchant ? ` · +${marketNumber(offer.enchant)}` : '')}</small></span>
    </div>`;
}

function renderMarketDetail() {
    const item = selectedMarketItem();
    if (!item) {
        marketEls.detail.innerHTML = `<div class="inspector-empty"><span class="empty-glyph">◎</span><strong>${observerText('Select an item')}</strong><p>${observerText('See exact traders, towns, quantities, and prices.')}</p></div>`;
        delete marketEls.detail.dataset.marketSelectedId;
        marketState.historyRequest += 1;
        marketState.historyItemId = null;
        marketEls.historyTitle.textContent = observerText('Select an item for its price history');
        marketEls.historyMeta.textContent = observerText('The 90-day journal covers all trade channels, including fixed traders.');
        marketEls.historyVwap.textContent = '—';
        marketEls.historyMedian.textContent = '—';
        marketEls.historyPriceRange.textContent = '—';
        marketEls.historyVolume.textContent = '—';
        marketEls.chart.innerHTML = `<div class="market-chart-empty">${observerText('Select an item to load completed trades.')}</div>`;
        return;
    }
    const sameItem = Number(marketEls.detail.dataset.marketSelectedId) === Number(item.selfId);
    const scrollTop = sameItem ? marketEls.detail.scrollTop : 0;
    const sideScroll = sameItem ? Object.fromEntries([...marketEls.detail.querySelectorAll('.market-book-side')]
        .map((section) => [section.classList.contains('wtb') ? 'wtb' : 'wts', section.querySelector('.market-offer-list')?.scrollTop || 0])) : {};
    const offers = selectedOffers(item);
    const sales = offers.filter((offer) => offer.side === 'wts').sort((left, right) => left.price - right.price);
    const buys = offers.filter((offer) => offer.side === 'wtb').sort((left, right) => right.price - left.price);
    const spread = sales.length && buys.length ? sales[0].price - buys[0].price : null;
    const section = (side, rows) => `<section class="market-book-side ${side}"><div class="market-offer-head"><span>${side === 'wts' ? observerText('For sale') : observerText('Buying')}</span><span>${observerText('{0} offers · {1} units', marketNumber(rows.length), marketNumber(rows.reduce((total, row) => total + row.count, 0)))}</span></div>
        <div class="market-offer-list">${rows.length ? rows.map(marketOfferRow).join('') : `<div class="market-book-empty">${observerText('No active {0} in these traders and towns.', side === 'wts' ? observerText('sellers') : observerText('buyers'))}</div>`}</div></section>`;
    marketEls.detail.innerHTML = `
        <header class="market-detail-header">
            ${itemIcon(item, 'market-detail-icon')}
            <div><span class="section-kicker">${observerText('Active order book')}</span><h2>${escapeMarketHtml(item.name)}</h2><p>#${Number(item.selfId)} · ${escapeMarketHtml(item.grade || item.category || observerText('Item'))}</p></div>
            <a href="/observer/database/items/${Number(item.selfId)}" title="${observerText('Open item database')}" aria-label="${observerText('Open {0} in database', escapeMarketHtml(item.name))}">↗</a>
        </header>
        <div class="market-detail-stats">
            <div><span>${observerText('Lowest ask')}</span><strong>${sales.length ? `${marketNumber(sales[0].price)} A` : '—'}</strong></div>
            <div><span>${observerText('Highest bid')}</span><strong>${buys.length ? `${marketNumber(buys[0].price)} A` : '—'}</strong></div>
            <div><span>${observerText('Spread')}</span><strong>${spread === null ? '—' : `${marketNumber(spread)} A`}</strong></div>
        </div>
        <p class="market-book-scope">${observerText('{0} · {1}. Prices are per unit.', marketState.source === 'market' ? observerText('Player and bot offers') : marketEls.source.selectedOptions[0].textContent, marketState.town === 'all' ? observerText('all towns') : escapeMarketHtml(marketState.town))}</p>
        ${marketState.side === 'wtb' ? `${section('wtb', buys)}${section('wts', sales)}` : `${section('wts', sales)}${section('wtb', buys)}`}
        <div class="market-demand-line"><span>${observerText('Public buy offers · current filters')}</span><strong>${observerText('{0} units', marketNumber(buys.reduce((sum, offer) => sum + offer.count, 0)))}</strong><small>${observerText('{0} conditional · {1} reserved · already included above', marketNumber(buys.filter(offer => offer.conditional).reduce((sum, offer) => sum + offer.count, 0)), marketNumber(buys.filter(offer => !offer.conditional && offer.custodyPolicy === 0).reduce((sum, offer) => sum + offer.count, 0)))}</small></div>`;
    marketEls.detail.dataset.marketSelectedId = String(item.selfId);
    marketEls.detail.scrollTop = scrollTop;
    marketEls.detail.querySelectorAll('.market-book-side').forEach((entry) => {
        entry.querySelector('.market-offer-list').scrollTop = sideScroll[entry.classList.contains('wtb') ? 'wtb' : 'wts'] || 0;
    });
    loadMarketHistory(item);
}

function renderMarketTowns() {
    const offers = MarketModel.filterOffers(marketState.offers, { ...marketFilters(marketState.side), town: 'all' });
    const byTown = new Map();
    offers.forEach((offer) => {
        let town = byTown.get(offer.town);
        if (!town) {
            town = { name: offer.town, offers: 0, units: 0, shops: new Set(), ads: new Set() };
            byTown.set(offer.town, town);
        }
        town.offers += 1;
        town.units += offer.count;
        if (['sell_ad', 'buy_ad', 'order'].includes(offer.kind)) town.ads.add(offer.storeId);
        else town.shops.add(offer.storeId);
    });
    const rows = [...byTown.values()].sort((left, right) => right.offers - left.offers || left.name.localeCompare(right.name));
    marketEls.towns.innerHTML = rows.length ? rows.map((town) => `<button type="button" class="market-town-ledger-row" data-market-town="${escapeMarketHtml(town.name)}">
        <strong>${escapeMarketHtml(town.name)}</strong><span><b>${marketNumber(town.offers)}</b> ${observerText('offers')}</span><span><b>${marketNumber(town.shops.size)}</b> ${observerText('shops · {0} ads', marketNumber(town.ads.size))}</span><span>${observerText('{0} units', compactMarketNumber(town.units))}</span>
    </button>`).join('') : `<div class="list-empty">${observerText('No active offers for these filters.')}</div>`;
}

function renderMarketTrades() {
    const rows = (marketState.data?.transactions?.recent || []).slice(0, 18);
    marketEls.recent.innerHTML = rows.length ? rows.map((trade) => {
        const wtb = trade.channel === 'wtb' || trade.channel === 'static_wtb';
        const counterparty = wtb ? trade.buyer?.name : trade.seller?.name;
        return `<div class="market-trade-ledger-row">
            <b class="${wtb ? 'wtb' : 'wts'}">${wtb ? observerText('Bought') : observerText('Sold')}</b>
            <span><strong>${escapeMarketHtml(trade.itemName || observerText('Item {0}', trade.selfId))} ×${marketNumber(trade.quantity)}</strong><small>${escapeMarketHtml(trade.town || observerText('Unknown'))} · ${escapeMarketHtml(counterparty || trade.sourceType || observerText('Market'))}</small></span>
            <span><strong>${observerText('{0} A', marketNumber(trade.unitPrice))}</strong><small>${new Date(Number(trade.at)).toLocaleTimeString(globalThis.WorldObserverI18n?.locale || 'en', { hour: '2-digit', minute: '2-digit' })}</small></span>
        </div>`;
    }).join('') : `<div class="list-empty">${observerText('No trades recorded since server start.')}</div>`;
}

function renderMarketEconomy() {
    const economy = MarketModel.economy(marketState.data);
    const labels = { gear: observerText('Equipment'), shot: observerText('Shots'), recipe: observerText('Recipes'), material: observerText('Materials') };
    marketEls.counterRows.innerHTML = economy.counters.length ? economy.counters.map((row) => `<tr>
        <td>${escapeMarketHtml(labels[row.kind] || row.kind)}</td><td>${escapeMarketHtml(row.grade === 'none' ? observerText('No grade') : row.grade.toUpperCase())}</td>
        <td>${row.priceIndex === null ? '—' : Number(row.priceIndex).toFixed(1)}</td>
        <td>${marketNumber(row.deals)}</td><td>${Number(row.buyersPerHour).toFixed(1)}</td>
    </tr>`).join('') : `<tr><td colspan="5" class="list-empty">${observerText('Price indices unavailable.')}</td></tr>`;
    marketEls.adenaRows.innerHTML = economy.available ? economy.buckets.map((row) => `<tr>
        <td>${escapeMarketHtml(new Date(row.at).toLocaleString(globalThis.WorldObserverI18n?.locale || 'en', { month: 'short', day: 'numeric', hour: '2-digit' }))}${row.partial ? ' ' + observerText('· partial') : ''}</td>
        <td>${row.observed ? marketNumber(row.sources) : '—'}</td>
        <td>${row.observed ? marketNumber(row.sinks) : '—'}</td>
        <td>${row.observed ? `${row.net > 0 ? '+' : ''}${marketNumber(row.net)}` : '—'}</td>
    </tr>`).join('') : `<tr><td colspan="4" class="list-empty">${observerText('Hourly balance unavailable.')}</td></tr>`;
}

function renderMarketPage() {
    if (!marketState.data) return;
    renderMarketSummary();
    renderMarketTownOptions();
    renderMarketTable();
    renderMarketTowns();
    renderMarketTrades();
    renderMarketEconomy();
}

async function refreshMarket() {
    if (marketState.loading) return;
    marketState.loading = true;
    try {
        const response = await fetch('/observer/api/market', { cache: 'no-store',
            headers: marketState.etag ? { 'If-None-Match': marketState.etag } : {} });
        if (response.status === 304) { window.WorldObserverShell?.connection(true); return; }
        if (!response.ok) throw new Error(observerText('Market API {0}', response.status));
        marketState.data = await response.json();
        marketState.etag = response.headers.get('ETag');
        marketState.offers = MarketModel.activeOffers(marketState.data);
        renderMarketPage();
        window.WorldObserverShell?.connection(true);
    } catch (error) {
        marketEls.freshness.textContent = observerText('Trading activity could not load. We will try again shortly.');
        window.WorldObserverShell?.connection(false);
    } finally {
        marketState.loading = false;
    }
}

function marketFiltersChanged({ towns = false } = {}) {
    marketState.limit = 100;
    if (towns) renderMarketTownOptions();
    renderMarketTable();
    renderMarketTowns();
}

marketEls.search.addEventListener('input', () => { marketState.query = marketEls.search.value; marketFiltersChanged(); });
marketEls.listing.addEventListener('change', () => { marketState.listing = marketEls.listing.value; marketFiltersChanged({ towns: true }); });
marketEls.sideTabs.addEventListener('click', (event) => {
    const button = event.target.closest('[data-market-side]');
    if (!button) return;
    marketState.side = button.dataset.marketSide;
    marketEls.sideTabs.querySelectorAll('button').forEach((entry) => entry.classList.toggle('is-active', entry === button));
    marketFiltersChanged({ towns: true });
});
marketEls.viewTabs.addEventListener('click', (event) => {
    const button = event.target.closest('[data-market-view]');
    if (!button) return;
    marketState.view = button.dataset.marketView;
    marketEls.viewTabs.querySelectorAll('button').forEach((entry) => entry.classList.toggle('is-active', entry === button));
    marketEls.sort.options[0].textContent = marketState.view === 'items' ? observerText('Most offers') : observerText('Largest lots');
    marketFiltersChanged();
});
marketEls.more.addEventListener('click', () => { marketState.limit += 100; renderMarketTable(); });
marketEls.town.addEventListener('change', () => { marketState.town = marketEls.town.value; marketFiltersChanged(); });
marketEls.source.addEventListener('change', () => { marketState.source = marketEls.source.value; marketFiltersChanged({ towns: true }); });
marketEls.category.addEventListener('change', () => { marketState.category = marketEls.category.value; marketFiltersChanged(); });
marketEls.sort.addEventListener('change', () => { marketState.sort = marketEls.sort.value; renderMarketTable(); });
marketEls.rangeTabs.addEventListener('click', (event) => {
    const button = event.target.closest('[data-market-range]');
    if (!button || button.dataset.marketRange === marketState.historyRange) return;
    marketState.historyRange = button.dataset.marketRange;
    marketEls.rangeTabs.querySelectorAll('button').forEach((entry) => entry.classList.toggle('is-active', entry === button));
    const item = selectedMarketItem();
    if (item) loadMarketHistory(item, { force: true });
});
marketEls.body.addEventListener('click', (event) => {
    const row = event.target.closest('[data-market-item]');
    if (!row) return;
    marketState.selectedId = Number(row.dataset.marketItem);
    renderMarketTable();
});
marketEls.body.addEventListener('keydown', (event) => {
    if (!['Enter', ' '].includes(event.key)) return;
    const row = event.target.closest('[data-market-item]');
    if (!row) return;
    event.preventDefault();
    marketState.selectedId = Number(row.dataset.marketItem);
    renderMarketTable();
});
marketEls.towns.addEventListener('click', (event) => {
    const row = event.target.closest('[data-market-town]');
    if (!row) return;
    marketState.town = row.dataset.marketTown;
    marketEls.town.value = marketState.town;
    marketFiltersChanged();
    document.querySelector('.market-depth')?.scrollIntoView({ behavior: 'smooth', block: 'start' });
});
marketEls.liveToggle.addEventListener('click', () => {
    marketState.live = !marketState.live;
    marketEls.liveToggle.classList.toggle('is-live', marketState.live);
    marketEls.liveLabel.textContent = marketState.live ? observerText('Live') : observerText('Paused');
    marketEls.liveToggle.setAttribute('aria-label', marketEls.liveToggle.title);
    marketEls.liveToggle.title = marketState.live ? observerText('Pause live refresh') : observerText('Resume live refresh');
    if (marketState.live) refreshMarket();
});
document.addEventListener('keydown', (event) => {
    if (event.key === '/' && document.activeElement !== marketEls.search) {
        event.preventDefault();
        marketEls.search.focus();
    }
});
document.addEventListener('visibilitychange', () => {
    if (!document.hidden && marketState.live) refreshMarket();
});

marketEls.search.value = marketState.query;
refreshMarket();
marketState.timer = window.setInterval(() => {
    if (marketState.live && !document.hidden) refreshMarket();
}, 10000);
