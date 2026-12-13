'use strict';

const Event = require('./index');
const R = require('./Rules');
const C = require('./Catalog');
const Festival = require('./Festival');
const Index = require('../../World/NpcObjectIndex');
const response = () => invoke('GameServer/Network/Response');
const esc = str => String(str).replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;');
const link = (action, label) => '<a action="bypass -h seven-signs ' + action + '">' + esc(label) + '</a><br>';
const list = (entries, page) => {
    const offset = Math.max(0, Number(page) || 0) * 8;
    return entries.slice(offset, offset + 8).join('')
        + (offset ? link('page ' + (offset / 8 - 1), 'Previous') : '')
        + (entries.length > offset + 8 ? link('page ' + (offset / 8 + 1), 'Next') : '');
};

function html(session, npc, body, message) {
    session.dataSendToMe(response().npcHtml(npc.fetchId(), '<html><body><font color="LEVEL">'
        + esc(npc.fetchName()) + '</font><br>' + (message ? esc(message) + '<br>' : '') + body + '</body></html>'));
    session.dataSendToMe(response().actionFailed());
}

function castle(clanId) {
    const runtime = require('../../Siege/Runtime');
    if (!clanId || runtime.castleFor(clanId)) return !!clanId;
    const clans = invoke('GameServer/Clan/ClanService');
    const ally = clans.findById(clanId)?.allyId;
    return !!ally && require('../../Siege/Rules').CASTLES.some(def => {
        const owner = runtime.battlefield(def.id)?.state.owner;
        return owner && clans.findById(owner)?.allyId === ally;
    });
}

function level(i) {
    return i === 4 ? 'Unlimited' : 'Level ' + R.levels[i] + ' or lower';
}
function guideId(side, index) {
    return (side === R.DAWN ? 8127 : 8137) + index;
}

function sealOwners(state) {
    return R.seals.slice(1).map((name, i) => name + ': ' + R.sides[state.owners[i + 1]]).join(' / ') + '<br>';
}

function menu(session, npc, page) {
    const { state, cfg } = Event.current();
    const id = npc.fetchSelfId(), side = C.priest(id);
    const p = state.players[session.actor.fetchId()];
    const { period, winner } = state;
    const guide = C.guide(id);
    if (guide) {
        const { side, index } = guide;
        const slot = Festival.windowFor(state, cfg, Date.now());
        const live = state.runs[side + '-' + index];
        const title = R.sides[side] + ' - ' + level(index) + '<br>Prize: ' + R.points[index] + ' points<br>'
            + 'Best offering: ' + (state.records[index]?.score || 0) + '<br>Party size: ' + cfg.minimum + ' to 9<br>';
        const fees = R.stones.map((stone, i) => link('enter ' + stone, 'Pay ' + Festival.fee[index] / R.values[i]
            + ' ' + Event.item(stone).template.name)).join('');
        return title + (live ? 'Reserved. Offerings: ' + live.score + '<br>'
            : slot.start > Date.now() && slot.end <= state.next && period === R.COMPETE
                ? 'Start: ' + new Date(slot.start).toLocaleTimeString() + '<br>' + fees : 'Registration closed.<br>')
            + link('home', 'Refresh') + link('return', 'Return to town');
    }
    if (id === 8092) return 'Exchange Ancient Adena 1:1.<br><edit var="n" type="number" width=100 height=15><br>' + link('cash $n', 'Receive Adena')
        + invoke('GameServer/Items/C4WeaponSAExchange').links(id);
    if (id === 8093 || id === 8094) {
        const message = id === 8094
            ? 'I bless nearby members of the winning faction.'
            : 'I curse nearby members of the defeated faction.';
        return message + '<br>The effect is automatic and lasts 20 minutes.<br>'
            + 'Winner: ' + R.sides[winner] + '<br>' + sealOwners(state) + link('home', 'Refresh');
    }
    if (id === 8112) return link('spirit', 'Leave the chamber');
    if (!side) {
        if (!Event.canUse(session, npc)) return 'Your faction does not control this seal.';
        if (id === 8111) return link('spirit', 'Enter the chamber');
        if (id === 8113) return '<a action="bypass -h exchange-shop npc">Trade with Mammon</a>';
        if (id === 8126) return smith(session, page);
        return '';
    }
    let body = 'Cycle ' + state.cycle + ' - ' + R.periods[period] + '<br>Until ' + new Date(state.next).toLocaleString() + '<br>';
    const { teams } = R.standings(state);
    body += 'Dusk ' + teams[1].total + ' / Dawn ' + teams[2].total + '<br>';
    if (period >= R.RESULTS) body += 'Winner: ' + R.sides[winner] + '<br>';
    body += sealOwners(state);
    if (p?.side) body += 'Your side: ' + R.sides[p.side] + ' / ' + R.seals[p.seal] + '<br>Points: '
        + p.contribution + ' / ' + cfg.limit + '<br>Pending AA: ' + (p.credit + (p.bonus || 0)) + '<br>';
    if (period === R.COMPETE && !p?.side) {
        body += 'Choose one seal for this cycle. You cannot switch sides.<br>';
        if (side === R.DAWN && cfg.castleRules && cfg.fee) body += 'After the second transfer without a castle: one certificate or '
            + cfg.fee + ' Adena.<br>';
        body += ['Avarice - necropolises', 'Gnosis - catacombs', 'Strife - castle sieges']
            .map((name, i) => link('join ' + (i + 1), 'Join ' + R.sides[side] + ' / ' + name)).join('');
    }
    const won = period === R.VALIDATE && winner === side;
    if (p?.side === side && (period === R.COMPETE || won)) {
        if (won && (p.credit || p.bonus)) body += link('claim', 'Collect all Ancient Adena');
        body += (won ? 'Exchange stones for AA' : 'Contribute stones') + '<br><edit var="n" type="number" width=100 height=15><br>';
        body += R.stones.map((stone, i) => link((won ? 'convert ' : 'contribute ') + stone + ' $n',
            Event.item(stone).template.name + ' x ' + R.values[i])).join('');
        if (!won) body += link('oracle', 'Festival of Darkness');
        if (won) body += link('shop', 'Buy supplies with AA');
        if (won && R.controls(state, R.GNOSIS)) body += link('travel', 'Teleport to hunting grounds');
    }
    return body + link('record', 'Record of Seven Signs (500 Adena)') + link('home', 'Refresh');
}

