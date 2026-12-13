const Runtime = require('./Runtime');
const Services = require('./CastleServices');
const ClanRules = require('../Clan/ClanRules');
const NpcIndex = require('../World/NpcObjectIndex');
const { escapeHtml } = require('./Herald');

const Response = () => invoke('GameServer/Network/Response');
const World = () => invoke('GameServer/World/World');
const link = (command, title) => `<a action="bypass -h castle-service ${command}">${escapeHtml(title)}</a><br>`;
const warehouse = (command, title) => `<a action="bypass -h warehouse ${command}">${title}</a><br>`;
const name = id => Services.template(id)?.template.name || `Item ${id}`;
const input = '<edit var="amount" type="number" width=100 height=15><br>';
const labels = { hp: 'HP recovery', mp: 'MP recovery', exp: 'EXP recovery', teleport: 'Teleport', support: 'Support magic' };

function context(npc) {
    if (!['service', 'doorman'].includes(npc?.siegeType)) return null;
    const siege = Runtime.battlefield(npc.siegeCastleId);
    return siege?.objects.has(npc) && !npc.siegeRemoved ? siege : null;
}

function current(session) {
    const talk = session.activeNpcTalk;
    const npc = NpcIndex.find(World(), talk?.objectId);
    return npc?.fetchSelfId() === talk?.selfId && Services.near(session.actor, npc) ? npc : null;
}

function warehouseAccess(session, npc) {
    const siege = context(npc);
    return npc?.siegeType === 'service' && npc.siegeKey === 'warehouse'
        && Services.near(session.actor, npc) && Services.canUse(siege, session.actor, 'warehouse');
}

function doorLinks(siege, npc, includeService) {
    const preset = siege.definition.residence.gates[npc.fetchSelfId()] || [];
    let html = preset.map(([, , label], index) => link(`gate ${index}`, label)).join('');
    if (!preset.length && !includeService) html += link('default-gate 1', 'Open gate') + link('default-gate 0', 'Close gate');
    if (includeService) {
        const doors = siege.definition.doors.filter(door => door.group === 'service' && !door.invulnerable);
        if (doors.length) html += link('service-doors 1', 'Open service doors') + link('service-doors 0', 'Close service doors');
        html += link('home', 'Back');
    }
    return html;
}

function shopPage(siege, page) {
    const rows = siege.definition.residence.recipes;
    const limit = 10;
    const index = Math.min(Math.max(Number(page) || 0, 0), Math.max(0, Math.ceil(rows.length / limit) - 1));
    return rows.slice(index * limit, index * limit + limit).map(([id, take, give]) =>
        link(`recipe ${id} ${index}`, give.map(([item, count]) => `${count} ${name(item)}`).join(', ')) +
        escapeHtml(take.map(([item, count]) => `${count} ${name(item)}`).join(' + ')) + '<br>').join('') +
        (index > 0 ? link(`recipes ${index - 1}`, 'Previous') : '') +
        ((index + 1) * limit < rows.length ? link(`recipes ${index + 1}`, 'Next') : '');
}

