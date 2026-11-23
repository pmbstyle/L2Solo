const Runtime = require('./Runtime');
const { MIN_CLAN_LEVEL, distance, position } = require('./Rules');

const clans = () => invoke('GameServer/Clan/ClanService');
const responses = () => invoke('GameServer/Network/Response');
const escapeHtml = value => String(value).replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
const button = (title, action) => `<a action="bypass -h castle-siege ${action}">${title}</a><br>`;
const utc = value => new Date(value).toISOString().replace('T', ' ').slice(0, 16) + ' UTC';

function render(session, npc, message = '') {
    const castle = Runtime.dialogCastle(npc);
    if (!castle) return;
    const state = Runtime.status(castle.id);
    const actor = session.actor;
    const clan = clans().findById(Number(actor.fetchClanId?.() || 0));
    const owner = state?.owner && clans().findById(state.owner);
    const gate = npc.siegeType === 'doorman' && npc.siegeKey;
    if (gate) {
        let html = `<html><body>${castle.name} Castle ${gate} gate<br><br>`;
        if (message) html += escapeHtml(message) + '<br><br>';
        if (state?.active) html += 'The gate cannot be operated during a siege.';
        else if (owner && owner.id === clan?.id && Number(clan.leaderId) === Number(actor.fetchId())) {
            html += button('Open gate', 'open') + button('Close gate', 'close');
        } else html += 'Only the lord of the castle can operate the gate.';
        session.dataSendToMe(responses().npcHtml(session.activeNpcTalk.objectId, html + '</body></html>'));
        return session.dataSendToMe(responses().actionFailed());
    }
    let html = `<html><body><center>${castle.name} Castle Siege</center><br>`;
    if (message) html += escapeHtml(message) + '<br><br>';
    if (!state) html += 'The messenger is unavailable.';
    else {
        html += `Castle owner: ${escapeHtml(owner?.name || 'NPC garrison')}<br>`;
        html += state.active ? `Siege active until ${utc(state.endsAt)}.<br>`
            : `Next siege: ${utc(state.startsAt)}.<br>Registration closes: ${utc(state.registrationClosesAt)}.<br>`;
        const attackers = Object.entries(state.registrations).filter(([, side]) => side === 'attacker');
        if (attackers.length) html += 'Attackers: ' + attackers.map(([id]) => escapeHtml(clans().findById(Number(id))?.name || id)).join(', ') + '<br>';
        const entry = clan && state.registrations[clan.id];
        if (entry) html += `Your registration: ${entry}.<br>`;
        if (clan && Number(clan.leaderId) === Number(actor.fetchId()) && clan.level >= MIN_CLAN_LEVEL && state.registrationOpen) {
            if (state.owner === clan.id) {
                for (const [id, side] of Object.entries(state.registrations)) {
                    if (side === 'pending') html += button('Approve ' + escapeHtml(clans().findById(Number(id))?.name || id), 'approve ' + id);
                }
            } else {
                if (!Runtime.castleFor(clan.id)) html += button('Register as attacker', 'attack');
                if (owner) html += button('Request defender registration', 'defend');
                if (entry) html += button('Cancel registration', 'cancel');
            }
        }
        html += button('Refresh', 'status');
    }
    session.dataSendToMe(responses().npcHtml(session.activeNpcTalk.objectId, html + '</body></html>'));
    session.dataSendToMe(responses().actionFailed());
}

async function handle(session, parts) {
    const actor = session.actor;
    const talk = session.activeNpcTalk;
    if (!actor || actor.isDead?.() || !talk) return;
    const npc = await invoke('GameServer/World/World').fetchNpc(talk.objectId).catch(() => null);
    const castle = Runtime.dialogCastle(npc);
    if (session.actor !== actor || session.activeNpcTalk !== talk || !castle || actor.isDead?.()
        || npc.siegeRemoved || distance(position(actor), position(npc)) > 160) {
        return session.dataSendToMe(responses().actionFailed());
    }
    if (npc.siegeType === 'doorman') {
        const action = parts[1];
        if (action !== 'open' && action !== 'close') return;
        const ok = Runtime.changeGates(actor, npc.siegeKey, action === 'open', castle.id);
        return render(session, npc, ok ? 'Gate updated.' : 'You cannot operate this gate.');
    }
    render(session, npc, parts[1] === 'status' ? '' : Runtime.apply(actor, parts[1], Number(parts[2]), castle.id));
}

module.exports = { render, handle };
