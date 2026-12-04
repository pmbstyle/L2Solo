const Runtime = require('./Runtime');
const Services = require('./CastleServices');
const { CASTLES } = require('./Rules');
const NpcIndex = require('../World/NpcObjectIndex');
const { escapeHtml } = require('./Herald');

const DAY = 86400000;
const PAGE_SIZE = 8;
const managers = new Map(CASTLES.flatMap(castle => castle.residence.manorNpcs.map(id => [id, castle.id])));
const response = () => invoke('GameServer/Network/Response');
const itemName = id => Services.template(id)?.template.name || `Item ${id}`;

function turnover(now) {
    return Math.floor((now - (20 * 60 + 6) * 60000) / DAY) * DAY + (20 * 60 + 6) * 60000;
}

function catalog(siege) {
    const seeds = siege.definition.residence.seeds;
    const crops = new Map(seeds.filter(row => row[1] && row[2]).map(row => [row[1], row]));
    return { seeds, crops };
}

function stock(siege, kind) {
    const value = siege.state.residence?.manor;
    return value?.[kind] || {};
}

function remaining(siege, config) {
    if (!config || config.starts > siege.clock()) return 0;
    return config.period === turnover(siege.clock()) ? config.left : config.quantity;
}

function configure(siege, action, id, quantity, price, rewardType = '1') {
    const { seeds, crops } = catalog(siege);
    const isCrop = action === 'manor-crop';
    const key = Number(id);
    const row = isCrop ? crops.get(key) : seeds.find(seed => seed[0] === key);
    if (!row) throw Error('This item belongs to another manor.');
    const qty = Services.bounded(quantity, isCrop ? row[6] : row[5]);
    const rate = Services.bounded(price, 1000000);
    if (qty && !rate) throw Error('Enter a positive price.');
    if (isCrop && !['1', '2'].includes(rewardType)) throw Error('Choose a valid crop reward.');
    const nextTurn = turnover(siege.clock()) + DAY;
    siege.revise(next => {
        const manor = (next.residence ??= {}).manor ??= {};
        const pending = manor.pending ??= {};
        const table = pending[isCrop ? 'crops' : 'seeds'] ??= {};
        table[key] = { quantity: qty, price: rate, starts: nextTurn, ...(isCrop ? { rewardType: Number(rewardType) } : {}) };
    });
}

function tick(siege, now) {
    const pending = siege.state.residence?.manor?.pending;
    if (!pending || !Object.values(pending).some(table => Object.values(table).some(row => row.starts <= now))) return;
    siege.revise(next => {
        const manor = next.residence.manor;
        for (const [kind, table] of Object.entries(manor.pending)) {
            const active = manor[kind] ??= {};
            for (const [id, row] of Object.entries(table)) {
                if (row.starts > now) continue;
                if (row.quantity) active[id] = row;
                else delete active[id];
                delete table[id];
            }
        }
    });
}

function paginate(rows, requested, previous, next, renderRow) {
    const page = Math.min(Math.max(Number(requested) || 0, 0), Math.max(0, Math.ceil(rows.length / PAGE_SIZE) - 1));
    return rows.slice(page * PAGE_SIZE, (page + 1) * PAGE_SIZE).map(renderRow).join('') +
        (page > 0 ? previous(page - 1) : '') +
        ((page + 1) * PAGE_SIZE < rows.length ? next(page + 1) : '');
}

function ownerMenu(siege, detail, link) {
    if (detail?.startsWith('seed-') || detail?.startsWith('crop-')) {
        const [type, rawId] = detail.split('-');
        const id = Number(rawId);
        const { seeds, crops } = catalog(siege);
        const row = type === 'seed' ? seeds.find(entry => entry[0] === id) : crops.get(id);
        if (!row) return link('manor', 'Back');
        const limit = type === 'seed' ? row[5] : row[6];
        const key = type === 'seed' ? 'seeds' : 'crops';
        const active = stock(siege, key)[id];
        const next = siege.state.residence?.manor?.pending?.[key]?.[id];
        const save = type === 'seed' ? link(`manor-seed ${id} $qty $price`, 'Save for the next period')
            : link(`manor-crop ${id} $qty $price 1`, `Save with ${itemName(row[3])}`) +
                link(`manor-crop ${id} $qty $price 2`, `Save with ${itemName(row[4])}`);
        return `${escapeHtml(itemName(id))}<br>Limit: ${limit}<br>
            Current: ${remaining(siege, active)} of ${active?.quantity || 0} at ${active?.price || 0} Adena<br>
            ${next ? `Scheduled: ${next.quantity} at ${next.price} Adena<br>` : ''}
            Quantity<br><edit var="qty" type="number" width=80 height=15><br>
            Price per unit<br><edit var="price" type="number" width=80 height=15><br>` +
            save + link('manor', 'Back');
    }
    const [kind, page] = (detail || '').split('-');
    const { seeds, crops } = catalog(siege);
    if (kind === 'seeds' || kind === 'crops') {
        const list = kind === 'seeds' ? seeds.map(row => row[0]) : [...crops.keys()];
        return paginate(list, page, p => link(`manor ${kind}-${p}`, 'Previous'), p => link(`manor ${kind}-${p}`, 'Next'),
            id => link(`manor ${kind === 'seeds' ? 'seed' : 'crop'}-${id}`, itemName(id))) + link('manor', 'Back');
    }
    return link('manor seeds-0', 'Seed production') + link('manor crops-0', 'Crop procurement') +
        Object.entries(siege.state.residence?.manor?.harvest || {}).filter(([, count]) => count > 0)
            .map(([id, count]) => link(`manor-claim ${id}`, `Collect ${count} ${itemName(Number(id))}`)).join('') + link('home', 'Back');
}