function management(siege, npc, actor, page, detail) {
    const residence = siege.state.residence || {};
    const signs = require('../Events/SevenSigns').current();
    if (page === 'doors' && Services.canManage(siege, actor, ClanRules.CP_CS_OPEN_DOOR)) return doorLinks(siege, npc, true);
    if (page === 'treasury' && Services.canManage(siege, actor)) return `Treasury: ${residence.treasury || 0} Adena<br>
        Current tax: ${Math.min(residence.tax || 0, require('../Events/SevenSigns').taxLimit())}%<br>
        ${input}${link('deposit $amount', 'Deposit Adena')}${link('withdraw $amount', 'Withdraw Adena')}
        ${Services.isLord(siege, actor) ? link('tax $amount', `Set tax (0–${require('../Events/SevenSigns').taxLimit()}%)`) : ''}${link('home', 'Back')}`;
    if (page === 'functions' && Services.canManage(siege, actor)) {
        return Object.keys(labels).map(kind => link(`function ${kind}`,
            `${labels[kind]} (${Services.functionLevel(siege, kind) || 'off'})`)).join('') + link('home', 'Back');
    }
    if (page === 'function' && Services.canManage(siege, actor) && Object.hasOwn(labels, detail)) {
        return Object.entries(Services.functions[detail]).map(([level, fee]) =>
            link(`set-function ${detail} ${level}`, `Level ${level}, ${fee} Adena per ${detail === 'teleport' ? 'week' : 'day'}`)).join('') +
            link(`set-function ${detail} 0`, 'Disable') + link('functions', 'Back');
    }
    if (page === 'support') {
        return buffs(siege).map(entry => link(`buff ${entry.id}`, entry.name)).join('') + link('home', 'Back');
    }
    if (page === 'travel') {
        return travel(siege).map(([id, label]) => link(`travel-to ${id}`, label)).join('') + link('home', 'Back');
    }
    if (page === 'manor' && Services.canManage(siege, actor)) return require('./CastleManor').ownerMenu(siege, detail, link);
    if (page === 'report' && Services.isLord(siege, actor)) return `Next siege: ${new Date(siege.state.startsAt).toUTCString()}<br>
        Registered attacking clans: ${Object.values(siege.state.registrations).filter(side => side === 'attacker').length}<br>
        Castle tax: ${Math.min(residence.tax || 0, require('../Events/SevenSigns').taxLimit())}%<br>Treasury: ${residence.treasury || 0} Adena<br>` + link('home', 'Back');
    if (page === 'goods' && Services.canManage(siege, actor)) return siege.definition.residence.goods.map(([id, cost]) =>
        link(`goods-buy ${id}`, `${name(id)} (${goodsPrice(id, cost)} Adena)`)).join('') + link('home', 'Back');
    return [
        Services.canManage(siege, actor, ClanRules.CP_CS_OPEN_DOOR) && link('doors', 'Castle gates'),
        Services.canManage(siege, actor, ClanRules.CP_CS_DISMISS) && link('banish-confirm', 'Dismiss outsiders'),
        Services.canManage(siege, actor) && (link('treasury', 'Taxes and treasury') +
            link('functions', 'Manage castle functions') + link('manor', 'Manage Manor') + link('goods', 'Castle products')),
        signs && Services.isLord(siege, actor)
            && require('../Events/SevenSigns/Rules').canIssueCertificates(signs.state, signs.cfg, siege)
            && '<a action="bypass -h seven-signs certificates">10 Dawn certificates (10000 Adena)</a><br>',
        Services.isLord(siege, actor) && (link('report', 'Receive a report') + link('crown', 'Receive the Lord’s Crown')),
        Services.functionLevel(siege, 'support') > 0 && link('support', 'Support magic'),
        Services.functionLevel(siege, 'teleport') > 0 && link('travel', 'Teleport')
    ].filter(Boolean).join('') || 'No castle management privileges are assigned.';
}

function buffs(siege) {
    return require('../../../data/World/c4_castle_services.json').support[Services.functionLevel(siege, 'support')] || [];
}

function travel(siege) {
    return siege.definition.residence.travel[Services.functionLevel(siege, 'teleport')] || [];
}

const goodsPrice = (id, cost) => cost < 0 ? Services.template(id)?.template.price || 0 : cost;

