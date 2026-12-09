'use strict';

const { CASTLES } = require('../../../Siege/Rules');
const Siege = require('../../../Siege/Runtime');
const Commands = require('../../../Siege/PlayerSiege');
const Protocol = require('../../../Siege/TacticsProtocol');

const escape = value => String(value ?? '').replace(/[&<>"']/g, character =>
    ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[character]);
const pageSize = 6;
const nameOf = key => key === 'main' ? 'Main' : key.toUpperCase();
const assaultVerbs = { attack: 'Attack', clear: 'Clear approach', hold: 'Hold position', golem: 'Deploy golem' };
const defenseVerbs = { attack: 'Counterattack', hold: 'Defend position' };

function render(session, message = '', refresh = false) {
    const view = session.nativeSiegeTactics;
    const siege = Siege.battlefield(view.castleId);
    const model = siege && Commands.authorized(session) ? Commands.snapshot(siege, session) : null;
    view.defending = model?.defending;
    const verbs = model?.defending ? defenseVerbs : assaultVerbs;
    message ||= model?.materialNotice || '';
    const revision = view.native && refresh ? session.nativeSiegeRevision : ++session.nativeSiegeRevision;
    if (view.native) {
        return session.dataSendToMe(invoke('GameServer/Network/Response').npcHtml(0,
            Protocol.encode(model, view.castleId, revision, message || (!model ? 'Clan leader required.' : ''))));
    }
    const link = (text, args) => `<a action="bypass -h siege-tactics ${revision} ${args}">${escape(text)}</a>`;
    let body = `<center><font color="LEVEL">${escape(model?.castle || 'Castle')} ${model?.defending ? 'Castle Defense' : 'Siege Tactics'}</font></center><br>`;
    if (message) body += `<font color="LEVEL">${escape(message)}</font><br>`;
    if (!model) body += 'A clan leader of level 4 or higher is required.';
    else if (!model.registered) body += 'Register your clan with the castle messenger. Defenders need approval from the owner.';
    else {
        const { plan, parties, targets, active } = model;
        const party = parties.find(group => group.key === view.scope) || parties[0];
        view.scope = party.key;
        const ready = Boolean(active && model.ready);
        body += `${active ? 'Siege active' : 'Waiting for the siege'}<br>`;
        body += `${link('Parties', 'tab parties')} | ${link('Objectives', 'tab targets')} | ${link('Orders', 'tab orders')} | ${link('Refresh', 'refresh')}<br><br>`;
        if (view.tab === 'targets') {
            body += `${nameOf(party.key)} · ${escape(party.leader)}<br>`;
            const objective = targets.find(target => target.key === view.target);
            if (!objective) {
                for (const target of targets.slice(view.page * pageSize, (view.page + 1) * pageSize)) {
                    body += `${link(target.label, `target ${target.key}`)}${target.done ? ' (destroyed)' : ''}<br>`;
                }
                body += pages(targets.length, view.page, link);
            } else {
                const engineers = party.members.filter(member => member.engineer);
                if (!engineers.some(member => member.id === view.engineer)) view.engineer = null;
                if (view.backup === view.engineer || !engineers.some(member => member.id === view.backup)) view.backup = null;
                const actions = ['hold', ...(!objective.done && objective.key !== 'camp' && !objective.wall && !objective.holdOnly ? ['attack'] : []),
                    ...(objective.clear ? ['clear'] : []), ...(!objective.done && objective.golem && view.engineer ? ['golem'] : [])];
                body += `<font color="LEVEL">${escape(objective.label)}</font> · ${link('Choose another', 'tab targets')}<br>`;
                if (objective.golem && engineers.length) {
                    body += '<br>Engineer<br>';
                    for (const member of engineers) {
                        body += `${link(`${member.id === view.engineer ? '* ' : ''}${member.name}`, `engineer ${member.id}`)} `;
                    }
                    if (view.engineer && engineers.length > 1) {
                        body += `<br>Backup ${link('None', 'backup 0')} `;
                        for (const member of engineers.filter(member => member.id !== view.engineer)) {
                            body += `${link(`${member.id === view.backup ? '* ' : ''}${member.name}`, `backup ${member.id}`)} `;
                        }
                    }
                    body += '<br>';
                }
                body += '<br>';
                if (ready) for (const kind of actions) {
                    const spec = `${kind} ${objective.key} ${party.key}${kind === 'golem' ? ` ${view.engineer}${view.backup ? ` ${view.backup}` : ''}` : ''}`;
                    body += `${link(verbs[kind], `now ${spec}`)}<br>`;
                }
            }
        } else if (view.tab === 'orders') {
            const orders = plan?.active || [];
            body += `Selected party ${nameOf(party.key)}<br>`;
            for (const order of orders.slice(view.page * pageSize, (view.page + 1) * pageSize)) {
                const target = targets.find(entry => entry.key === order.target);
                body += `<br><font color="LEVEL">${escape(verbs[order.kind])} · ${escape(target?.label || order.target)}</font><br>`;
                body += `${order.groups.map(nameOf).join(', ')} · `;
                if (!order.groups.includes(party.key)) body += `${link(`Add ${nameOf(party.key)}`, `reinforce ${order.id} ${party.key}`)} | `;
                body += `${link('Stop', `stop ${order.id}`)}<br>`;
            }
            if (!orders.length) body += 'No active orders.<br>';
            body += pages(orders.length, view.page, link);
        } else {
            for (const group of parties.slice(view.page * pageSize, (view.page + 1) * pageSize)) {
                const assignment = plan?.active.find(order => order.groups.includes(group.key));
                const objective = assignment && targets.find(target => target.key === assignment.target);
                body += `${link(nameOf(group.key), `party ${group.key}`)} · ${escape(group.leader)} · ${group.members.filter(member => member.alive).length}/${group.members.length}<br>`;
                body += assignment ? `${escape(verbs[assignment.kind])} ${escape(objective?.label || assignment.target)} · ${link('Release', `release ${group.key}`)}<br>` : 'No order · Fight nearby enemies<br>';
                const reasons = group.members.filter(member => /^siege_waiting_|^siege_returning$/.test(member.action || ''));
                if (reasons.length) body += `${escape(reasons[0].action.replace(/^siege_/, '').replaceAll('_', ' '))}<br>`;
            }
            if (parties[0].excluded?.length) body += `<br>Outside clan: ${escape(parties[0].excluded.join(', '))}<br>`;
            body += pages(parties.length, view.page, link);
        }
    }
    body += `<br>${link('Party Hub', 'hub')}`;
    session.dataSendToMe(invoke('GameServer/Network/Response').npcHtml(0, `<html><body>${body}</body></html>`));
}

function pages(total, page, link) {
    return `${page > 0 ? link('Previous', `page ${page - 1}`) : ''} ${total > (page + 1) * pageSize ? link('Next', `page ${page + 1}`) : ''}`;
}

function open(session, name, native = false) {
    if (!session?.actor || session.characterLeaving) return;
    const clanId = session.actor.fetchClanId?.();
    const requested = CASTLES.find(castle => castle.name.toLowerCase() === name?.toLowerCase());
    const eligible = CASTLES.filter(entry => Siege.battlefield(entry.id)?.commandSide(clanId));
    const castle = requested || eligible.find(entry => Siege.battlefield(entry.id).active())
        || eligible.find(entry => Siege.battlefield(entry.id).state.owner === clanId) || eligible[0] || CASTLES[0];
    session.nativeSiegeRevision ||= 0;
    session.nativeSiegeTactics = { actor: session.actor, castleId: castle.id, native, tab: 'parties', scope: 'main', page: 0 };
    return render(session, name && !requested ? 'Unknown castle.' : '');
}

function handler(session, parts) {
    if (parts[1] === 'open' && parts[2] === '1') return open(session, parts[3], true);
    const view = session.nativeSiegeTactics;
    if (!view || session.actor !== view.actor || session.characterLeaving) return;
    if (String(session.nativeSiegeRevision) !== parts[1]) return view.native ? render(session, '', true) : undefined;
    const [, , action, ...args] = parts;
    if (action === 'hub') return invoke('GameServer/World/Generics/NpcBypasses/CompanionControl').render(session, 0, { open: true });
    if (action === 'close') { delete session.nativeSiegeTactics; return; }
    const siege = Siege.battlefield(view.castleId);
    if (!siege || !Commands.authorized(session)) return;
    const model = Commands.snapshot(siege, session);
    if (!model.registered) return render(session);
    if (view.defending !== model.defending) {
        Object.assign(view, { tab: 'parties', target: null, page: 0 });
        return render(session, 'Castle ownership changed. Choose a new order.');
    }
    if (view.native) {
        const message = action === 'refresh' ? '' : Commands.execute(siege, session, action, args);
        return render(session, message, action === 'refresh');
    }
    const select = tab => { Object.assign(view, { tab, page: 0, target: null }); };
    const value = args[0];
    if (action === 'tab' && ['parties', 'targets', 'orders'].includes(value)) select(value);
    else if (action === 'party' && model.parties.some(group => group.key === value)) {
        view.scope = value;
        select('targets');
    } else if (action === 'page' && /^\d{1,2}$/.test(value)) view.page = Number(value);
    else if (action === 'target' && model.targets.some(objective => objective.key === value)) view.target = value;
    else if (action === 'engineer' || action === 'backup') view[action] = Number(value);
    else if (action !== 'refresh') {
        const message = Commands.execute(siege, session, action, args);
        if (action === 'now' && message === 'Order issued.') select('orders');
        return render(session, message);
    }
    return render(session);
}

handler.open = open;
module.exports = handler;