function claim(data, id) {
    const harvest = data.manor?.harvest;
    const amount = harvest?.[id];
    if (!amount) throw Error('There is no mature crop to collect.');
    delete harvest[id];
    return { give: [[id, amount]], save: true };
}

function render(session, npc, type = 'home', page = 0, message = '') {
    const siege = Runtime.battlefield(managers.get(npc?.fetchSelfId()));
    if (!siege) return false;
    const link = (command, text) => `<a action="bypass -h castle-manor ${command}">${escapeHtml(text)}</a><br>`;
    let menu = link('seeds 0', 'Buy seeds') + link('crops 0', 'Sell crops');
    if (type === 'seeds' || type === 'crops') {
        const trade = type === 'seeds' ? 'buy' : 'sell';
        const rows = Object.entries(stock(siege, type)).filter(([, row]) => remaining(siege, row))
            .sort(([a], [b]) => Number(a) - Number(b));
        menu = (rows.length ? '<edit var="amount" type="number" width=100 height=15><br>' : 'There are no current orders.<br>') +
            paginate(rows, page, p => link(`${type} ${p}`, 'Previous'), p => link(`${type} ${p}`, 'Next'),
                ([id, row]) => link(`${trade} ${id} $amount`, `${itemName(Number(id))} (${remaining(siege, row)} at ${row.price} Adena)`)) +
            link('home', 'Back');
    }
    session.dataSendToMe(response().npcHtml(npc.fetchId(), `<html><body>${escapeHtml(siege.definition.name)} Manor<br><br>
        ${message ? escapeHtml(message) + '<br><br>' : ''}${menu}</body></html>`));
    session.dataSendToMe(response().actionFailed());
    return true;
}

async function handle(session, [, action, id, amount]) {
    const talk = session.activeNpcTalk;
    const actor = session.actor;
    const npc = NpcIndex.find(invoke('GameServer/World/World'), talk?.objectId);
    const siege = Runtime.battlefield(managers.get(npc?.fetchSelfId()));
    const validate = () => Services.assertPermission(siege?.state.owner && session.activeNpcTalk === talk && session.actor === actor
        && !actor.isDead() && Services.near(actor, npc));
    if (!siege) return session.dataSendToMe(response().actionFailed());
    try {
        siege.tick();
        validate();
        if (!['buy', 'sell'].includes(action)) return render(session, npc, action, id);
        const buy = action === 'buy';
        const type = buy ? 'seeds' : 'crops';
        const item = Number(id);
        const count = Services.bounded(amount, 50000);
        if (!count) throw Error('Enter a positive quantity.');
        await Services.exchange(session, siege, validate, data => {
            const order = data.manor?.[type]?.[item];
            const available = remaining(siege, order);
            if (!available || count > available) throw Error('This order has insufficient stock.');
            const cost = Services.bounded(count * order.price);
            order.left = available - count;
            order.period = turnover(siege.clock());
            if (buy) {
                Services.treasury(data, cost);
                return { take: [[57, cost]], give: [[item, count]], save: true };
            }
            const [, , mature, primary, secondary] = catalog(siege).crops.get(item);
            const reward = order.rewardType === 2 ? secondary : primary;
            const rewardCount = Math.floor(cost / Math.max(1, Services.template(reward)?.template.price || 0));
            if (!rewardCount) throw Error('Trade more crops to receive a reward.');
            Services.treasury(data, -cost);
            const harvest = data.manor.harvest ??= {};
            harvest[mature] = Services.bounded((harvest[mature] || 0) + count);
            return { take: [[item, count]], give: [[reward, rewardCount]], save: true };
        });
        if (session.activeNpcTalk === talk) render(session, npc, type, 0, 'Trade completed.');
    } catch (error) {
        if (session.activeNpcTalk === talk) render(session, npc, 'home', 0, error.message);
    }
}

module.exports = { render, handle, ownerMenu, configure, tick, claim };