function render(session, npc, page, detail, message) {
    const siege = context(npc);
    if (!siege) return false;
    const actor = session.actor;
    const role = npc.siegeKey;
    let body;
    if (!Services.canUse(siege, actor, role)) {
        body = 'This service is reserved for the castle’s authorized clan members.';
    } else if (npc.siegeType === 'doorman') body = doorLinks(siege, npc, false);
    else if (role === 'chamberlain') {
        body = page === 'banish-confirm' && Services.canManage(siege, actor, ClanRules.CP_CS_DISMISS)
            ? link('banish', 'Dismiss all visitors now') + link('home', 'Cancel')
            : management(siege, npc, actor, page, detail);
    } else if (role === 'warehouse') {
        body = 'Personal warehouse<br>' + warehouse('deposit', 'Deposit') + warehouse('withdraw', 'Withdraw') +
            'Clan warehouse<br>' + warehouse('clan-deposit', 'Deposit') + warehouse('clan-withdraw', 'Withdraw');
    } else if (role === 'mass') {
        body = siege.massAt ? `Teleport in ${Math.max(0, Math.ceil((siege.massAt - siege.clock()) / 1000))} seconds.`
            : `The teleport will take ${Services.massDelay(siege) / 1000} seconds.<br>` + link('mass', 'Start mass teleport');
    } else if (role === 'teleporter') {
        body = (npc.castleRoutes || []).map(([id, label, , , , price]) =>
            link(`teleport ${id}`, price ? `${label} (${price} Adena)` : label)).join('');
    } else if (role === 'blacksmith') body = shopPage(siege, detail);
    else if (role === 'mercenary') {
        body = 'Use a posting ticket at the position you wish to defend.<br>' + siege.definition.residence.mercenaries
            .map(([id, price]) => link(`hire ${id}`, `${name(id)} (${price} Adena)`)).join('');
    } else if (role === 'wyvern') body = 'Bring an unmounted Strider of level 55 or above and 10 B-grade crystals.<br>' +
        link('wyvern', 'Mount a Wyvern');
    session.dataSendToMe(Response().npcHtml(npc.fetchId(),
        `<html><body>${escapeHtml(npc.fetchName())}<br><br>${message ? escapeHtml(message) + '<br><br>' : ''}${body || ''}</body></html>`));
    session.dataSendToMe(Response().actionFailed());
    return true;
}