const smithRows = [...C.unseal, ...C.upgrade];
function smith(session, page) {
    const options = [];
    for (const held of session.actor.backpack.fetchItems()) {
        if (held.fetchEquipped()) continue;
        smithRows.forEach(([to, from, , , price], i) => {
            if (held.fetchSelfId() !== from || held.fetchEnchantLevel() && i >= C.unseal.length) return;
            options.push(link('smith ' + i + ' ' + held.fetchId(), held.fetchName() + ' to '
                + Event.item(to).template.name + ' (' + (price || 0) + ' AA)'));
        });
    }
    return 'Unequip the item first. Only unsealed armor retains enchantment. Weapon exchanges require +0.<br>'
        + list(options, page) + invoke('GameServer/Items/C4WeaponSAExchange').links(8126);
}

function talk(session, npc, message, page) {
    if (!Event.current() || !npc) return false;
    const id = npc.fetchSelfId();
    if (!(C.priest(id) || C.guide(id) || id === 8092 || npc.sevenSigns && [8093, 8094, 8111, 8112, 8113, 8126].includes(id))) return false;
    html(session, npc, menu(session, npc, page), message);
    return true;
}

function action(session, npc, [cmd, a, b], state, cfg, now) {
    const id = npc.fetchSelfId(), actor = session.actor, player = actor.fetchId(), side = C.priest(id);
    const p = state.players[player];
    const won = side && p?.side === side && state.period === R.VALIDATE && state.winner === side;
    const travel = (point, companions = false) => {
        R.check(!invoke('GameServer/Karma').closesTowns(actor.fetchKarma?.()), 'You cannot teleport with karma.');
        return { after: () => Event.teleport(session, point, companions), moved: true };
    };
    if (cmd === 'certificates') {
        const siege = require('../../Siege/Runtime').battlefield(npc.siegeCastleId);
        R.check(npc.siegeKey === 'chamberlain' && siege?.objects.has(npc) && require('../../Siege/CastleServices').isLord(siege, actor)
            && R.canIssueCertificates(state, cfg, siege), 'Dawn certificates are unavailable.');
        const castleId = siege.definition.id;
        state.certificates[castleId] = (state.certificates[castleId] || 0) + 10;
        return { take: [[57, 10000]], give: [[6388, 10]] };
    }
    if (cmd === 'cash' && id === 8092) {
        R.check(R.marketOpen(state));
        return R.cash(a);
    }
    if (cmd === 'spirit' && npc.sevenSigns && [8111, 8112].includes(id)) {
        R.check(id === 8112 || state.winner === p?.side && R.controls(state, R.AVARICE));
        return travel(C.locations[id === 8111 ? 8112 : 8111][0]);
    }
    if (cmd === 'smith' && npc.sevenSigns && id === 8126) {
        R.check(state.winner === p?.side && R.controls(state, R.GNOSIS) && Number.isInteger(+a) && smithRows[a]);
        const [to, from, , , price] = smithRows[a];
        const objectId = R.amount(b), held = actor.backpack.fetchItemRaw(objectId);
        const target = Event.item(to);
        R.check(held?.fetchSelfId() === from && !held.fetchEquipped() && !held.fetchPetLocked?.());
        R.check(actor.backpack.fetchTotalLoad() + target.template.mass - held.fetchMass() <= actor.fetchMaxLoad(), 'Your load is too heavy.');
        return { plain: +a >= C.unseal.length, take: price ? [[5575, price]] : [],
            transform: { objectId, from, to, name: target.template.name, slot: target.etc.slot } };
    }
    if (cmd === 'enter' && C.guide(id)) return Festival.enter(session, npc, state, cfg, now, +a);
    if (cmd === 'return' && C.guide(id)) {
        const origin = state.oracle?.[player];
        if (origin) delete state.oracle[player];
        return travel(C.locations[origin || (C.guide(id).side === R.DAWN ? 8078 : 8085)][0], true);
    }
    R.check(side);
    if (cmd === 'record') return { take: [[57, 500]], give: [[5707, 1]] };
    if (cmd === 'join') {
        const rank = invoke('GameServer/ClassProgression').lineage(actor.fetchClassId()).length - 1;
        const certificate = actor.backpack.fetchItems().some(i => i.fetchSelfId() === 6388);
        return R.join(state, cfg, player, side, +a, { rank, castle: castle(actor.fetchClanId?.()), certificate });
    }
    if (cmd === 'visit') {
        R.check(state.period === R.COMPETE && p?.side === side && Number.isInteger(+a) && R.levels[+a] >= actor.fetchLevel());
        state.oracle ??= {};
        state.oracle[player] = id;
        return travel(C.locations[guideId(side, +a)][0], true);
    }
    if (cmd === 'port') {
        R.check(won && R.controls(state, R.GNOSIS) && Number.isInteger(+a) && C.travel[a]);
        const [, x, y, z, price] = C.travel[a];
        return { ...travel([x, y, z]), take: [[5575, price]] };
    }
    if (cmd === 'buy') {
        R.check(won && Number.isInteger(+a) && C.store[a]);
        const [product, , price] = C.store[a];
        const count = R.amount(b);
        R.check(count <= 1000);
        return { take: [[5575, price * count]], give: [[product, count]] };
    }
    return R.exchange(state, cfg, player, side, cmd, +a, +b);
}