async function handle(session, [, action, parameter, value, extra, mode]) {
    const npc = current(session);
    const siege = context(npc);
    if (!siege) return session.dataSendToMe(Response().actionFailed());
    const actor = session.actor;
    const talk = session.activeNpcTalk;
    const role = npc.siegeKey;
    const chamberlain = role === 'chamberlain';
    const requireAccess = (allowed = true) => Services.assertPermission(allowed && session.actor === actor &&
        session.activeNpcTalk === talk && context(current(session)) === siege && Services.canUse(siege, actor, role));
    const manage = privilege => Services.canManage(siege, actor, privilege);
    const exchange = (build, allowed = () => true) => Services.exchange(session, siege, () => requireAccess(allowed()), build);
    const page = (key, detail, message) => {
        if (session.actor === actor && session.activeNpcTalk === talk) render(session, npc, key, detail, message);
    };

    try {
        siege.tick();
        requireAccess();
        switch (action) {
            case 'gate': {
                requireAccess(npc.siegeType === 'doorman' || chamberlain && manage(ClanRules.CP_CS_OPEN_DOOR));
                const preset = siege.definition.residence.gates[npc.fetchSelfId()]?.[Number(parameter)];
                if (!preset) throw Error('Unknown gate.');
                Services.assertPermission(siege.changeDoors(actor, preset[1], preset[0]));
                return page(chamberlain ? 'doors' : 'home', null, 'Gate updated.');
            }
            case 'default-gate':
            case 'service-doors': {
                const service = action === 'service-doors';
                requireAccess(service ? chamberlain && manage(ClanRules.CP_CS_OPEN_DOOR) : npc.siegeType === 'doorman');
                const ids = siege.definition.doors.filter(door => door.group === (service ? 'service' : role)).map(door => door.id);
                Services.assertPermission(siege.changeDoors(actor, ids, parameter === '1'));
                return page(service ? 'doors' : 'home', null, 'Gate updated.');
            }
            case 'mass':
                requireAccess(role === 'mass');
                Services.requestMass(siege, actor);
                return page('home');
            case 'teleport':
            case 'travel-to': {
                const routes = role === 'teleporter' ? npc.castleRoutes : chamberlain ? travel(siege) : [];
                const route = routes?.find(row => row[0] === Number(parameter));
                requireAccess(Boolean(route));
                const [, , locX, locY, locZ, price] = route;
                const depart = () => Services.teleport(session, { locX, locY, locZ, head: 0 });
                if (price > 0) await exchange(() => ({ take: [[57, price]], after: depart }));
                else if (role === 'teleporter') Services.assertPermission(Services.useTeleporter(siege, session, npc, route[0]));
                else depart();
                return;
            }
            case 'banish':
                requireAccess(chamberlain && manage(ClanRules.CP_CS_DISMISS));
                Services.banish(siege);
                return page('home', null, 'Visitors have been dismissed.');
            case 'deposit':
            case 'withdraw': {
                const amount = Services.bounded(parameter);
                if (!amount) throw Error('Enter a positive amount.');
                const deposit = action === 'deposit';
                await exchange(data => {
                    Services.treasury(data, deposit ? amount : -amount);
                    return { save: true, [deposit ? 'take' : 'give']: [[57, amount]] };
                }, () => chamberlain && manage());
                return page('treasury', null, 'Treasury updated.');
            }
            case 'tax':
                requireAccess(chamberlain && Services.isLord(siege, actor));
                siege.revise(next => Services.setTax(next.residence ??= {}, parameter));
                return page('treasury', null, 'Tax rate updated.');
            case 'set-function':
                await exchange(data => Services.setFunction(siege, data, parameter, value), () => chamberlain && manage());
                return page('function', parameter, 'Castle function updated.');
            case 'goods-buy': {
                requireAccess(chamberlain && manage());
                const row = siege.definition.residence.goods.find(([id]) => id === Number(parameter));
                if (!row) throw Error('Unknown castle product.');
                const price = goodsPrice(...row);
                await exchange(() => ({ take: price ? [[57, price]] : [], give: [[row[0], 1]] }), manage);
                return page('goods', null, 'Your order is ready.');
            }
            case 'crown':
                await exchange(() => {
                    if (actor.backpack.fetchItemFromSelfId(Services.CROWN)) throw Error('You already have the Lord’s Crown.');
                    return { give: [[Services.CROWN, 1]] };
                }, () => chamberlain && Services.isLord(siege, actor));
                return page('home', null, 'The Lord’s Crown was added to your inventory.');
            case 'recipes':
                requireAccess(role === 'blacksmith');
                return page('home', parameter);
            case 'recipe': {
                requireAccess(role === 'blacksmith');
                const row = siege.definition.residence.recipes.find(entry => entry[0] === Number(parameter));
                if (!row) throw Error('Unknown recipe.');
                await exchange(() => ({ take: row[1], give: row[2] }));
                return page('home', value, 'Your order is ready.');
            }
            case 'hire': {
                requireAccess(role === 'mercenary');
                const row = siege.definition.residence.mercenaries.find(([id]) => id === Number(parameter));
                if (!row) throw Error('Unknown mercenary.');
                await exchange(() => ({ take: [[57, row[1]]], give: [[row[0], 1]] }));
                return page('home', null, 'The posting ticket is in your inventory.');
            }
            case 'buff': {
                requireAccess(chamberlain);
                const entry = buffs(siege).find(row => row.id === Number(parameter));
                const skill = entry && require('../ClanHall/VisitNeed').skillFor(entry);
                if (!skill) throw Error('This support spell is unavailable.');
                const cost = entry.mp;
                if (npc.fetchMp() < cost) throw Error('The chamberlain is recovering MP.');
                npc.setMp(npc.fetchMp() - cost);
                session.dataSendToMeAndOthers(Response().skillStarted(npc, actor.fetchId(), skill), npc);
                session.dataSendToMeAndOthers(Response().magicSkillLaunched(npc, skill, [actor]), npc);
                invoke('GameServer/Skills/C4SkillEffects').execute(session, npc, actor, skill, { magicSkill: true });
                return page('support');
            }
            case 'wyvern': {
                requireAccess(role === 'wyvern');
                const mount = require('../Pets/PetMount');
                const pet = actor.pet;
                await exchange(() => ({
                    take: [[1460, 10]], after: () => mount.mountWyvern(session, actor, pet)
                }), () => mount.canMountWyvern(session, actor, pet));
                return;
            }
            case 'manor-seed':
            case 'manor-crop':
                requireAccess(chamberlain && manage());
                require('./CastleManor').configure(siege, action, parameter, value, extra, mode);
                return page('manor', null, 'Manor settings saved.');
            case 'manor-claim':
                await exchange(data => require('./CastleManor').claim(data, Number(parameter)), () => chamberlain && manage());
                return page('manor', null, 'Mature crop collected.');
            default:
                return page(action, parameter);
        }
    } catch (error) {
        if (session.actor === actor && session.activeNpcTalk === talk) page('home', null, error.message);
    }
}

module.exports = { render, handle, context, warehouseAccess };