async function bypass(session, [, cmd, a, b]) {
    const run = Event.current();
    const npc = Index.find(run?.world, session.activeNpcTalk?.objectId);
    try {
        Event.checkNpc(session, npc);
        const side = C.priest(npc.fetchSelfId());
        if (cmd === 'home' || cmd === 'page') return talk(session, npc, '', a);
        if (side && cmd === 'oracle') return html(session, npc, R.levels.map((max, i) =>
            link('visit ' + i, 'Oracle - ' + level(i))).join('') + link('home', 'Back'));
        if (side && cmd === 'shop') return html(session, npc, '<edit var="n" type="number" width=100 height=15><br>' + C.store.map(([product, , price], i) =>
            link('buy ' + i + ' $n', Event.item(product).template.name + ' - ' + price + ' AA')).join('') + link('home', 'Back'));
        if (side && cmd === 'travel') return html(session, npc, C.travel.map(([name], i) =>
            link('port ' + i, name)).join('') + link('home', 'Back'));
        const result = await Event.interact(session, npc, (state, cfg, now) => action(session, npc, [cmd, a, b], state, cfg, now));
        if (!result.moved && !talk(session, npc, result.message || 'Done.')) Event.send(session, 'Done.');
    } catch (err) {
        if (session.actor) Event.send(session, err.message);
        session.dataSendToMe(response().actionFailed());
    }
}

module.exports = { talk, bypass, action, castle };
